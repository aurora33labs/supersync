//! Instance identity and first-run setup.
use super::auth::Caller;
use super::guard::{self, ClientIp};
use super::*;
use axum::extract::State as ExtractState;
use axum::http::HeaderMap;
use sqlx::Row;

pub const LANGUAGES: [&str; 2] = ["en", "es"];

pub async fn setting(s: &State, key: &str) -> Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT value FROM settings WHERE key=?")
        .bind(key)
        .fetch_optional(&s.db)
        .await?)
}
async fn set_setting(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    key: &str,
    value: &str,
) -> Result<()> {
    sqlx::query("INSERT INTO settings(key,value) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value")
        .bind(key)
        .bind(value)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Public facts the login screen needs before anyone signs in.
pub async fn instance(ExtractState(s): ExtractState<State>) -> Result<Json<serde_json::Value>> {
    let rows = sqlx::query("SELECT key,value FROM settings")
        .fetch_all(&s.db)
        .await?;
    let get = |key: &str| {
        rows.iter()
            .find(|r| r.get::<String, _>("key") == key)
            .map(|r| r.get::<String, _>("value"))
    };
    Ok(Json(serde_json::json!({
        "name": get("instance_name").unwrap_or_else(|| "SuperSync".into()),
        "language": get("default_language").unwrap_or_else(|| "en".into()),
        "show_support": get("show_support").is_none_or(|v| v != "false"),
        "setup_required": s.setup.lock().await.is_some(),
        "max_file_size": s.config.max_file_size,
        "email": s.config.smtp.is_some(),
        "sso": s.config.oidc.as_ref().map(|o| o.name.clone()),
        "version": env!("CARGO_PKG_VERSION"),
        "cleanup": super::cleanup::thresholds(&s).await?,
    })))
}

/// Human-friendly code for the first-run screen: 12 unambiguous characters in groups of four.
fn setup_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let bytes = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()];
    let chars: Vec<char> = bytes
        .iter()
        .flat_map(|u| u.as_bytes().iter().copied())
        .take(12)
        .map(|b| ALPHABET[(b as usize) % ALPHABET.len()] as char)
        .collect();
    chars
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}
fn canonical_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// With no accounts yet, create the administrator from the environment or print a setup code
/// (returned too, for tests and embedders).
pub async fn bootstrap(
    s: &State,
    username: Option<String>,
    password: Option<String>,
) -> anyhow::Result<Option<String>> {
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&s.db)
        .await?;
    if users > 0 {
        return Ok(None);
    }
    if let (Some(username), Some(password)) = (username, password)
        && !username.is_empty()
    {
        super::admin::create_admin(s, &username, &password).await?;
        tracing::info!(%username, "created the administrator from SUPERSYNC_ADMIN_USERNAME");
        return Ok(None);
    }
    let code = setup_code();
    *s.setup.lock().await = Some(hash(canonical_code(&code)));
    let url = s
        .config
        .public_url
        .clone()
        .unwrap_or_else(|| "this server".into());
    tracing::warn!(
        "No accounts yet. Open {url}/setup and enter the setup code {code} to create the administrator."
    );
    Ok(Some(code))
}

