//! Single sign-on with any OpenID Connect provider (Google, Microsoft, Authentik, Keycloak…),
//! using the authorization code flow with PKCE. People link the provider to their account from
//! Settings; with `SUPERSYNC_OIDC_AUTO_CREATE` new people get an account on first sign-in.
//!
//! The ID token comes straight from the provider's token endpoint over TLS, so, as OpenID Connect
//! Core §3.1.3.7 allows, the TLS connection vouches for it; its issuer, audience, expiry and nonce
//! are still checked.
//!
//! The browser that starts a sign-in gets a random value in a short-lived cookie that only the
//! callback receives, and the stored state is keyed by it too, so a callback replayed in someone
//! else's browser (to sign them into the attacker's account, or link the attacker's identity to
//! theirs) finds nothing.
use super::auth::{Caller, cookie, session};
use super::guard::{self, ClientIp};
use super::*;
use axum::extract::{Path, Query, State as ExtractState};
use axum::http::{HeaderMap, header};
use data_encoding::{BASE64URL, BASE64URL_NOPAD};
use sqlx::Row;

#[derive(Clone, Debug)]
pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// Button label: "Sign in with {name}".
    pub name: String,
    /// Create accounts for people the provider vouches for (verified email).
    pub auto_create: bool,
    /// With `auto_create`, only these email domains; empty allows any.
    pub allowed_domains: Vec<String>,
    pub scopes: String,
}

const STATE_SECONDS: i64 = 600;
const BROWSER_COOKIE: &str = "ss_oidc";
const CALLBACK_PATH: &str = "/api/v1/auth/oidc/callback";

/// Lax, not Strict: the provider sends the browser back with a cross-site navigation.
fn browser_cookie(s: &State, value: &str, max_age: i64) -> String {
    let secure = if s.config.secure_cookies {
        "; Secure"
    } else {
        ""
    };
    format!(
        "{BROWSER_COOKIE}={value}; HttpOnly; SameSite=Lax; Path={CALLBACK_PATH}; Max-Age={max_age}{secure}"
    )
}
fn browser_value(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .find_map(|c| c.trim().strip_prefix(BROWSER_COOKIE)?.strip_prefix('='))
        .filter(|v| !v.is_empty() && v.len() <= 128)
}
/// The stored key for a state: only the browser holding the cookie can produce it.
fn state_key(state: &str, browser: &str) -> String {
    hash(format!("{state}.{browser}"))
}

