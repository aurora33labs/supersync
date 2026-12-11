use super::guard::{self, ClientIp};
use super::*;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    extract::{FromRequestParts, Path, Query, State as ExtractState},
    http::{HeaderMap, Method, header, request::Parts},
};
use sqlx::Row;

#[derive(Clone)]
pub struct Caller {
    pub user: String,
    pub username: String,
    pub admin: bool,
    pub token_hash: String,
    pub project: Option<String>,
    pub scope: String,
    /// The token's name ("Claude Code"); for sessions, "Session".
    pub label: String,
    /// An agent token allowed to create public links.
    pub can_share: bool,
}
impl FromRequestParts<State> for Caller {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, s: &State) -> Result<Self> {
        let bearer = parts
            .headers
            .get("authorization")
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "));
        let token = match bearer {
            Some(token) => token,
            None => {
                let token = session_cookie(&parts.headers).ok_or_else(Error::unauthorized)?;
                // Cookies are sent automatically; writes must also carry a header other sites cannot set.
                if !matches!(parts.method, Method::GET | Method::HEAD) && !is_web(&parts.headers) {
                    return Err(Error::forbidden());
                }
                token
            }
        };
        if token.len() > 256 {
            return Err(Error::unauthorized());
        }
        let caller = Self::by_hash(s, hash(token)).await?;
        let ip = ClientIp::from_request_parts(parts, s)
            .await
            .unwrap_or_else(|e| match e {});
        caller.touch(s, &ip).await;
        Ok(caller)
    }
}
impl Caller {
    /// Record when and from where the token was last used, at most once a minute. Uses already
    /// written from the same address are remembered in memory, so most requests take no write
    /// lock at all.
    pub async fn touch(&self, s: &State, ip: &ClientIp) {
        const EVERY: Duration = Duration::from_secs(60);
        const TRACKED: usize = 10_000;
        {
            let mut seen = s.token_uses.lock().unwrap_or_else(|e| e.into_inner());
            let at = std::time::Instant::now();
            if let Some((last, last_ip)) = seen.get(&self.token_hash)
                && at.duration_since(*last) < EVERY
                && *last_ip == ip.0
            {
                return;
            }
            // Bounded: forget entries past the minute, and everything if that is not enough.
            if seen.len() >= TRACKED {
                seen.retain(|_, (last, _)| at.duration_since(*last) < EVERY);
                if seen.len() >= TRACKED {
                    seen.clear();
                }
            }
            seen.insert(self.token_hash.clone(), (at, ip.0.clone()));
        }
        let now = Utc::now().timestamp();
        let result = sqlx::query("UPDATE tokens SET last_used_at=?,last_ip=? WHERE hash=? AND (last_used_at IS NULL OR last_used_at<? OR last_ip IS NOT ?)")
            .bind(now)
            .bind(&ip.0)
            .bind(&self.token_hash)
            .bind(now - 60)
            .bind(&ip.0)
            .execute(&s.db)
            .await;
        if let Err(error) = result {
            tracing::warn!(%error, "could not record token use");
        }
    }
    /// Resolves a stored token hash; MCP tickets use it to act as the token that created them.
    pub async fn by_hash(s: &State, token_hash: String) -> Result<Self> {
        let r = sqlx::query("SELECT t.user_id,t.project_id,t.scope,t.label,t.can_share,u.username,u.admin FROM tokens t JOIN users u ON u.id=t.user_id WHERE t.hash=? AND t.expires_at>? AND u.disabled=0")
            .bind(&token_hash).bind(Utc::now().timestamp()).fetch_optional(&s.db).await?.ok_or_else(Error::unauthorized)?;
        Ok(Self {
            user: r.get("user_id"),
            username: r.get("username"),
            admin: r.get::<i64, _>("admin") != 0,
            token_hash,
            project: r.get("project_id"),
            scope: r.get("scope"),
            label: r.get("label"),
            can_share: r.get::<i64, _>("can_share") != 0,
        })
    }
}
pub const SESSION_COOKIE: &str = "ss_session";
const SESSION_DAYS: i64 = 30;
/// The web UI marks its requests with this header; it gets an HttpOnly cookie instead of a token.
pub fn is_web(headers: &HeaderMap) -> bool {
    headers
        .get("x-supersync-web")
        .is_some_and(|v| v.as_bytes() == b"1")
}
fn session_cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .find_map(|c| c.trim().strip_prefix(SESSION_COOKIE)?.strip_prefix('='))
}
pub(crate) fn cookie(s: &State, value: &str, max_age: i64) -> String {
    let secure = if s.config.secure_cookies {
        "; Secure"
    } else {
        ""
    };
    format!(
        "{SESSION_COOKIE}={value}; HttpOnly; SameSite=Strict; Path=/api; Max-Age={max_age}{secure}"
    )
}
/// Web logins keep the token in the cookie only, so page scripts never see it.
pub(crate) fn session_response(
    s: &State,
    headers: &HeaderMap,
    mut session: supersync_core::Session,
) -> Response {
    if !is_web(headers) {
        return Json(session).into_response();
    }
    let set = cookie(s, &session.token, SESSION_DAYS * 86400);
    session.token = String::new();
    ([(header::SET_COOKIE, set)], Json(session)).into_response()
}
impl Caller {
    pub fn human(&self) -> Result<()> {
        if self.scope != "session" {
            Err(Error::forbidden())
        } else {
            Ok(())
        }
    }
    pub async fn role(&self, s: &State, project: &str, write: bool) -> Result<String> {
        if self.project.as_deref().is_some_and(|p| p != project) || (write && self.scope == "read")
        {
            return Err(Error::forbidden());
        }
        let role: Option<String> =
            sqlx::query_scalar("SELECT role FROM members WHERE project_id=? AND user_id=?")
                .bind(project)
                .bind(&self.user)
                .fetch_optional(&s.db)
                .await?;
        let role = match role {
            Some(role) => role,
            // Administrators signed in on the web act as owners of every project. Their agent
            // tokens don't: those stay limited to the projects they belong to.
            None if self.admin && self.scope == "session" => {
                let exists: bool =
                    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id=?)")
                        .bind(project)
                        .fetch_one(&s.db)
                        .await?;
                if !exists {
                    return Err(Error::forbidden());
                }
                if write {
                    super::audit::note(
                        s,
                        Some(&self.user),
                        "admin_override",
                        Some(project),
                        None,
                        None,
                    )
                    .await;
                }
                "owner".into()
            }
            None => return Err(Error::forbidden()),
        };
        if write && role == "reader" {
            return Err(Error::forbidden());
        }
        Ok(role)
    }
    /// Whether an administrator reaches this project only through their administrator access.
    pub(crate) fn sees_all(&self) -> bool {
        self.admin && self.scope == "session"
    }
    pub async fn owner(&self, s: &State, project: &str) -> Result<()> {
        self.human()?;
        if self.role(s, project, true).await? != "owner" {
            return Err(Error::forbidden());
        }
        Ok(())
    }
}
/// Changes someone's username. Records keep pointing at the account by id; only `@mentions`
/// written before keep the old name as text.
pub(crate) async fn rename_user(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    user: &str,
    username: &str,
    by: &str,
) -> Result<()> {
    validate_username(username)?;
    let old: String = sqlx::query_scalar("SELECT username FROM users WHERE id=?")
        .bind(user)
        .fetch_one(&mut **tx)
        .await?;
    if old == username {
        return Ok(());
    }
    let taken: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE lower(username)=lower(?) AND id!=?")
            .bind(username)
            .bind(user)
            .fetch_one(&mut **tx)
            .await?;
    if taken > 0 {
        return Err(Error::conflict("That username is taken").code("username_taken"));
    }
    sqlx::query("UPDATE users SET username=? WHERE id=?")
        .bind(username)
        .bind(user)
        .execute(&mut **tx)
        .await?;
    super::audit::record(
        &mut **tx,
        Some(by),
        "username_changed",
        Some(user),
        None,
        Some(format!("{old} → {username}")),
    )
    .await?;
    Ok(())
}
#[derive(Deserialize)]
pub struct UserQuery {
    pub q: String,
}
/// `GET /api/v1/users?q=`: people on this server whose username or name matches, to pick
/// whom to add to a project. Never shows email addresses.
pub async fn search_users(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Query(input): Query<UserQuery>,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.human()?;
    s.limits
        .hit(format!("user-search:{}", caller.user), 120, 60)?;
    let q = input.q.trim().to_lowercase();
    if q.is_empty() || q.len() > 64 {
        return Ok(Json(vec![]));
    }
    let like = format!(
        "%{}%",
        q.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    let rows = sqlx::query(
        "SELECT id,username,display_name FROM users
         WHERE disabled=0 AND password_hash!='!' AND (lower(username) LIKE ?1 ESCAPE '\\' OR lower(display_name) LIKE ?1 ESCAPE '\\')
         ORDER BY lower(username)=?2 DESC, lower(username) LIKE ?3 ESCAPE '\\' DESC, lower(username) LIMIT 10",
    )
    .bind(&like)
    .bind(&q)
    .bind(format!("{}%", &like[1..]))
    .fetch_all(&s.db)
    .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.get::<String, _>("id"),
                    "username": r.get::<String, _>("username"),
                    "display_name": r.get::<String, _>("display_name"),
                })
            })
            .collect(),
    ))
}
pub fn validate_username(username: &str) -> Result<()> {
    if !(3..=64).contains(&username.len())
        || !username
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(
            Error::bad("Username: use 3–64 letters, numbers, hyphens or underscores")
                .code("invalid_username"),
        );
    }
    Ok(())
}
pub fn password_hash(password: &str) -> anyhow::Result<String> {
    if !(12..=1024).contains(&password.len()) {
        anyhow::bail!("The password must be between 12 and 1024 bytes");
    }
    let salt = SaltString::encode_b64(uuid::Uuid::new_v4().as_bytes())
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!(e.to_string()))?
        .to_string())
}
pub(crate) async fn hashed(s: &State, password: String) -> Result<String> {
    if !(12..=1024).contains(&password.len()) {
        return Err(
            Error::bad("The password must be between 12 and 1024 bytes").code("password_length")
        );
    }
    let permit = s
        .password_jobs
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| Error::bad("The server is shutting down"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        password_hash(&password)
    })
    .await
    .map_err(|_| Error::bad("The password could not be processed"))?
    .map_err(|_| Error::bad("Invalid password"))
}
/// Secrets carry a recognisable prefix so leaked ones are easy to spot (and to scan for).
pub const SESSION_PREFIX: &str = "ss_ses_";
pub const TOKEN_PREFIX: &str = "ss_pat_";
pub(crate) async fn session(
    s: &State,
    headers: &HeaderMap,
    ip: &ClientIp,
    user: &str,
    username: &str,
) -> Result<supersync_core::Session> {
    let token = format!("{SESSION_PREFIX}{}", secret());
    let agent: Option<String> = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.chars().take(300).collect());
    sqlx::query("INSERT INTO tokens(hash,user_id,project_id,scope,label,expires_at,created_at,last_used_at,last_ip,user_agent) VALUES (?,?,NULL,'session','Session',?,?,?,?,?)")
        .bind(hash(&token))
        .bind(user)
        .bind(Utc::now().timestamp() + SESSION_DAYS * 86400)
        .bind(now())
        .bind(Utc::now().timestamp())
        .bind(&ip.0)
        .bind(agent)
        .execute(&s.db)
        .await?;
    Ok(supersync_core::Session {
        token,
        user_id: user.into(),
        username: username.into(),
    })
}
/// Whether `password` matches a stored PHC string (`$argon2id$v=19$...`).
fn verify_hash(encoded: &str, password: &str) -> bool {
    PasswordHash::new(encoded)
        .map(|p| {
            Argon2::default()
                .verify_password(password.as_bytes(), &p)
                .is_ok()
        })
        .unwrap_or(false)
}
/// Check a password; unknown users (`None`) still cost Argon2 work so timing does not reveal accounts.
pub(crate) async fn verify(s: &State, encoded: Option<String>, password: String) -> Result<bool> {
    let permit = s
        .password_jobs
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| Error::unauthorized())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        match encoded {
            Some(h) => verify_hash(&h, &password),
            None => {
                let _ = password_hash("unused-dummy-password");
                false
            }
        }
    })
    .await
    .map_err(|_| Error::unauthorized())
}
/// Confirms the signed-in person's password before a sensitive change (email, two-step
/// sign-in, closing the account), so a stolen session alone can't take the account over.
/// Accounts that sign in only through single sign-on have no password: they get a reset link
/// from an administrator first, as for unlinking their last provider.
pub(crate) async fn check_password(
    s: &State,
    ip: &ClientIp,
    caller: &Caller,
    password: &str,
) -> Result<()> {
    guard::password_attempt(s, ip, &caller.username)?;
    let encoded: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    if encoded == "!sso" {
        return Err(Error::bad(
            "Set a password first (ask an administrator for a reset link) to change this",
        )
        .code("needs_password"));
    }
    if password.len() > 1024 || !verify(s, Some(encoded), password.to_string()).await? {
        return Err(Error::bad("The password is not correct").code("wrong_password"));
    }
    Ok(())
}
pub async fn login(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(input): Json<supersync_core::Login>,
) -> Result<Response> {
    validate_username(&input.username)?;
    if input.password.len() > 1024 {
        return Err(Error::unauthorized());
    }
    guard::password_attempt(&s, &ip, &input.username)?;
    let r = sqlx::query("SELECT id,password_hash,disabled FROM users WHERE username=?")
        .bind(&input.username)
        .fetch_optional(&s.db)
        .await?;
    if guard::account_under_attack(&s, &input.username)
        && !known_address(&s, r.as_ref(), &ip).await?
    {
        return Err(guard::too_many_attempts());
    }
    let encoded = r.as_ref().map(|r| r.get::<String, _>("password_hash"));
    if !verify(&s, encoded, input.password).await? {
        guard::password_failed(&s, &input.username);
        let user = r.as_ref().map(|r| r.get::<String, _>("id"));
        super::audit::note(
            &s,
            None,
            "login_failed",
            user.as_deref(),
            Some(&ip),
            Some(input.username.clone()),
        )
        .await;
        return Err(Error::unauthorized());
    }
    guard::password_ok(&s, &ip, &input.username);
    let r = r.ok_or_else(Error::unauthorized)?;
    if r.get::<i64, _>("disabled") != 0 {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "account_disabled",
            "This account is disabled; ask an administrator".into(),
        ));
    }
    let user: String = r.get("id");
    // With two-step sign-in on, the password only opens a short challenge for the code.
    if let Some(challenge) = super::mfa::challenge_for(&s, &user).await? {
        return Ok(
            Json(serde_json::json!({"mfa_required": true, "challenge": challenge})).into_response(),
        );
    }
    super::audit::note(&s, Some(&user), "login", Some(&user), Some(&ip), None).await;
    let session = session(&s, &headers, &ip, &user, &input.username).await?;
    Ok(session_response(&s, &headers, session))
}
/// Whether the account has a session or token last used from this address.
async fn known_address(
    s: &State,
    user: Option<&sqlx::sqlite::SqliteRow>,
    ip: &ClientIp,
) -> Result<bool> {
    let Some(user) = user else { return Ok(false) };
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM tokens WHERE user_id=? AND last_ip=? LIMIT 1")
            .bind(user.get::<String, _>("id"))
            .bind(&ip.0)
            .fetch_optional(&s.db)
            .await?;
    Ok(found.is_some())
}
#[derive(Deserialize)]
pub struct Accept {
    pub invite: String,
    pub username: String,
    pub password: String,
    pub display_name: String,
}
pub async fn accept(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(input): Json<Accept>,
) -> Result<Response> {
    guard::code_attempt(&s, &ip, "invite")?;
    validate_username(&input.username)?;
    text(&input.display_name, 200, "Name")?;
    // Cheap checks first: a bad invite must not cost an Argon2 hash.
    let valid: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM invites WHERE hash=? AND used=0 AND expires_at>?")
            .bind(hash(&input.invite))
            .bind(Utc::now().timestamp())
            .fetch_optional(&s.db)
            .await?;
    if valid.is_none() {
        return Err(
            Error::bad("This invitation is invalid, used or expired").code("invalid_invite")
        );
    }
    let ph = hashed(&s, input.password).await?;
    let user = id();
    let mut tx = s.db.begin().await?;
    let r=sqlx::query("UPDATE invites SET used=1 WHERE hash=? AND used=0 AND expires_at>? RETURNING project_id,role").bind(hash(&input.invite)).bind(Utc::now().timestamp()).fetch_optional(&mut *tx).await?.ok_or_else(||Error::bad("This invitation is invalid, used or expired").code("invalid_invite"))?;
    let exists: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE username=?")
        .bind(&input.username)
        .fetch_one(&mut *tx)
        .await?;
    if exists > 0 {
        return Err(
            Error::conflict("That username already exists; sign in to join").code("username_taken"),
        );
    }
    sqlx::query("INSERT INTO users(id,username,display_name,password_hash,admin,created_at) VALUES (?,?,?,?,0,?)")
        .bind(&user)
        .bind(&input.username)
        .bind(&input.display_name)
        .bind(ph)
        .bind(now())
        .execute(&mut *tx)
        .await?;
    if let Some(project) = r.get::<Option<String>, _>("project_id") {
        sqlx::query("INSERT INTO members VALUES (?,?,?)")
            .bind(&project)
            .bind(&user)
            .bind(r.get::<String, _>("role"))
            .execute(&mut *tx)
            .await?;
        super::content::event_tx(&mut tx, &project, None, "member_joined", user.as_str()).await?;
    }
    tx.commit().await?;
    let session = session(&s, &headers, &ip, &user, &input.username).await?;
    Ok(session_response(&s, &headers, session))
}
#[derive(Deserialize)]
pub struct Invite {
    pub role: String,
}
pub async fn invite(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<Invite>,
) -> Result<Json<TokenResult>> {
    caller.owner(&s, &project).await?;
    if !["editor", "reader"].contains(&input.role.as_str()) {
        return Err(Error::bad("Invalid role"));
    }
    Ok(Json(new_invite(&s, Some(&project), &input.role).await?))
}
/// Single-use invitation valid for seven days; without a project it only creates an account.
pub(crate) async fn new_invite(
    s: &State,
    project: Option<&str>,
    role: &str,
) -> Result<TokenResult> {
    let token = secret();
    let expiry = Utc::now().timestamp() + 7 * 86400;
    sqlx::query("INSERT INTO invites VALUES (?,?,?,?,0)")
        .bind(hash(&token))
        .bind(project)
        .bind(role)
        .bind(expiry)
        .execute(&s.db)
        .await?;
    Ok(TokenResult {
        token,
        expires_at: expiry,
    })
}
#[derive(Deserialize)]
pub struct InviteCode {
    pub invite: String,
}
fn invalid_invite() -> Error {
    Error(
        StatusCode::NOT_FOUND,
        "invalid_invite",
        "This invitation is invalid, used or expired".into(),
    )
}
/// Public: lets the invite page say what the code grants before anyone signs up.
pub async fn lookup_invite(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    Json(input): Json<InviteCode>,
) -> Result<Json<serde_json::Value>> {
    guard::code_attempt(&s, &ip, "invite")?;
    if input.invite.len() > 256 {
        return Err(invalid_invite());
    }
    let r = sqlx::query("SELECT i.role,i.expires_at,p.name FROM invites i LEFT JOIN projects p ON p.id=i.project_id WHERE i.hash=? AND i.used=0 AND i.expires_at>?")
        .bind(hash(&input.invite))
        .bind(Utc::now().timestamp())
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(invalid_invite)?;
    Ok(Json(serde_json::json!({
        "project_name": r.get::<Option<String>, _>("name"),
        "role": r.get::<String, _>("role"),
        "expires_at": r.get::<i64, _>("expires_at"),
    })))
}
/// Existing users redeem a project invitation; it upgrades a reader but never demotes anyone.
pub async fn join(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
    Json(input): Json<InviteCode>,
) -> Result<Json<supersync_core::Project>> {
    caller.human()?;
    guard::code_attempt(&s, &ip, "invite")?;
    let mut tx = s.db.begin().await?;
    let r = sqlx::query("UPDATE invites SET used=1 WHERE hash=? AND used=0 AND expires_at>? RETURNING project_id,role")
        .bind(hash(&input.invite))
        .bind(Utc::now().timestamp())
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(invalid_invite)?;
    let project = r.get::<Option<String>, _>("project_id").ok_or_else(|| {
        Error::bad("This invitation is for creating a new account").code("invite_for_new_account")
    })?;
    sqlx::query("INSERT INTO members VALUES (?,?,?) ON CONFLICT(project_id,user_id) DO UPDATE SET role=excluded.role WHERE members.role='reader'")
        .bind(&project)
        .bind(&caller.user)
        .bind(r.get::<String, _>("role"))
        .execute(&mut *tx)
        .await?;
    super::content::event_tx(&mut tx, &project, None, "member_joined", &caller).await?;
    let p = sqlx::query("SELECT p.*,m.role FROM projects p JOIN members m ON m.project_id=p.id WHERE p.id=? AND m.user_id=?")
        .bind(&project)
        .bind(&caller.user)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(super::content::project_row(&p)))
}
#[derive(Deserialize)]
pub struct ChangePassword {
    pub current: String,
    pub new: String,
    /// Also revoke agent tokens (the default): a token made from a stolen session must not
    /// outlive the password change.
    pub revoke_tokens: Option<bool>,
}
/// Changing the password signs out every other session, and by default revokes agent tokens.
pub async fn change_password(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
    Json(input): Json<ChangePassword>,
) -> Result<StatusCode> {
    caller.human()?;
    let wrong = || Error::bad("The current password is not correct").code("wrong_password");
    if input.current.len() > 1024 {
        return Err(wrong());
    }
    guard::password_attempt(&s, &ip, &caller.username)?;
    let encoded: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    if !verify(&s, Some(encoded), input.current).await? {
        return Err(wrong());
    }
    guard::password_ok(&s, &ip, &caller.username);
    let ph = hashed(&s, input.new).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE users SET password_hash=? WHERE id=?")
        .bind(ph)
        .bind(&caller.user)
        .execute(&mut *tx)
        .await?;
    // A reset code asked for before the change must not undo it.
    sqlx::query("DELETE FROM reset_codes WHERE user_id=?")
        .bind(&caller.user)
        .execute(&mut *tx)
        .await?;
    let scopes = if input.revoke_tokens.unwrap_or(true) {
        "DELETE FROM tokens WHERE user_id=? AND hash!=?"
    } else {
        "DELETE FROM tokens WHERE user_id=? AND scope='session' AND hash!=?"
    };
    sqlx::query(scopes)
        .bind(&caller.user)
        .bind(&caller.token_hash)
        .execute(&mut *tx)
        .await?;
    if input.revoke_tokens.unwrap_or(true) {
        // Connected apps could otherwise mint new tokens from their refresh tokens.
        sqlx::query("DELETE FROM oauth_grants WHERE user_id=?")
            .bind(&caller.user)
            .execute(&mut *tx)
            .await?;
    }
    super::audit::record(
        &mut *tx,
        Some(&caller.user),
        "password_changed",
        Some(&caller.user),
        Some(&ip),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn logout(ExtractState(s): ExtractState<State>, caller: Caller) -> Result<Response> {
    sqlx::query("DELETE FROM tokens WHERE hash=?")
        .bind(caller.token_hash)
        .execute(&s.db)
        .await?;
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie(&s, "", 0))],
    )
        .into_response())
}
pub async fn me(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<serde_json::Value>> {
    let r = sqlx::query("SELECT username,display_name,email,email_verified,pending_email,notify_email,totp_secret IS NOT NULL AS totp,(SELECT count(*) FROM identities WHERE user_id=users.id) AS identities FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    Ok(Json(serde_json::json!({
        "id": caller.user,
        "username": r.get::<String, _>("username"),
        "display_name": r.get::<String, _>("display_name"),
        "admin": caller.admin,
        "scope": caller.scope,
        "email": r.get::<Option<String>, _>("email"),
        "email_verified": r.get::<i64, _>("email_verified") != 0,
        "pending_email": r.get::<Option<String>, _>("pending_email"),
        "notify_email": r.get::<i64, _>("notify_email") != 0,
        "totp": r.get::<i64, _>("totp") != 0,
        "identities": r.get::<i64, _>("identities"),
    })))
}
#[derive(Deserialize)]
pub struct Profile {
    pub display_name: Option<String>,
    pub username: Option<String>,
    /// Email digests of notifications (needs a verified address).
    pub notify_email: Option<bool>,
}
/// People choose how others see them and the name they sign in with.
pub async fn update_me(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Json(input): Json<Profile>,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    if let Some(username) = &input.username {
        let mut tx = s.db.begin().await?;
        rename_user(&mut tx, &caller.user, username.trim(), &caller.user).await?;
        tx.commit().await?;
    }
    if let Some(name) = &input.display_name {
        let name = name.trim();
        text(name, 200, "Name")?;
        sqlx::query("UPDATE users SET display_name=? WHERE id=?")
            .bind(name)
            .bind(&caller.user)
            .execute(&s.db)
            .await?;
    }
    if let Some(notify) = input.notify_email {
        sqlx::query("UPDATE users SET notify_email=? WHERE id=?")
            .bind(notify)
            .bind(&caller.user)
            .execute(&s.db)
            .await?;
    }
    me(ExtractState(s), caller).await
}
#[derive(Deserialize)]
pub struct NewToken {
    /// `None` makes a token for every project the user belongs to.
    pub project_id: Option<String>,
    pub scope: String,
    pub label: String,
    /// Lifetime in days, 1–365; 90 by default.
    pub days: Option<i64>,
}
pub async fn create_token(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Json(input): Json<NewToken>,
) -> Result<Json<TokenResult>> {
    caller.human()?;
    if let Some(project) = &input.project_id {
        caller.role(&s, project, input.scope == "write").await?;
    }
    if !["read", "write"].contains(&input.scope.as_str()) {
        return Err(Error::bad("Invalid permission"));
    }
    text(&input.label, 200, "Token name")?;
    let days = input.days.unwrap_or(90);
    if !(1..=365).contains(&days) {
        return Err(Error::bad("Tokens last between 1 and 365 days"));
    }
    let token = format!("{TOKEN_PREFIX}{}", secret());
    let expiry = Utc::now().timestamp() + days * 86400;
    sqlx::query("INSERT INTO tokens(hash,user_id,project_id,scope,label,expires_at,created_at) VALUES (?,?,?,?,?,?,?)")
        .bind(hash(&token))
        .bind(&caller.user)
        .bind(&input.project_id)
        .bind(&input.scope)
        .bind(&input.label)
        .bind(expiry)
        .bind(now())
        .execute(&s.db)
        .await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "token_created",
        Some(&caller.user),
        None,
        Some(label_for_log(
            &input.label,
            &input.scope,
            input.project_id.as_deref(),
        )),
    )
    .await;
    Ok(Json(TokenResult {
        token,
        expires_at: expiry,
    }))
}
fn label_for_log(label: &str, scope: &str, project: Option<&str>) -> String {
    format!(
        "{label} ({scope}{})",
        project.map(|p| format!(", {p}")).unwrap_or_default()
    )
}
pub async fn list_tokens(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.human()?;
    let rows = sqlx::query(
        "SELECT hash,label,scope,project_id,expires_at,created_at,last_used_at,last_ip,user_agent FROM tokens WHERE user_id=? AND grant_id IS NULL ORDER BY created_at DESC",
    )
    .bind(&caller.user)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                let id = r.get::<String, _>("hash");
                serde_json::json!({
                    "current": id == caller.token_hash,
                    "id": id,
                    "label": r.get::<String, _>("label"),
                    "scope": r.get::<String, _>("scope"),
                    "project_id": r.get::<Option<String>, _>("project_id"),
                    "expires_at": r.get::<i64, _>("expires_at"),
                    "created_at": r.get::<String, _>("created_at"),
                    "last_used_at": r.get::<Option<i64>, _>("last_used_at"),
                    "last_ip": r.get::<Option<String>, _>("last_ip"),
                    "user_agent": r.get::<Option<String>, _>("user_agent"),
                })
            })
            .collect(),
    ))
}
#[derive(Deserialize)]
pub struct TokenUpdate {
    pub label: String,
}
pub async fn rename_token(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(token): Path<String>,
    Json(input): Json<TokenUpdate>,
) -> Result<StatusCode> {
    caller.human()?;
    let label = input.label.trim();
    text(label, 200, "Token name")?;
    let updated =
        sqlx::query("UPDATE tokens SET label=? WHERE hash=? AND user_id=? AND scope!='session'")
            .bind(label)
            .bind(token)
            .bind(&caller.user)
            .execute(&s.db)
            .await?;
    if updated.rows_affected() == 0 {
        return Err(Error::missing());
    }
    Ok(StatusCode::NO_CONTENT)
}
/// What one of your agent tokens did recently, in projects you can still see.
pub async fn token_events(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(token): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.human()?;
    let rows = sqlx::query("SELECT e.seq,e.project_id,e.item_id,e.action,e.created_at,p.name AS project_name FROM events e JOIN projects p ON p.id=e.project_id JOIN members m ON m.project_id=e.project_id AND m.user_id=e.author_id WHERE e.token_hash=? AND e.author_id=? ORDER BY e.seq DESC LIMIT 100")
        .bind(token)
        .bind(&caller.user)
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                serde_json::json!({
                    "seq": r.get::<i64, _>("seq"),
                    "project_id": r.get::<String, _>("project_id"),
                    "project_name": r.get::<String, _>("project_name"),
                    "item_id": r.get::<Option<String>, _>("item_id"),
                    "action": r.get::<String, _>("action"),
                    "created_at": r.get::<String, _>("created_at"),
                })
            })
            .collect(),
    ))
}
#[derive(Deserialize)]
pub struct DeleteAccount {
    pub password: String,
}
/// Closes your own account after checking the password. See `admin::retire_user`.
pub async fn delete_me(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
    Json(input): Json<DeleteAccount>,
) -> Result<Response> {
    caller.human()?;
    guard::password_attempt(&s, &ip, &caller.username)?;
    let encoded: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    if input.password.len() > 1024 || !verify(&s, Some(encoded), input.password).await? {
        return Err(Error::bad("The password is not correct").code("wrong_password"));
    }
    super::admin::retire_user(&s, &caller.user).await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "account_closed",
        Some(&caller.user),
        Some(&ip),
        Some(caller.username.clone()),
    )
    .await;
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, cookie(&s, "", 0))],
    )
        .into_response())
}
pub async fn revoke_token(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(token): Path<String>,
) -> Result<StatusCode> {
    caller.human()?;
    let label: Option<String> =
        sqlx::query_scalar("DELETE FROM tokens WHERE hash=? AND user_id=? RETURNING label")
            .bind(token)
            .bind(&caller.user)
            .fetch_optional(&s.db)
            .await?;
    if let Some(label) = label {
        super::audit::note(
            &s,
            Some(&caller.user),
            "token_revoked",
            Some(&caller.user),
            None,
            Some(label),
        )
        .await;
    }
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
pub struct ResetPassword {
    pub code: String,
    pub password: String,
}
pub async fn reset_password(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    Json(input): Json<ResetPassword>,
) -> Result<StatusCode> {
    guard::code_attempt(&s, &ip, "reset")?;
    let ph = hashed(&s, input.password).await?;
    let mut tx = s.db.begin().await?;
    let user: String = sqlx::query_scalar(
        "DELETE FROM reset_codes WHERE hash=? AND expires_at>? RETURNING user_id",
    )
    .bind(hash(input.code))
    .bind(Utc::now().timestamp())
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| Error::bad("The code is invalid or expired").code("invalid_code"))?;
    sqlx::query("UPDATE users SET password_hash=? WHERE id=?")
        .bind(ph)
        .bind(&user)
        .execute(&mut *tx)
        .await?;
    // Any other code sent earlier stops working too.
    sqlx::query("DELETE FROM reset_codes WHERE user_id=?")
        .bind(&user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM oauth_grants WHERE user_id=?")
        .bind(&user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM tokens WHERE user_id=?")
        .bind(&user)
        .execute(&mut *tx)
        .await?;
    super::audit::record(
        &mut *tx,
        Some(&user),
        "password_reset",
        Some(&user),
        Some(&ip),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Produced by `password_hash` with argon2 0.5 before the upgrade to 0.6: hashes already
    /// stored in the database must keep verifying so existing users can still sign in.
    const ARGON2_0_5_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$arpq4ZivT7WMHI13jx0A8Q$mGG+PXlMcWhtnDduzM/dZwG7Bg9NSxJzRC7b7vaXB4k";

    #[test]
    fn hashes_from_argon2_0_5_still_verify() {
        assert!(verify_hash(ARGON2_0_5_HASH, "correct horse battery staple"));
        assert!(!verify_hash(ARGON2_0_5_HASH, "correct horse battery stapl"));
        assert!(!verify_hash(
            "not a phc string",
            "correct horse battery staple"
        ));
    }

    #[test]
    fn new_hashes_keep_the_same_parameters_and_verify() {
        let h = password_hash("correct horse battery staple").unwrap();
        assert!(h.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{h}");
        assert!(verify_hash(&h, "correct horse battery staple"));
        assert!(!verify_hash(&h, "wrong password here"));
    }
}