#[derive(Deserialize)]
pub struct Setup {
    pub code: String,
    pub username: String,
    pub password: String,
    pub display_name: Option<String>,
    pub instance_name: Option<String>,
    pub language: Option<String>,
}
/// First-run: trade the setup code from the logs for the administrator account and a session.
pub async fn setup(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(input): Json<Setup>,
) -> Result<Response> {
    guard::code_attempt(&s, &ip, "setup")?;
    let expected = s.setup.lock().await.clone().ok_or_else(|| {
        Error(
            StatusCode::CONFLICT,
            "setup_done",
            "This server is already set up; sign in instead".into(),
        )
    })?;
    if input.code.len() > 64 || hash(canonical_code(&input.code)) != expected {
        return Err(Error::bad("The setup code is not correct").code("setup_code"));
    }
    super::auth::validate_username(&input.username)?;
    let name = input
        .instance_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if let Some(name) = name {
        text(name, 80, "Instance name")?;
    }
    let language = input.language.as_deref().unwrap_or("en");
    if !LANGUAGES.contains(&language) {
        return Err(Error::bad("Unsupported language"));
    }
    let display = input
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(&input.username)
        .to_string();
    text(&display, 200, "Name")?;
    let password = super::auth::hashed(&s, input.password).await?;
    let user = id();
    {
        // Hold the lock so two browsers cannot both finish setup.
        let mut pending = s.setup.lock().await;
        if pending.is_none() {
            return Err(Error(
                StatusCode::CONFLICT,
                "setup_done",
                "This server is already set up; sign in instead".into(),
            ));
        }
        let mut tx = s.db.begin().await?;
        let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&mut *tx)
            .await?;
        if users > 0 {
            return Err(Error(
                StatusCode::CONFLICT,
                "setup_done",
                "This server is already set up; sign in instead".into(),
            ));
        }
        sqlx::query("INSERT INTO users(id,username,display_name,password_hash,admin,created_at) VALUES (?,?,?,?,1,?)")
            .bind(&user)
            .bind(&input.username)
            .bind(&display)
            .bind(password)
            .bind(now())
            .execute(&mut *tx)
            .await?;
        if let Some(name) = name {
            set_setting(&mut tx, "instance_name", name).await?;
        }
        set_setting(&mut tx, "default_language", language).await?;
        tx.commit().await?;
        *pending = None;
    }
    tracing::info!(username = %input.username, "first-run setup completed");
    super::audit::note(
        &s,
        Some(&user),
        "setup_completed",
        Some(&user),
        Some(&ip),
        None,
    )
    .await;
    let session = super::auth::session(&s, &headers, &ip, &user, &input.username).await?;
    Ok(super::auth::session_response(&s, &headers, session))
}

#[derive(Deserialize)]
pub struct InstanceUpdate {
    pub name: Option<String>,
    pub language: Option<String>,
    pub show_support: Option<bool>,
    /// Days behind cleanup suggestions: `stale_days`, `idle_days`, `purge_days` (1–3650).
    pub cleanup: Option<HashMap<String, i64>>,
}
pub async fn update(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Json(input): Json<InstanceUpdate>,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    if !caller.admin {
        return Err(Error::forbidden());
    }
    let mut tx = s.db.begin().await?;
    if let Some(name) = &input.name {
        let name = name.trim();
        text(name, 80, "Instance name")?;
        set_setting(&mut tx, "instance_name", name).await?;
    }
    if let Some(language) = &input.language {
        if !LANGUAGES.contains(&language.as_str()) {
            return Err(Error::bad("Unsupported language"));
        }
        set_setting(&mut tx, "default_language", language).await?;
    }
    if let Some(show) = input.show_support {
        set_setting(&mut tx, "show_support", if show { "true" } else { "false" }).await?;
    }
    for (key, days) in input.cleanup.iter().flatten() {
        if !["stale_days", "idle_days", "purge_days"].contains(&key.as_str())
            || !(1..=3650).contains(days)
        {
            return Err(Error::bad("Cleanup: days between 1 and 3650").code("invalid_cleanup"));
        }
        set_setting(&mut tx, &format!("cleanup_{key}"), &days.to_string()).await?;
    }
    super::audit::record(
        &mut *tx,
        Some(&caller.user),
        "instance_updated",
        None,
        None,
        None,
    )
    .await?;
    tx.commit().await?;
    instance(ExtractState(s)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_codes_are_readable_and_forgiving() {
        let code = setup_code();
        assert_eq!(code.len(), 14);
        assert_eq!(code.matches('-').count(), 2);
        assert_eq!(
            canonical_code(&code.to_lowercase().replace('-', " ")),
            canonical_code(&code)
        );
    }
}