fn config(s: &State) -> Result<&OidcConfig> {
    s.config.oidc.as_ref().ok_or_else(|| {
        Error(
            StatusCode::NOT_FOUND,
            "sso_off",
            "Single sign-on is not set up on this server".into(),
        )
    })
}
/// Plain HTTP only for a provider on this machine (development and tests).
fn secure_enough(url: &str) -> bool {
    url.starts_with("https://")
        || url.starts_with("http://127.0.0.1")
        || url.starts_with("http://localhost")
}
async fn discovery(s: &State) -> Result<&serde_json::Value> {
    let cfg = config(s)?;
    s.oidc_discovery
        .get_or_try_init(|| async {
            let url = format!(
                "{}/.well-known/openid-configuration",
                cfg.issuer.trim_end_matches('/')
            );
            let failed = |e: String| {
                Error(
                    StatusCode::BAD_GATEWAY,
                    "sso_unavailable",
                    format!("The sign-in provider did not answer: {e}"),
                )
            };
            let doc: serde_json::Value = reqwest::Client::new()
                .get(&url)
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
                .map_err(|e| failed(e.to_string()))?
                .error_for_status()
                .map_err(|e| failed(e.to_string()))?
                .json()
                .await
                .map_err(|e| failed(e.to_string()))?;
            for key in ["authorization_endpoint", "token_endpoint"] {
                if !doc[key].as_str().is_some_and(secure_enough) {
                    return Err(failed(format!("{key} must use https")));
                }
            }
            Ok(doc)
        })
        .await
}
fn redirect_uri(s: &State) -> Result<String> {
    Ok(format!(
        "{}{CALLBACK_PATH}",
        s.config
            .public_url
            .as_deref()
            .ok_or_else(|| Error::bad("SUPERSYNC_PUBLIC_URL is required for single sign-on"))?
    ))
}
fn to(location: &str) -> Response {
    (
        StatusCode::FOUND,
        [(header::LOCATION, location.to_string())],
    )
        .into_response()
}
/// Where the provider's sign-in page is, with a fresh state, nonce and PKCE challenge, and the
/// cookie that ties the sign-in to this browser.
async fn authorize_url(s: &State, link_user: Option<&str>) -> Result<(String, String)> {
    let cfg = config(s)?;
    let doc = discovery(s).await?;
    let state = secret();
    let browser = secret();
    let nonce = secret();
    let verifier = format!("{}{}", secret(), secret());
    let challenge = BASE64URL_NOPAD.encode(&Sha256::digest(verifier.as_bytes()));
    sqlx::query(
        "INSERT INTO oidc_states(hash,verifier,nonce,link_user,expires_at) VALUES (?,?,?,?,?)",
    )
    .bind(state_key(&state, &browser))
    .bind(&verifier)
    .bind(&nonce)
    .bind(link_user)
    .bind(Utc::now().timestamp() + STATE_SECONDS)
    .execute(&s.db)
    .await?;
    let mut url = reqwest::Url::parse(doc["authorization_endpoint"].as_str().unwrap_or_default())
        .map_err(|_| Error::bad("The provider's sign-in address is invalid"))?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &cfg.client_id)
        .append_pair("redirect_uri", &redirect_uri(s)?)
        .append_pair("scope", &cfg.scopes)
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    Ok((url.into(), browser_cookie(s, &browser, STATE_SECONDS)))
}
/// `GET /api/v1/auth/oidc/start`: sends the browser to the provider to sign in. Each call stores
/// a state, so it counts against the address like other code endpoints.
pub async fn start(ExtractState(s): ExtractState<State>, ip: ClientIp) -> Response {
    let started = async {
        guard::code_attempt(&s, &ip, "oidc")?;
        authorize_url(&s, None).await
    };
    match started.await {
        Ok((url, set)) => {
            let mut response = to(&url);
            if let Ok(set) = HeaderValue::from_str(&set) {
                response.headers_mut().append(header::SET_COOKIE, set);
            }
            response
        }
        Err(Error(_, code, _)) => to(&format!("/?sso_error={code}")),
    }
}
/// `POST /api/v1/me/identities`: where to go to link the provider to the signed-in account. The
/// web UI fetches it, so the browser keeps the cookie for the callback.
pub async fn link(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
) -> Result<Response> {
    caller.human()?;
    guard::code_attempt(&s, &ip, "oidc")?;
    let (url, set) = authorize_url(&s, Some(&caller.user)).await?;
    Ok((
        [(header::SET_COOKIE, set)],
        Json(serde_json::json!({ "url": url })),
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct Callback {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
}
/// `GET /api/v1/auth/oidc/callback`: the provider sends the browser back here.
pub async fn callback(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    headers: HeaderMap,
    Query(q): Query<Callback>,
) -> Response {
    let mut response = match finish(&s, &ip, &headers, q).await {
        Ok(response) => response,
        Err(Error(_, code, message)) => {
            tracing::info!(code, message, "single sign-on refused");
            to(&format!("/?sso_error={code}"))
        }
    };
    // The browser cookie is single-use, like the state.
    if let Ok(clear) = HeaderValue::from_str(&browser_cookie(&s, "", 0)) {
        response.headers_mut().append(header::SET_COOKIE, clear);
    }
    response
}
struct Claims {
    subject: String,
    email: Option<String>,
    email_verified: bool,
    username: Option<String>,
    name: Option<String>,
}
async fn finish(s: &State, ip: &ClientIp, headers: &HeaderMap, q: Callback) -> Result<Response> {
    let cfg = config(s)?;
    if q.error.is_some() {
        return Err(Error::bad("The provider did not sign you in").code("sso_cancelled"));
    }
    let (Some(code), Some(state)) = (q.code, q.state) else {
        return Err(Error::bad("Incomplete answer from the provider").code("sso_failed"));
    };
    let expired = || Error::bad("The sign-in took too long; try again").code("sso_expired");
    // Without this browser's cookie the state can't match: the sign-in began somewhere else.
    let browser = browser_value(headers).ok_or_else(expired)?;
    let r = sqlx::query(
        "DELETE FROM oidc_states WHERE hash=? AND expires_at>? RETURNING verifier,nonce,link_user",
    )
    .bind(state_key(&state, browser))
    .bind(Utc::now().timestamp())
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(expired)?;
    let doc = discovery(s).await?;
    let failed = |why: &str| Error::bad(format!("Sign-in failed: {why}")).code("sso_failed");
    let token: serde_json::Value = reqwest::Client::new()
        .post(doc["token_endpoint"].as_str().unwrap_or_default())
        .basic_auth(&cfg.client_id, Some(&cfg.client_secret))
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri(s)?.as_str()),
            ("client_id", cfg.client_id.as_str()),
            ("code_verifier", r.get::<String, _>("verifier").as_str()),
        ])
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| failed("the provider did not answer"))?
        .error_for_status()
        .map_err(|_| failed("the provider refused the code"))?
        .json()
        .await
        .map_err(|_| failed("unexpected answer"))?;
    let id_token = token["id_token"]
        .as_str()
        .ok_or_else(|| failed("no ID token"))?;
    let payload = id_token
        .split('.')
        .nth(1)
        .ok_or_else(|| failed("malformed ID token"))?;
    let decoded = BASE64URL_NOPAD
        .decode(payload.trim_end_matches('=').as_bytes())
        .or_else(|_| BASE64URL.decode(payload.as_bytes()))
        .map_err(|_| failed("malformed ID token"))?;
    let claims: serde_json::Value =
        serde_json::from_slice(&decoded).map_err(|_| failed("malformed ID token"))?;
    let issuer = doc["issuer"].as_str().unwrap_or(&cfg.issuer);
    let audience_ok = match &claims["aud"] {
        serde_json::Value::String(a) => a == &cfg.client_id,
        serde_json::Value::Array(list) => list.iter().any(|a| a == cfg.client_id.as_str()),
        _ => false,
    };
    if claims["iss"] != issuer
        || !audience_ok
        || claims["exp"]
            .as_i64()
            .is_none_or(|exp| exp < Utc::now().timestamp() - 60)
        || claims["nonce"] != r.get::<String, _>("nonce").as_str()
    {
        return Err(failed("the ID token is not for this server"));
    }
    let claims = Claims {
        subject: claims["sub"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| failed("no subject"))?
            .to_string(),
        email: claims["email"].as_str().map(str::to_lowercase),
        email_verified: claims["email_verified"].as_bool().unwrap_or(false),
        username: claims["preferred_username"].as_str().map(str::to_string),
        name: claims["name"].as_str().map(str::to_string),
    };
    if let Some(user) = r.get::<Option<String>, _>("link_user") {
        sqlx::query("INSERT INTO identities(id,issuer,subject,user_id,email,created_at) VALUES (?,?,?,?,?,?)")
            .bind(id())
            .bind(issuer)
            .bind(&claims.subject)
            .bind(&user)
            .bind(&claims.email)
            .bind(now())
            .execute(&s.db)
            .await
            .map_err(|_| Error::conflict("That account is already linked to someone").code("sso_taken"))?;
        super::audit::note(
            s,
            Some(&user),
            "sso_linked",
            Some(&user),
            Some(ip),
            claims.email.clone(),
        )
        .await;
        return Ok(to("/settings?tab=security&sso=linked"));
    }
    let known: Option<String> = sqlx::query_scalar("SELECT i.user_id FROM identities i JOIN users u ON u.id=i.user_id WHERE i.issuer=? AND i.subject=? AND u.disabled=0")
        .bind(issuer)
        .bind(&claims.subject)
        .fetch_optional(&s.db)
        .await?;
    let user = match known {
        Some(user) => user,
        None => create(s, cfg, issuer, &claims).await?,
    };
    // Two-step sign-in applies here too: the provider stands in for the password only. The
    // challenge travels in the fragment, which never reaches a server or a Referer header.
    if let Some(challenge) = super::mfa::challenge_for(s, &user).await? {
        return Ok(to(&format!("/#sso_mfa={challenge}")));
    }
    let username: String = sqlx::query_scalar("SELECT username FROM users WHERE id=?")
        .bind(&user)
        .fetch_one(&s.db)
        .await?;
    super::audit::note(
        s,
        Some(&user),
        "login",
        Some(&user),
        Some(ip),
        Some("single sign-on".into()),
    )
    .await;
    let session = session(s, headers, ip, &user, &username).await?;
    Ok((
        StatusCode::FOUND,
        [
            (header::SET_COOKIE, cookie(s, &session.token, 30 * 86400)),
            (header::LOCATION, "/".to_string()),
        ],
    )
        .into_response())
}
/// A new account for someone the provider vouches for, when the server allows it.
async fn create(s: &State, cfg: &OidcConfig, issuer: &str, c: &Claims) -> Result<String> {
    let unlinked = || {
        Error::bad("This account is not linked; sign in with your password and link it in Settings")
            .code("sso_unlinked")
    };
    let email = c
        .email
        .as_deref()
        .filter(|_| c.email_verified && cfg.auto_create)
        .ok_or_else(unlinked)?;
    let domain = email.rsplit_once('@').map(|(_, d)| d).unwrap_or_default();
    if !cfg.allowed_domains.is_empty()
        && !cfg
            .allowed_domains
            .iter()
            .any(|d| d.eq_ignore_ascii_case(domain))
    {
        return Err(Error::bad("Your email domain may not sign up here").code("sso_domain"));
    }
    let base: String = c
        .username
        .as_deref()
        .unwrap_or_else(|| email.split('@').next().unwrap_or("user"))
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(56)
        .collect();
    let base = if base.len() < 3 {
        format!("user-{base}")
    } else {
        base
    };
    let mut username = base.clone();
    for n in 2.. {
        let taken: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE username=?")
            .bind(&username)
            .fetch_one(&s.db)
            .await?;
        if taken == 0 {
            break;
        }
        username = format!("{base}-{n}");
    }
    let user = id();
    let mut tx = s.db.begin().await?;
    // "!sso" can never match a password: these accounts sign in through the provider.
    sqlx::query("INSERT INTO users(id,username,display_name,password_hash,admin,created_at,email,email_verified) VALUES (?,?,?,'!sso',0,?,?,1)")
        .bind(&user)
        .bind(&username)
        .bind(c.name.as_deref().filter(|n| !n.trim().is_empty()).unwrap_or(&username))
        .bind(now())
        .bind(email)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO identities(id,issuer,subject,user_id,email,created_at) VALUES (?,?,?,?,?,?)",
    )
    .bind(id())
    .bind(issuer)
    .bind(&c.subject)
    .bind(&user)
    .bind(email)
    .bind(now())
    .execute(&mut *tx)
    .await?;
    super::audit::record(
        &mut *tx,
        Some(&user),
        "account_created_sso",
        Some(&user),
        None,
        Some(email.to_string()),
    )
    .await?;
    tx.commit().await?;
    Ok(user)
}
pub async fn identities(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.human()?;
    let rows = sqlx::query(
        "SELECT id,issuer,email,created_at FROM identities WHERE user_id=? ORDER BY created_at",
    )
    .bind(&caller.user)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(
        rows.iter()
            .map(|r| serde_json::json!({"id": r.get::<String, _>("id"), "issuer": r.get::<String, _>("issuer"), "email": r.get::<Option<String>, _>("email"), "created_at": r.get::<String, _>("created_at")}))
            .collect(),
    ))
}
/// Unlinks a provider; accounts without a password must keep one.
pub async fn unlink(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(identity): Path<String>,
) -> Result<StatusCode> {
    caller.human()?;
    let r = sqlx::query("SELECT u.password_hash,(SELECT count(*) FROM identities WHERE user_id=u.id) AS linked FROM users u WHERE u.id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    if r.get::<String, _>("password_hash") == "!sso" && r.get::<i64, _>("linked") <= 1 {
        return Err(Error::bad("Set a password first (ask an administrator for a reset link), or you could not sign in any more").code("needs_password"));
    }
    let removed = sqlx::query("DELETE FROM identities WHERE id=? AND user_id=?")
        .bind(&identity)
        .bind(&caller.user)
        .execute(&s.db)
        .await?;
    if removed.rows_affected() == 0 {
        return Err(Error::missing());
    }
    super::audit::note(
        &s,
        Some(&caller.user),
        "sso_unlinked",
        Some(&caller.user),
        None,
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
