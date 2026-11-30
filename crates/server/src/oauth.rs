//! OAuth 2.1 authorization server for MCP clients that can't paste a token, such as the Claude
//! desktop app and Cowork. They discover it from `/mcp` (RFC 9728 protected resource metadata and
//! RFC 8414 server metadata), register themselves (RFC 7591), send the person to a consent page
//! in the web app, and trade the code for tokens with PKCE (S256 only).
//!
//! Access tokens are ordinary agent tokens tied to a grant: same project and read/write limits,
//! one hour long, refreshed with a rotating refresh token. Revoking the grant ends them all.
use super::auth::Caller;
use super::guard::{self, ClientIp};
use super::*;
use axum::extract::{Form, Path, Query, State as ExtractState};
use axum::http::{header, request::Parts};
use data_encoding::BASE64URL_NOPAD;
use sqlx::Row;

const CODE_SECONDS: i64 = 600;
const ACCESS_SECONDS: i64 = 3600;
const REFRESH_SECONDS: i64 = 60 * 86400;
pub const ACCESS_PREFIX: &str = "ss_oat_";
const REFRESH_PREFIX: &str = "ss_ort_";

/// Where people and clients reach this server.
fn base(s: &State, parts: &Parts) -> String {
    super::mcp::public_url(s, parts)
}
/// `WWW-Authenticate` for `/mcp` without a valid token, pointing clients at the metadata.
pub(crate) fn challenge(s: &State, parts: &Parts) -> String {
    format!(
        "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\"",
        base(s, parts)
    )
}

/// `GET /.well-known/oauth-protected-resource`: what `/mcp` is and who issues its tokens.
pub async fn resource_metadata(
    ExtractState(s): ExtractState<State>,
    parts: Parts,
) -> Json<serde_json::Value> {
    let base = base(&s, &parts);
    Json(serde_json::json!({
        "resource": format!("{base}/mcp"),
        "authorization_servers": [base],
        "bearer_methods_supported": ["header"],
        "scopes_supported": ["read", "write", "share"],
        "resource_name": "SuperSync",
    }))
}
/// `GET /.well-known/oauth-authorization-server`
pub async fn server_metadata(
    ExtractState(s): ExtractState<State>,
    parts: Parts,
) -> Json<serde_json::Value> {
    let base = base(&s, &parts);
    Json(serde_json::json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/api/v1/oauth/token"),
        "registration_endpoint": format!("{base}/api/v1/oauth/register"),
        "revocation_endpoint": format!("{base}/api/v1/oauth/revoke"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": ["read", "write", "share"],
    }))
}

/// Errors in the shape OAuth clients expect (RFC 6749 §5.2).
fn oauth_error(status: StatusCode, error: &str, description: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({"error": error, "error_description": description})),
    )
        .into_response()
}
/// Redirect targets: any HTTPS address, or plain HTTP on this machine (desktop apps).
fn valid_redirect(uri: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(uri) else {
        return false;
    };
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    uri.len() <= 2000
        && url.fragment().is_none()
        && (url.scheme() == "https" || (url.scheme() == "http" && loopback))
}

#[derive(Deserialize)]
pub struct Registration {
    pub client_name: Option<String>,
    #[serde(default)]
    pub redirect_uris: Vec<String>,
}
/// `POST /api/v1/oauth/register`: dynamic client registration for public clients.
pub async fn register(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    Json(input): Json<Registration>,
) -> Response {
    if guard::code_attempt(&s, &ip, "oauth-register").is_err() {
        return oauth_error(
            StatusCode::TOO_MANY_REQUESTS,
            "invalid_request",
            "Too many registrations; try again later",
        );
    }
    if input.redirect_uris.is_empty()
        || input.redirect_uris.len() > 10
        || !input.redirect_uris.iter().all(|u| valid_redirect(u))
    {
        return oauth_error(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "Redirect URIs must be https://, or http:// on localhost",
        );
    }
    let name: String = input
        .client_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or("MCP client")
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    let client = format!("ssc_{}", uuid::Uuid::new_v4().simple());
    let saved =
        sqlx::query("INSERT INTO oauth_clients(id,name,redirect_uris,created_at) VALUES (?,?,?,?)")
            .bind(&client)
            .bind(&name)
            .bind(serde_json::to_string(&input.redirect_uris).unwrap_or_default())
            .bind(now())
            .execute(&s.db)
            .await;
    if saved.is_err() {
        return oauth_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            "Could not register the client",
        );
    }
    (
        StatusCode::CREATED,
        Json(serde_json::json!({
            "client_id": client,
            "client_name": name,
            "redirect_uris": input.redirect_uris,
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "client_id_issued_at": Utc::now().timestamp(),
        })),
    )
        .into_response()
}

