//! Public read-only links to one publication, for people without an account. A link shows a fixed
//! version or always the latest, can expire and can ask for a password. Revoking it, trashing the
//! item, or its creator losing write access to the item's project (removed, made a reader,
//! deactivated or deleted) ends it.
use super::auth::{Caller, hashed, verify};
use super::content::{item_project, read_revision};
use super::guard::{self, ClientIp};
use super::*;
use axum::extract::{Path, Query, State as ExtractState};
use axum::http::HeaderMap;
use sqlx::Row;

const ACCESS_SECONDS: i64 = 12 * 3600;

#[derive(Deserialize)]
pub struct NewShare {
    /// A fixed version; without it the link always shows the latest one.
    pub version: Option<i64>,
    /// Days until the link stops working; without it, it lasts until revoked.
    pub days: Option<i64>,
    pub password: Option<String>,
}
/// People who can edit a publication can share it. Only people, not agent tokens: putting
/// something on the open web is a human decision.
pub async fn create(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
    Path(item): Path<String>,
    Json(input): Json<NewShare>,
) -> Result<Json<serde_json::Value>> {
    // People, or agents someone explicitly allowed to make public links.
    if caller.scope != "session" && !caller.can_share {
        return Err(Error::forbidden());
    }
    let (project, head, trashed) = item_project(&s, &caller, &item, true).await?;
    if trashed {
        return Err(Error::conflict("Restore the item from the trash first").code("item_trashed"));
    }
    if input.version.is_some_and(|v| v < 1 || v > head) {
        return Err(Error::bad("That version does not exist"));
    }
    if input.days.is_some_and(|d| !(1..=365).contains(&d)) {
        return Err(Error::bad("Links last between 1 and 365 days"));
    }
    let password = match input.password.filter(|p| !p.is_empty()) {
        Some(p) => Some(hashed(&s, p).await?),
        None => None,
    };
    let token = secret();
    let share = id();
    let expires = input.days.map(|d| Utc::now().timestamp() + d * 86400);
    sqlx::query("INSERT INTO shares(id,hash,item_id,version,created_by,created_at,expires_at,password_hash) VALUES (?,?,?,?,?,?,?,?)")
        .bind(&share)
        .bind(hash(&token))
        .bind(&item)
        .bind(input.version)
        .bind(&caller.user)
        .bind(now())
        .bind(expires)
        .bind(password.is_some().then_some(password.clone()).flatten())
        .execute(&s.db)
        .await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "share_created",
        Some(&project),
        Some(&ip),
        Some(item.clone()),
    )
    .await;
    Ok(Json(
        serde_json::json!({"id": share, "token": token, "expires_at": expires}),
    ))
}
pub async fn list(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>> {
    item_project(&s, &caller, &item, true).await?;
    let rows = sqlx::query("SELECT sh.*,u.display_name AS creator FROM shares sh JOIN users u ON u.id=sh.created_by WHERE sh.item_id=? ORDER BY sh.created_at DESC")
        .bind(&item)
        .fetch_all(&s.db)
        .await?;
    let now = Utc::now().timestamp();
    Ok(Json(
        rows.iter()
            .map(|r| {
                let expires = r.get::<Option<i64>, _>("expires_at");
                serde_json::json!({
                    "id": r.get::<String, _>("id"),
                    "version": r.get::<Option<i64>, _>("version"),
                    "created_by": r.get::<String, _>("creator"),
                    "created_at": r.get::<String, _>("created_at"),
                    "expires_at": expires,
                    "expired": expires.is_some_and(|e| e <= now),
                    "has_password": r.get::<Option<String>, _>("password_hash").is_some(),
                    "views": r.get::<i64, _>("views"),
                })
            })
            .collect(),
    ))
}
/// Whoever made the link, or the project's owner, can revoke it.
pub async fn revoke(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(share): Path<String>,
) -> Result<StatusCode> {
    caller.human()?;
    let r = sqlx::query("SELECT sh.created_by,i.project_id FROM shares sh JOIN items i ON i.id=sh.item_id WHERE sh.id=?")
        .bind(&share)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    let project: String = r.get("project_id");
    let role = caller.role(&s, &project, false).await?;
    if r.get::<String, _>("created_by") != caller.user && role != "owner" {
        return Err(Error::forbidden());
    }
    sqlx::query("DELETE FROM shares WHERE id=?")
        .bind(&share)
        .execute(&s.db)
        .await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "share_revoked",
        Some(&project),
        None,
        Some(share),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

fn gone() -> Error {
    Error(
        StatusCode::NOT_FOUND,
        "share_gone",
        "This link does not exist, expired or was revoked".into(),
    )
}
struct Shared {
    id: String,
    item: String,
    version: Option<i64>,
    password: Option<String>,
    expires: Option<i64>,
}
/// Resolves a public token; the publication must still exist outside the trash, and whoever made
/// the link must still be an active account able to edit it (an editor or owner of the item's
/// current project, or an administrator), as when they created it.
async fn resolve(s: &State, token: &str) -> Result<Shared> {
    if token.len() > 128 {
        return Err(gone());
    }
    let r = sqlx::query("SELECT sh.id,sh.item_id,sh.version,sh.password_hash,sh.expires_at FROM shares sh JOIN items i ON i.id=sh.item_id JOIN users u ON u.id=sh.created_by \
         WHERE sh.hash=? AND i.trashed=0 AND (sh.expires_at IS NULL OR sh.expires_at>?) AND u.disabled=0 \
         AND (u.admin=1 OR EXISTS (SELECT 1 FROM members m WHERE m.project_id=i.project_id AND m.user_id=sh.created_by AND m.role!='reader'))")
        .bind(hash(token))
        .bind(Utc::now().timestamp())
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(gone)?;
    Ok(Shared {
        id: r.get("id"),
        item: r.get("item_id"),
        version: r.get("version"),
        password: r.get("password_hash"),
        expires: r.get("expires_at"),
    })
}
#[derive(Deserialize, Default)]
pub struct AccessQuery {
    /// Key from `unlock`, for links with a password (also accepted as `X-Share-Access`).
    pub access: Option<String>,
    pub inline: Option<u8>,
}
/// Password-protected links need a key from `unlock`.
async fn check_access(
    s: &State,
    share: &Shared,
    headers: &HeaderMap,
    query: &AccessQuery,
) -> Result<()> {
    if share.password.is_none() {
        return Ok(());
    }
    let key = headers
        .get("x-share-access")
        .and_then(|h| h.to_str().ok())
        .or(query.access.as_deref())
        .filter(|k| k.len() <= 128)
        .ok_or_else(locked)?;
    let ok: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM share_access WHERE hash=? AND share_id=? AND expires_at>?",
    )
    .bind(hash(key))
    .bind(&share.id)
    .bind(Utc::now().timestamp())
    .fetch_optional(&s.db)
    .await?;
    ok.map(|_| ()).ok_or_else(locked)
}
fn locked() -> Error {
    Error(
        StatusCode::UNAUTHORIZED,
        "share_password",
        "This link needs a password".into(),
    )
}
async fn shown_version(s: &State, share: &Shared) -> Result<i64> {
    match share.version {
        Some(v) => Ok(v),
        None => Ok(sqlx::query_scalar("SELECT head FROM items WHERE id=?")
            .bind(&share.item)
            .fetch_one(&s.db)
            .await?),
    }
}

/// Link-preview tags (Open Graph) for the page of a public link, so chat apps show its title and
/// first image. Links with a password only say that they are shared. Doesn't count as a view.
pub(crate) async fn preview_tags(s: &State, token: &str) -> Option<String> {
    let share = resolve(s, token).await.ok()?;
    let instance = super::instance::setting(s, "instance_name")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "SuperSync".into());
    let esc = |v: &str| {
        v.replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut tags = vec![format!(
        r#"<meta property="og:site_name" content="{}" />"#,
        esc(&instance)
    )];
    if share.password.is_some() {
        tags.push(format!(
            r#"<meta property="og:title" content="{}" />"#,
            esc(&format!("Shared from {instance}"))
        ));
        return Some(tags.join("\n    "));
    }
    let version = shown_version(s, &share).await.ok()?;
    let r = read_revision(s, &share.item, version).await.ok()?;
    let description: String = r.body.split_whitespace().collect::<Vec<_>>().join(" ");
    let description: String = description.chars().take(200).collect();
    tags.push(format!(
        r#"<meta property="og:title" content="{}" />"#,
        esc(&r.title)
    ));
    tags.push(format!(r#"<title>{}</title>"#, esc(&r.title)));
    if !description.is_empty() {
        tags.push(format!(
            r#"<meta property="og:description" content="{}" />"#,
            esc(&description)
        ));
    }
    let image = r.attachments.iter().find(|a| {
        matches!(
            a.media_type.as_str(),
            "image/png" | "image/jpeg" | "image/webp"
        )
    });
    if let (Some(a), Some(base)) = (image, s.config.public_url.as_deref()) {
        tags.push(format!(
            r#"<meta property="og:image" content="{}/api/v1/public/shares/{}/files/{}/thumbnail" />"#,
            base.trim_end_matches('/'),
            esc(token),
            esc(&a.id)
        ));
        tags.push(r#"<meta name="twitter:card" content="summary_large_image" />"#.into());
    }
    Some(tags.join("\n    "))
}
/// `GET /api/v1/public/shares/{token}`: the shared publication, without authentication.
pub async fn view(
    ExtractState(s): ExtractState<State>,
    Path(token): Path<String>,
    Query(query): Query<AccessQuery>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>> {
    let share = resolve(&s, &token).await?;
    check_access(&s, &share, &headers, &query).await?;
    let version = shown_version(&s, &share).await?;
    let r = read_revision(&s, &share.item, version).await?;
    sqlx::query("UPDATE shares SET views=views+1 WHERE id=?")
        .bind(&share.id)
        .execute(&s.db)
        .await?;
    let instance = super::instance::setting(&s, "instance_name")
        .await?
        .unwrap_or_else(|| "SuperSync".into());
    Ok(Json(serde_json::json!({
        "title": r.title,
        "body": r.body,
        "tags": r.tags,
        "kind": r.kind,
        "version": r.version,
        "author": r.author,
        "created_at": r.created_at,
        "attachments": r.attachments.iter().map(|a| serde_json::json!({"id": a.id, "name": a.name, "size": a.size, "media_type": a.media_type, "sha256": a.sha256})).collect::<Vec<_>>(),
        "expires_at": share.expires,
        "fixed_version": share.version.is_some(),
        "instance": instance,
    })))
}
#[derive(Deserialize)]
pub struct Unlock {
    pub password: String,
}
/// `POST /api/v1/public/shares/{token}/unlock`: trades the link's password for a 12-hour key.
pub async fn unlock(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    Path(token): Path<String>,
    Json(input): Json<Unlock>,
) -> Result<Json<serde_json::Value>> {
    guard::code_attempt(&s, &ip, "share")?;
    let share = resolve(&s, &token).await?;
    let Some(encoded) = share.password.clone() else {
        return Ok(Json(serde_json::json!({"access": null})));
    };
    if input.password.len() > 1024 || !verify(&s, Some(encoded), input.password).await? {
        return Err(Error::bad("The password is not correct").code("wrong_password"));
    }
    let key = secret();
    let expires = Utc::now().timestamp() + ACCESS_SECONDS;
    sqlx::query("INSERT INTO share_access(hash,share_id,expires_at) VALUES (?,?,?)")
        .bind(hash(&key))
        .bind(&share.id)
        .bind(expires)
        .execute(&s.db)
        .await?;
    Ok(Json(
        serde_json::json!({"access": key, "expires_at": expires}),
    ))
}
async fn shared_file(
    s: &State,
    token: &str,
    file: &str,
    headers: &HeaderMap,
    query: &AccessQuery,
) -> Result<(PathBuf, String, u64, String, String, bool)> {
    let share = resolve(s, token).await?;
    check_access(s, &share, headers, query).await?;
    let version = shown_version(s, &share).await?;
    let r = sqlx::query("SELECT u.*,i.project_id AS item_project FROM attachments a JOIN uploads u ON u.id=a.upload_id JOIN items i ON i.id=a.item_id WHERE a.id=? AND a.item_id=? AND a.version=?")
        .bind(file)
        .bind(&share.item)
        .bind(version)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    Ok((
        super::transfers::blob_path(
            s,
            &r.get::<String, _>("item_project"),
            &r.get::<String, _>("sha256"),
        ),
        r.get("name"),
        r.get::<i64, _>("size") as u64,
        r.get("sha256"),
        r.get("media_type"),
        share.password.is_none(),
    ))
}
/// `GET /api/v1/public/shares/{token}/files/{file}`
pub async fn file(
    ExtractState(s): ExtractState<State>,
    Path((token, file)): Path<(String, String)>,
    Query(query): Query<AccessQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    let (path, name, size, sha, media_type, open) =
        shared_file(&s, &token, &file, &headers, &query).await?;
    super::transfers::serve(
        path,
        &name,
        size,
        &sha,
        &media_type,
        query.inline == Some(1),
        open,
        &headers,
    )
    .await
}
/// `GET /api/v1/public/shares/{token}/files/{file}/thumbnail`
pub async fn thumbnail(
    ExtractState(s): ExtractState<State>,
    Path((token, file)): Path<(String, String)>,
    Query(query): Query<AccessQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    let (path, _, _, sha, _, _) = shared_file(&s, &token, &file, &headers, &query).await?;
    super::transfers::serve_thumbnail(&s, path, &sha, &headers).await
}
