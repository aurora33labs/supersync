use super::auth::Caller;
use super::*;
use axum::extract::{Path, State as ExtractState};
use fs2::FileExt;
use sqlx::Row;

pub async fn create_admin(s: &State, username: &str, password: &str) -> anyhow::Result<()> {
    super::auth::validate_username(username).map_err(|e| anyhow::anyhow!(e.2))?;
    let password = super::auth::password_hash(password)?;
    sqlx::query("INSERT INTO users(id,username,display_name,password_hash,admin,created_at) VALUES (?,?,?,?,1,?)")
        .bind(id())
        .bind(username)
        .bind(username)
        .bind(password)
        .bind(now())
        .execute(&s.db)
        .await?;
    Ok(())
}
pub async fn account_invite(s: &State) -> anyhow::Result<String> {
    let invite = super::auth::new_invite(s, None, "editor")
        .await
        .map_err(|e| anyhow::anyhow!(e.2))?;
    Ok(invite.token)
}
pub async fn reset_code(s: &State, username: &str) -> anyhow::Result<String> {
    let user: String = sqlx::query_scalar("SELECT id FROM users WHERE username=?")
        .bind(username)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no account named {username:?}"))?;
    let code = new_reset(s, &user)
        .await
        .map_err(|e| anyhow::anyhow!(e.2))?;
    Ok(code.token)
}
/// A one-hour reset code for `user`, for the "forgot password" email.
pub(crate) async fn reset_link(s: &State, user: &str) -> Result<String> {
    Ok(new_reset(s, user).await?.token)
}
/// One-hour code that sets a new password through `/auth/reset`.
/// Only the newest code works: asking again cancels the ones sent before.
async fn new_reset(s: &State, user: &str) -> Result<TokenResult> {
    let token = secret();
    let expiry = Utc::now().timestamp() + 3600;
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM reset_codes WHERE user_id=?")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO reset_codes VALUES (?,?,?)")
        .bind(hash(&token))
        .bind(user)
        .bind(expiry)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(TokenResult {
        token,
        expires_at: expiry,
    })
}
fn require_admin(caller: &Caller) -> Result<()> {
    caller.human()?;
    if !caller.admin {
        return Err(Error::forbidden());
    }
    Ok(())
}
pub async fn users(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<Vec<serde_json::Value>>> {
    require_admin(&caller)?;
    let rows = sqlx::query("SELECT u.id,u.username,u.display_name,u.admin,u.disabled,u.created_at,(SELECT count(*) FROM members m WHERE m.user_id=u.id) AS projects,(SELECT max(t.last_used_at) FROM tokens t WHERE t.user_id=u.id) AS last_seen,u.totp_secret IS NOT NULL AS totp,u.email,u.email_verified FROM users u WHERE u.password_hash!='!' ORDER BY u.username")
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.get::<String, _>("id"),
                    "username": r.get::<String, _>("username"),
                    "display_name": r.get::<String, _>("display_name"),
                    "admin": r.get::<i64, _>("admin") != 0,
                    "disabled": r.get::<i64, _>("disabled") != 0,
                    "created_at": r.get::<String, _>("created_at"),
                    "projects": r.get::<i64, _>("projects"),
                    "last_seen": r.get::<Option<i64>, _>("last_seen"),
                    "totp": r.get::<i64, _>("totp") != 0,
                    "email": r.get::<Option<String>, _>("email"),
                    "email_verified": r.get::<i64, _>("email_verified") != 0,
                })
            })
            .collect(),
    ))
}
/// Refuses changes that would leave the server without an active administrator.
async fn keep_an_admin(s: &State, user: &str) -> Result<()> {
    let others: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE admin=1 AND disabled=0 AND id!=?")
            .bind(user)
            .fetch_one(&s.db)
            .await?;
    let is_admin: i64 = sqlx::query_scalar("SELECT admin FROM users WHERE id=?")
        .bind(user)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    if is_admin != 0 && others == 0 {
        return Err(
            Error::bad("The server needs at least one active administrator").code("last_admin"),
        );
    }
    Ok(())
}
/// Closes an account. Its publications and history stay (under "Deleted user"), but the name,
/// password, sessions, tokens and memberships go. People who own projects shared with others must
/// hand them over or delete them first; projects only they belong to are deleted with it.
pub(crate) async fn retire_user(s: &State, user: &str) -> Result<()> {
    keep_an_admin(s, user).await?;
    let shared: Vec<String> = sqlx::query_scalar(
        "SELECT p.name FROM projects p JOIN members m ON m.project_id=p.id AND m.user_id=? AND m.role='owner' \
         WHERE EXISTS (SELECT 1 FROM members o WHERE o.project_id=p.id AND o.user_id!=?) ORDER BY p.name",
    )
    .bind(user)
    .bind(user)
    .fetch_all(&s.db)
    .await?;
    if !shared.is_empty() {
        return Err(Error(
            StatusCode::CONFLICT,
            "owns_projects",
            format!(
                "Transfer or delete these projects first: {}",
                shared.join(", ")
            ),
        ));
    }
    let _guard = s.writes.lock().await;
    let alone: Vec<String> =
        sqlx::query_scalar("SELECT project_id FROM members WHERE user_id=? AND role='owner'")
            .bind(user)
            .fetch_all(&s.db)
            .await?;
    for project in alone {
        super::content::remove_project(s, &project).await?;
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE users SET username='deleted-'||substr(id,1,8),display_name='Deleted user',password_hash='!',admin=0,disabled=1 WHERE id=?")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    for sql in [
        "DELETE FROM oauth_codes WHERE user_id=?",
        "DELETE FROM oauth_grants WHERE user_id=?",
        "DELETE FROM tokens WHERE user_id=?",
        "DELETE FROM members WHERE user_id=?",
        "DELETE FROM reset_codes WHERE user_id=?",
    ] {
        sqlx::query(sql).bind(user).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
#[derive(Deserialize)]
pub struct UserUpdate {
    pub disabled: Option<bool>,
    pub admin: Option<bool>,
    /// `false` turns off two-step sign-in for someone who lost their phone and recovery codes.
    pub two_factor: Option<bool>,
    pub display_name: Option<String>,
    pub username: Option<String>,
    /// Replaces the address (unverified until its owner confirms it); empty removes it.
    pub email: Option<String>,
}
/// Turns an account off or on, or makes it an administrator. Disabling signs it out everywhere.
pub async fn update_user(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(user): Path<String>,
    Json(input): Json<UserUpdate>,
) -> Result<StatusCode> {
    require_admin(&caller)?;
    if user == caller.user {
        return Err(
            Error::bad("Ask another administrator to change your own account").code("own_account"),
        );
    }
    if input.disabled == Some(true) || input.admin == Some(false) {
        keep_an_admin(&s, &user).await?;
    }
    let mut tx = s.db.begin().await?;
    if let Some(disabled) = input.disabled {
        sqlx::query("UPDATE users SET disabled=? WHERE id=? AND password_hash!='!'")
            .bind(disabled)
            .bind(&user)
            .execute(&mut *tx)
            .await?;
        if disabled {
            sqlx::query("DELETE FROM oauth_grants WHERE user_id=?")
                .bind(&user)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM tokens WHERE user_id=?")
                .bind(&user)
                .execute(&mut *tx)
                .await?;
        }
    }
    if let Some(admin) = input.admin {
        sqlx::query("UPDATE users SET admin=? WHERE id=?")
            .bind(admin)
            .bind(&user)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(name) = &input.display_name {
        let name = name.trim();
        text(name, 200, "Name")?;
        sqlx::query("UPDATE users SET display_name=? WHERE id=?")
            .bind(name)
            .bind(&user)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(username) = &input.username {
        super::auth::rename_user(&mut tx, &user, username.trim(), &caller.user).await?;
    }
    if let Some(email) = &input.email {
        let email = email.trim();
        if !email.is_empty() && !super::mail::valid_address(email) {
            return Err(Error::bad("That is not a valid email address").code("invalid_email"));
        }
        sqlx::query(
            "UPDATE users SET email=nullif(?,''),email_verified=0,pending_email=NULL WHERE id=?",
        )
        .bind(email)
        .bind(&user)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM email_codes WHERE user_id=?")
            .bind(&user)
            .execute(&mut *tx)
            .await?;
    }
    if input.two_factor == Some(false) {
        sqlx::query(
            "UPDATE users SET totp_secret=NULL,totp_pending=NULL,totp_last_step=NULL WHERE id=?",
        )
        .bind(&user)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM recovery_codes WHERE user_id=?")
            .bind(&user)
            .execute(&mut *tx)
            .await?;
    }
    let change = [
        input
            .disabled
            .map(|d| if d { "disabled" } else { "enabled" }),
        input.admin.map(|a| if a { "admin" } else { "not admin" }),
        (input.two_factor == Some(false)).then_some("two-step sign-in off"),
        input.display_name.is_some().then_some("name"),
        input.username.is_some().then_some("username"),
        input.email.is_some().then_some("email"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    super::audit::record(
        &mut *tx,
        Some(&caller.user),
        "user_updated",
        Some(&user),
        None,
        Some(change),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn delete_user(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(user): Path<String>,
) -> Result<StatusCode> {
    require_admin(&caller)?;
    if user == caller.user {
        return Err(Error::bad("Close your own account from your settings").code("own_account"));
    }
    let name: String = sqlx::query_scalar("SELECT username FROM users WHERE id=?")
        .bind(&user)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    retire_user(&s, &user).await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "account_closed",
        Some(&user),
        None,
        Some(name),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
/// `GET /api/v1/admin/projects`: every project with its owner, size and limit.
pub async fn projects(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<Vec<serde_json::Value>>> {
    require_admin(&caller)?;
    let rows = sqlx::query("SELECT p.id,p.name,p.created_at,p.quota,(SELECT u.display_name FROM members m JOIN users u ON u.id=m.user_id WHERE m.project_id=p.id AND m.role='owner' LIMIT 1) AS owner,(SELECT count(*) FROM members m WHERE m.project_id=p.id) AS members,(SELECT count(*) FROM items i WHERE i.project_id=p.id AND i.trashed=0) AS items,(SELECT COALESCE(sum(size),0) FROM uploads up WHERE up.project_id=p.id) AS used FROM projects p ORDER BY p.name COLLATE NOCASE")
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.get::<String, _>("id"),
                    "name": r.get::<String, _>("name"),
                    "created_at": r.get::<String, _>("created_at"),
                    "owner": r.get::<Option<String>, _>("owner"),
                    "members": r.get::<i64, _>("members"),
                    "items": r.get::<i64, _>("items"),
                    "used_bytes": r.get::<i64, _>("used"),
                    "quota_bytes": r.get::<Option<i64>, _>("quota"),
                })
            })
            .collect(),
    ))
}
#[derive(Deserialize)]
pub struct ProjectLimits {
    /// Bytes; `null` removes the limit.
    pub quota_bytes: Option<i64>,
}
pub async fn update_project(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<ProjectLimits>,
) -> Result<StatusCode> {
    require_admin(&caller)?;
    if input.quota_bytes.is_some_and(|q| q < 0) {
        return Err(Error::bad("The limit cannot be negative"));
    }
    let updated = sqlx::query("UPDATE projects SET quota=? WHERE id=?")
        .bind(input.quota_bytes)
        .bind(&project)
        .execute(&s.db)
        .await?;
    if updated.rows_affected() == 0 {
        return Err(Error::missing());
    }
    super::audit::note(
        &s,
        Some(&caller.user),
        "project_quota",
        Some(&project),
        None,
        Some(input.quota_bytes.map_or("none".into(), |q| q.to_string())),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn invite(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<TokenResult>> {
    require_admin(&caller)?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "account_invite_created",
        None,
        None,
        None,
    )
    .await;
    Ok(Json(super::auth::new_invite(&s, None, "editor").await?))
}
pub async fn reset(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(user): Path<String>,
) -> Result<Json<TokenResult>> {
    require_admin(&caller)?;
    let exists: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE id=?")
        .bind(&user)
        .fetch_one(&s.db)
        .await?;
    if exists == 0 {
        return Err(Error::missing());
    }
    super::audit::note(
        &s,
        Some(&caller.user),
        "reset_link_created",
        Some(&user),
        None,
        None,
    )
    .await;
    Ok(Json(new_reset(&s, &user).await?))
}
pub async fn status(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<serde_json::Value>> {
    require_admin(&caller)?;
    let reserved: i64 = sqlx::query_scalar("SELECT COALESCE(sum(size),0) FROM uploads")
        .fetch_one(&s.db)
        .await?;
    let transfers: i64 = sqlx::query_scalar("SELECT count(*) FROM uploads WHERE complete=0")
        .fetch_one(&s.db)
        .await?;
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&s.db)
        .await?;
    let backup = tokio::fs::read_to_string(s.config.data_dir.join("last-backup.txt"))
        .await
        .ok();
    Ok(Json(
        serde_json::json!({"reserved_bytes":reserved,"budget_bytes":s.config.storage_budget,"free_bytes":fs2::available_space(&s.config.data_dir)?,"pending_uploads":transfers,"users":users,"last_backup":backup,"version":env!("CARGO_PKG_VERSION")}),
    ))
}
/// The lock that keeps a snapshot, the hourly maintenance and file removals from overlapping.
pub(crate) async fn maintenance_lock(s: &State) -> std::io::Result<std::fs::File> {
    let dir = s.config.data_dir.clone();
    tokio::task::spawn_blocking(move || lock(&dir))
        .await
        .map_err(std::io::Error::other)?
}
fn lock(data: &std::path::Path) -> std::io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(data.join(".maintenance.lock"))?;
    file.lock_exclusive()?;
    Ok(file)
}
/// Writes a consistent copy to `out` (which must be empty): the database via `VACUUM INTO` and
/// the referenced blobs. Blobs never change once stored, so inside the data volume they are hard
/// links that cost neither space nor IO; elsewhere they are copied.
pub async fn snapshot(s: &State, out: &std::path::Path) -> anyhow::Result<()> {
    let _lock = maintenance_lock(s).await?;
    tokio::fs::create_dir_all(out.join("blobs")).await?;
    let db_path = out.join("supersync.sqlite");
    if tokio::fs::try_exists(&db_path).await? {
        anyhow::bail!("The destination must be empty");
    }
    // A corrupt database must not quietly become the backup everyone relies on.
    let check: String = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_one(&s.db)
        .await?;
    if check != "ok" {
        anyhow::bail!("The database failed its integrity check: {check}");
    }
    sqlx::query("VACUUM INTO ?")
        .bind(
            db_path
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("Ruta no UTF-8"))?,
        )
        .execute(&s.db)
        .await?;
    let snapshot = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&db_path)
                .foreign_keys(true),
        )
        .await?;
    // Pending/unreferenced blobs are intentionally absent from a snapshot.
    sqlx::query("DELETE FROM uploads WHERE NOT EXISTS (SELECT 1 FROM attachments a WHERE a.upload_id=uploads.id)")
        .execute(&snapshot).await?;
    let refs=sqlx::query("SELECT DISTINCT up.project_id,up.sha256 FROM attachments a JOIN uploads up ON up.id=a.upload_id").fetch_all(&snapshot).await?;
    let mut missing = 0;
    for r in refs {
        let project: String = r.get("project_id");
        let sha: String = r.get("sha256");
        let target = out.join("blobs").join(&project).join(&sha);
        tokio::fs::create_dir_all(target.parent().unwrap()).await?;
        if !link_or_copy(&super::transfers::blob_path(s, &project, &sha), &target).await? {
            // One file gone (e.g. its project was deleted) must not cost the whole backup.
            tracing::warn!(
                project,
                sha,
                "a referenced file is missing; left out of the snapshot"
            );
            missing += 1;
        }
    }
    snapshot.close().await;
    // Project cover images are small and can be replaced, so they are copied; one deleted
    // meanwhile is simply left out.
    let covers = s.config.data_dir.join("covers");
    if tokio::fs::try_exists(&covers).await? {
        tokio::fs::create_dir_all(out.join("covers")).await?;
        let mut dir = tokio::fs::read_dir(&covers).await?;
        while let Some(entry) = dir.next_entry().await? {
            let name = entry.file_name();
            if name.to_string_lossy().ends_with(".webp") {
                match tokio::fs::copy(entry.path(), out.join("covers").join(name)).await {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
        }
    }
    tokio::fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"format":1,"created_at":now(),"version":env!("CARGO_PKG_VERSION"),"missing_files":missing}),
        )?,
    )
    .await?;
    Ok(())
}
/// Hard link, or copy across file systems; `false` when the source no longer exists.
async fn link_or_copy(source: &std::path::Path, target: &std::path::Path) -> anyhow::Result<bool> {
    match tokio::fs::hard_link(source, target).await {
        Ok(()) => return Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => {}
    }
    match tokio::fs::copy(source, target).await {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
pub async fn cleanup(s: &State) -> anyhow::Result<u64> {
    // Same order as project deletion (writes, then the file lock), so neither waits on the other.
    let _guard = s.writes.lock().await;
    let _lock = maintenance_lock(s).await?;
    let now = Utc::now().timestamp();
    // Expired secrets first, so a problem with one stale upload can't keep them around.
    sqlx::query("DELETE FROM tokens WHERE expires_at<?")
        .bind(now)
        .execute(&s.db)
        .await?;
    sqlx::query("DELETE FROM invites WHERE used=1 OR expires_at<?")
        .bind(now)
        .execute(&s.db)
        .await?;
    sqlx::query("DELETE FROM reset_codes WHERE expires_at<?")
        .bind(now)
        .execute(&s.db)
        .await?;
    sqlx::query("DELETE FROM tickets WHERE expires_at<?")
        .bind(now)
        .execute(&s.db)
        .await?;
    // Unfinished uploads expire after a day without progress; finished ones that nothing uses
    // after a week (a client may upload first and publish later).
    let rows=sqlx::query("SELECT * FROM uploads up WHERE ((complete=0 AND last_active<?) OR last_active<?) AND NOT EXISTS(SELECT 1 FROM attachments a WHERE a.upload_id=up.id)").bind(now-86400).bind(now-7*86400).fetch_all(&s.db).await?;
    let mut removed = 0;
    for r in rows {
        let upload: String = r.get("id");
        match remove_upload(s, &upload, r.get("project_id"), r.get("sha256")).await {
            Ok(()) => removed += 1,
            Err(e) => tracing::warn!(upload, error = %e, "could not remove a stale upload"),
        }
    }
    for (sql, age) in [
        ("DELETE FROM share_access WHERE expires_at<?", now),
        ("DELETE FROM mfa_challenges WHERE expires_at<?", now),
        ("DELETE FROM oidc_states WHERE expires_at<?", now),
        ("DELETE FROM email_codes WHERE expires_at<?", now),
        ("DELETE FROM oauth_codes WHERE expires_at<?", now),
        ("DELETE FROM oauth_refresh WHERE expires_at<?", now),
        // Registered clients that never got access within a day.
        (
            "DELETE FROM oauth_clients WHERE created_at<strftime('%Y-%m-%dT%H:%M:%S',?,'unixepoch') AND NOT EXISTS (SELECT 1 FROM oauth_grants g WHERE g.client_id=oauth_clients.id)",
            now - 86400,
        ),
    ] {
        sqlx::query(sql).bind(age).execute(&s.db).await?;
    }
    // The security log keeps a year; read notifications go after three months.
    let year_ago = (Utc::now() - chrono::Duration::days(365)).to_rfc3339();
    let quarter_ago = (Utc::now() - chrono::Duration::days(90)).to_rfc3339();
    sqlx::query("DELETE FROM audit WHERE created_at<?")
        .bind(&year_ago)
        .execute(&s.db)
        .await?;
    sqlx::query("DELETE FROM notifications WHERE read_at IS NOT NULL AND created_at<?")
        .bind(&quarter_ago)
        .execute(&s.db)
        .await?;
    // Keeps query plans current as tables grow; cheap when nothing changed.
    sqlx::query("PRAGMA optimize").execute(&s.db).await?;
    Ok(removed)
}

/// Drops an unused upload, its partial file and, when nothing else shares it, its blob.
/// Uploads that never finished (such as an interrupted drop) have no valid hash and no blob.
async fn remove_upload(
    s: &State,
    upload: &str,
    project: String,
    sha: String,
) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM uploads WHERE id=?")
        .bind(upload)
        .execute(&s.db)
        .await?;
    let partial = super::transfers::partial_path(s, upload);
    if tokio::fs::try_exists(&partial).await? {
        tokio::fs::remove_file(partial).await?;
    }
    if !super::transfers::valid_hash(&sha) {
        return Ok(());
    }
    if !super::transfers::blob_in_use(s, &project, &sha)
        .await
        .map_err(|e| anyhow::anyhow!(e.2))?
    {
        super::transfers::remove_blob(s, &project, &sha)
            .await
            .map_err(|e| anyhow::anyhow!(e.2))?;
    }
    Ok(())
}