async fn client(s: &State, client_id: &str, redirect_uri: &str) -> Result<String> {
    let r = sqlx::query("SELECT name,redirect_uris FROM oauth_clients WHERE id=?")
        .bind(client_id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| Error::bad("Unknown application; connect it again").code("oauth_client"))?;
    let uris: Vec<String> = serde_json::from_str(&r.get::<String, _>("redirect_uris"))?;
    if !uris.iter().any(|u| u == redirect_uri) {
        return Err(
            Error::bad("This return address was not registered by the application")
                .code("oauth_redirect"),
        );
    }
    Ok(r.get("name"))
}
#[derive(Deserialize)]
pub struct ClientQuery {
    pub client_id: String,
    pub redirect_uri: String,
}
/// `GET /api/v1/oauth/client`: who is asking, for the consent page.
pub async fn client_info(
    ExtractState(s): ExtractState<State>,
    Query(q): Query<ClientQuery>,
) -> Result<Json<serde_json::Value>> {
    let name = client(&s, &q.client_id, &q.redirect_uri).await?;
    let host = reqwest::Url::parse(&q.redirect_uri)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    Ok(Json(
        serde_json::json!({"name": name, "redirect_host": host}),
    ))
}

#[derive(Deserialize)]
pub struct Approval {
    pub client_id: String,
    pub redirect_uri: String,
    pub state: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
    /// `read` or `write`.
    pub scope: String,
    /// One project, or every project of the person.
    pub project_id: Option<String>,
    /// Let the application create public links (to hand files to other services).
    #[serde(default)]
    pub can_share: bool,
    /// The person said no.
    #[serde(default)]
    pub deny: bool,
}
fn with_query(uri: &str, pairs: &[(&str, &str)]) -> String {
    let mut url = reqwest::Url::parse(uri).expect("registered redirect URIs are valid");
    {
        let mut q = url.query_pairs_mut();
        for (k, v) in pairs {
            q.append_pair(k, v);
        }
    }
    url.into()
}
/// `POST /api/v1/oauth/approve`: the signed-in person grants (or refuses) access. Answers with
/// where to send the browser back.
pub async fn approve(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    parts: Parts,
    Json(input): Json<Approval>,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    let name = client(&s, &input.client_id, &input.redirect_uri).await?;
    let state = input.state.as_deref().unwrap_or("");
    let iss = base(&s, &parts);
    if input.deny {
        let mut pairs = vec![("error", "access_denied"), ("iss", iss.as_str())];
        if !state.is_empty() {
            pairs.push(("state", state));
        }
        return Ok(Json(
            serde_json::json!({"redirect": with_query(&input.redirect_uri, &pairs)}),
        ));
    }
    let challenge = input.code_challenge.as_deref().unwrap_or("");
    if input.code_challenge_method.as_deref() != Some("S256")
        || !(43..=128).contains(&challenge.len())
    {
        return Err(Error::bad("The application must use PKCE with S256").code("oauth_pkce"));
    }
    if !["read", "write"].contains(&input.scope.as_str())
        || (input.can_share && input.scope != "write")
    {
        return Err(Error::bad("Invalid permission"));
    }
    if let Some(project) = &input.project_id {
        caller.role(&s, project, input.scope == "write").await?;
    }
    let code = secret();
    sqlx::query("INSERT INTO oauth_codes(hash,client_id,user_id,redirect_uri,challenge,project_id,scope,can_share,expires_at) VALUES (?,?,?,?,?,?,?,?,?)")
        .bind(hash(&code))
        .bind(&input.client_id)
        .bind(&caller.user)
        .bind(&input.redirect_uri)
        .bind(challenge)
        .bind(&input.project_id)
        .bind(&input.scope)
        .bind(input.can_share)
        .bind(Utc::now().timestamp() + CODE_SECONDS)
        .execute(&s.db)
        .await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "oauth_approved",
        Some(&caller.user),
        None,
        Some(format!("{name} ({})", input.scope)),
    )
    .await;
    let mut pairs = vec![("code", code.as_str()), ("iss", iss.as_str())];
    if !state.is_empty() {
        pairs.push(("state", state));
    }
    Ok(Json(
        serde_json::json!({"redirect": with_query(&input.redirect_uri, &pairs)}),
    ))
}

#[derive(Deserialize)]
pub struct TokenRequest {
    pub grant_type: String,
    pub code: Option<String>,
    pub redirect_uri: Option<String>,
    pub client_id: Option<String>,
    pub code_verifier: Option<String>,
    pub refresh_token: Option<String>,
}
/// `POST /api/v1/oauth/token`
pub async fn token(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    Form(input): Form<TokenRequest>,
) -> Response {
    if guard::code_attempt(&s, &ip, "oauth-token").is_err() {
        return oauth_error(
            StatusCode::TOO_MANY_REQUESTS,
            "invalid_request",
            "Too many attempts",
        );
    }
    let result = match input.grant_type.as_str() {
        "authorization_code" => exchange_code(&s, &input).await,
        "refresh_token" => refresh(&s, &input).await,
        _ => {
            return oauth_error(
                StatusCode::BAD_REQUEST,
                "unsupported_grant_type",
                "Use authorization_code or refresh_token",
            );
        }
    };
    match result {
        Ok(Ok(body)) => ([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response(),
        Ok(Err(description)) => oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", description),
        Err(_) => oauth_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            "The token could not be issued",
        ),
    }
}
type Grant = std::result::Result<serde_json::Value, &'static str>;
async fn exchange_code(s: &State, input: &TokenRequest) -> Result<Grant> {
    let (Some(code), Some(verifier), Some(client_id)) =
        (&input.code, &input.code_verifier, &input.client_id)
    else {
        return Ok(Err("code, code_verifier and client_id are required"));
    };
    let Some(r) = sqlx::query("DELETE FROM oauth_codes WHERE hash=? AND expires_at>? RETURNING client_id,user_id,redirect_uri,challenge,project_id,scope,can_share")
        .bind(hash(code))
        .bind(Utc::now().timestamp())
        .fetch_optional(&s.db)
        .await?
    else {
        return Ok(Err("The code is invalid, used or expired"));
    };
    let expected = BASE64URL_NOPAD.encode(&Sha256::digest(verifier.as_bytes()));
    if r.get::<String, _>("client_id") != *client_id
        || input.redirect_uri.as_deref() != Some(r.get::<String, _>("redirect_uri").as_str())
        || expected != r.get::<String, _>("challenge")
    {
        return Ok(Err(
            "The code does not match this client, address or verifier",
        ));
    }
    let grant = id();
    sqlx::query("INSERT INTO oauth_grants(id,client_id,user_id,project_id,scope,can_share,created_at) VALUES (?,?,?,?,?,?,?)")
        .bind(&grant)
        .bind(client_id)
        .bind(r.get::<String, _>("user_id"))
        .bind(r.get::<Option<String>, _>("project_id"))
        .bind(r.get::<String, _>("scope"))
        .bind(r.get::<i64, _>("can_share"))
        .bind(now())
        .execute(&s.db)
        .await?;
    Ok(Ok(issue(s, &grant).await?))
}
async fn refresh(s: &State, input: &TokenRequest) -> Result<Grant> {
    let (Some(token), Some(client_id)) = (&input.refresh_token, &input.client_id) else {
        return Ok(Err("refresh_token and client_id are required"));
    };
    let mut tx = s.db.begin().await?;
    let Some(grant) = sqlx::query_scalar::<_, String>(
        "DELETE FROM oauth_refresh WHERE hash=? AND expires_at>? RETURNING grant_id",
    )
    .bind(hash(token))
    .bind(Utc::now().timestamp())
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(Err("The refresh token is invalid, used or expired"));
    };
    let owner: Option<String> = sqlx::query_scalar("SELECT g.client_id FROM oauth_grants g JOIN users u ON u.id=g.user_id WHERE g.id=? AND u.disabled=0")
        .bind(&grant)
        .fetch_optional(&mut *tx)
        .await?;
    if owner.as_deref() != Some(client_id.as_str()) {
        return Ok(Err("The refresh token does not belong to this client"));
    }
    tx.commit().await?;
    Ok(Ok(issue(s, &grant).await?))
}
/// A fresh one-hour access token and a rotated refresh token for a grant.
async fn issue(s: &State, grant: &str) -> Result<serde_json::Value> {
    let g = sqlx::query("SELECT g.*,c.name FROM oauth_grants g JOIN oauth_clients c ON c.id=g.client_id WHERE g.id=?")
        .bind(grant)
        .fetch_one(&s.db)
        .await?;
    let access = format!("{ACCESS_PREFIX}{}", secret());
    let refresh = format!("{REFRESH_PREFIX}{}", secret());
    let now_ts = Utc::now().timestamp();
    let mut tx = s.db.begin().await?;
    // Expired access tokens of this grant are of no use to anyone.
    sqlx::query("DELETE FROM tokens WHERE grant_id=? AND expires_at<=?")
        .bind(grant)
        .bind(now_ts)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO tokens(hash,user_id,project_id,scope,label,expires_at,created_at,grant_id,can_share) VALUES (?,?,?,?,?,?,?,?,?)")
        .bind(hash(&access))
        .bind(g.get::<String, _>("user_id"))
        .bind(g.get::<Option<String>, _>("project_id"))
        .bind(g.get::<String, _>("scope"))
        .bind(g.get::<String, _>("name"))
        .bind(now_ts + ACCESS_SECONDS)
        .bind(now())
        .bind(grant)
        .bind(g.get::<i64, _>("can_share"))
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO oauth_refresh(hash,grant_id,expires_at) VALUES (?,?,?)")
        .bind(hash(&refresh))
        .bind(grant)
        .bind(now_ts + REFRESH_SECONDS)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let mut scope = g.get::<String, _>("scope");
    if g.get::<i64, _>("can_share") != 0 {
        scope.push_str(" share");
    }
    Ok(serde_json::json!({
        "access_token": access,
        "token_type": "Bearer",
        "expires_in": ACCESS_SECONDS,
        "refresh_token": refresh,
        "scope": scope,
    }))
}
#[derive(Deserialize)]
pub struct Revocation {
    pub token: String,
}
/// `POST /api/v1/oauth/revoke` (RFC 7009): a refresh token ends its whole grant; an access token
/// ends itself. Always 200.
pub async fn revoke(
    ExtractState(s): ExtractState<State>,
    Form(input): Form<Revocation>,
) -> StatusCode {
    let h = hash(&input.token);
    if let Ok(Some(grant)) =
        sqlx::query_scalar::<_, String>("SELECT grant_id FROM oauth_refresh WHERE hash=?")
            .bind(&h)
            .fetch_optional(&s.db)
            .await
    {
        let _ = sqlx::query("DELETE FROM oauth_grants WHERE id=?")
            .bind(grant)
            .execute(&s.db)
            .await;
    } else {
        let _ = sqlx::query("DELETE FROM tokens WHERE hash=? AND grant_id IS NOT NULL")
            .bind(&h)
            .execute(&s.db)
            .await;
    }
    StatusCode::OK
}

/// `GET /api/v1/oauth/grants`: applications connected to your account.
pub async fn grants(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.human()?;
    let rows = sqlx::query("SELECT g.*,c.name,(SELECT max(t.last_used_at) FROM tokens t WHERE t.grant_id=g.id) AS last_used_at FROM oauth_grants g JOIN oauth_clients c ON c.id=g.client_id WHERE g.user_id=? ORDER BY g.created_at DESC")
        .bind(&caller.user)
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.get::<String, _>("id"),
                    "name": r.get::<String, _>("name"),
                    "project_id": r.get::<Option<String>, _>("project_id"),
                    "scope": r.get::<String, _>("scope"),
                    "can_share": r.get::<i64, _>("can_share") != 0,
                    "created_at": r.get::<String, _>("created_at"),
                    "last_used_at": r.get::<Option<i64>, _>("last_used_at"),
                })
            })
            .collect(),
    ))
}
/// `DELETE /api/v1/oauth/grants/{grant}`: disconnects an application everywhere.
pub async fn revoke_grant(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(grant): Path<String>,
) -> Result<StatusCode> {
    caller.human()?;
    let name: String = sqlx::query_scalar("SELECT c.name FROM oauth_grants g JOIN oauth_clients c ON c.id=g.client_id WHERE g.id=? AND g.user_id=?")
        .bind(&grant)
        .bind(&caller.user)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    sqlx::query("DELETE FROM oauth_grants WHERE id=?")
        .bind(&grant)
        .execute(&s.db)
        .await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "oauth_revoked",
        Some(&caller.user),
        None,
        Some(name),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::valid_redirect;
    #[test]
    fn redirect_addresses() {
        assert!(valid_redirect("https://claude.ai/api/mcp/auth_callback"));
        assert!(valid_redirect("http://localhost:6274/callback"));
        assert!(valid_redirect("http://127.0.0.1:33418/cb"));
        assert!(!valid_redirect("http://evil.example.com/cb"));
        assert!(!valid_redirect("javascript:alert(1)"));
        assert!(!valid_redirect("https://claude.ai/cb#frag"));
    }
}
