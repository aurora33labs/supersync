use super::auth::Caller;
use super::*;
use axum::{
    extract::{Path, Query, State as ExtractState},
    http::HeaderMap,
};
use sqlx::{Row, Sqlite, Transaction};
use supersync_core::*;

pub async fn projects(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<Vec<Project>>> {
    // Administrators on the web also get every other project, marked `admin_view`.
    let rows = sqlx::query(
        "SELECT p.*,coalesce(m.role,'owner') AS role,m.role IS NULL AS admin_view FROM projects p
         LEFT JOIN members m ON m.project_id=p.id AND m.user_id=?1
         WHERE (m.user_id IS NOT NULL OR ?2) AND (?3 IS NULL OR p.id=?3) ORDER BY p.created_at",
    )
    .bind(&caller.user)
    .bind(caller.sees_all())
    .bind(&caller.project)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(rows.iter().map(project_row).collect()))
}
/// A project from a row of `projects` joined with the caller's `role`.
pub(crate) fn project_row(r: &sqlx::sqlite::SqliteRow) -> Project {
    Project {
        id: r.get("id"),
        name: r.get("name"),
        role: r.get("role"),
        created_at: r.get("created_at"),
        color: r.get("color"),
        icon: r.get("icon"),
        cover: r.get("cover"),
        admin_view: r.try_get("admin_view").unwrap_or(false),
    }
}
#[derive(Deserialize)]
pub struct NewProject {
    pub name: String,
    /// The workflow: a template (`basic`, `social`) or the statuses; the basic template by default.
    #[serde(default)]
    pub workflow: Option<NewWorkflow>,
}
#[derive(Deserialize, Default)]
pub struct NewWorkflow {
    pub template: Option<String>,
    /// Language of the template's names (`es`, `en`); the instance default otherwise.
    pub locale: Option<String>,
    pub statuses: Option<Vec<super::workflow::StatusInput>>,
}

pub async fn create_project(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Json(input): Json<NewProject>,
) -> Result<Json<Project>> {
    caller.human()?;
    text(&input.name, 200, "Project")?;
    let wf = input.workflow.unwrap_or_default();
    let statuses = match wf.statuses {
        Some(list) => list,
        None => super::workflow::template(
            wf.template
                .as_deref()
                .unwrap_or(super::workflow::TEMPLATES[0].0),
            wf.locale.as_deref().unwrap_or(&s.config.default_locale),
        )?,
    };
    super::workflow::validate(&statuses)?;
    let project = Project {
        id: id(),
        name: input.name,
        role: "owner".into(),
        created_at: now(),
        color: None,
        icon: None,
        cover: 0,
        admin_view: false,
    };
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO projects(id,name,created_at) VALUES (?,?,?)")
        .bind(&project.id)
        .bind(&project.name)
        .bind(&project.created_at)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO members VALUES (?,?,'owner')")
        .bind(&project.id)
        .bind(&caller.user)
        .execute(&mut *tx)
        .await?;
    super::workflow::install(&mut tx, &project.id, &statuses).await?;
    tx.commit().await?;
    Ok(Json(project))
}
#[derive(Deserialize)]
pub struct ProjectChanges {
    pub name: Option<String>,
    /// `#rrggbb`; empty removes it.
    pub color: Option<String>,
    /// One of the built-in icons; empty removes it.
    pub icon: Option<String>,
}
/// `PATCH /api/v1/projects/{project}`: renames it or changes how it looks.
pub async fn update_project(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<ProjectChanges>,
) -> Result<Json<Project>> {
    caller.owner(&s, &project).await?;
    let name = input.name.map(|n| n.trim().to_string());
    if let Some(name) = &name {
        text(name, 200, "Project")?;
    }
    let color = input.color.map(|c| c.trim().to_lowercase());
    let bad_color = |c: &str| {
        c.len() != 7 || !c.starts_with('#') || !c[1..].chars().all(|h| h.is_ascii_hexdigit())
    };
    if color
        .as_deref()
        .is_some_and(|c| !c.is_empty() && bad_color(c))
    {
        return Err(Error::bad("The colour must look like #3366ff").code("invalid_color"));
    }
    let icon = input.icon.map(|i| i.trim().to_string());
    if icon
        .as_deref()
        .is_some_and(|i| !i.is_empty() && !PROJECT_ICONS.contains(&i))
    {
        return Err(Error::bad("Unknown icon").code("invalid_icon"));
    }
    let mut tx = s.db.begin().await?;
    // Absent fields stay as they are; empty ones are cleared.
    sqlx::query(
        "UPDATE projects SET name=coalesce(?1,name),
         color=CASE WHEN ?2 IS NULL THEN color ELSE nullif(?2,'') END,
         icon=CASE WHEN ?3 IS NULL THEN icon ELSE nullif(?3,'') END WHERE id=?4",
    )
    .bind(&name)
    .bind(&color)
    .bind(&icon)
    .bind(&project)
    .execute(&mut *tx)
    .await?;
    if name.is_some() {
        event_tx(&mut tx, &project, None, "project_renamed", &caller).await?;
    }
    let row = project_for(&mut *tx, &project, &caller).await?;
    tx.commit().await?;
    Ok(Json(row))
}
async fn project_for<'e>(
    db: impl sqlx::Executor<'e, Database = Sqlite>,
    project: &str,
    caller: &Caller,
) -> Result<Project> {
    let r = sqlx::query(
        "SELECT p.*,coalesce(m.role,'owner') AS role,m.role IS NULL AS admin_view FROM projects p
         LEFT JOIN members m ON m.project_id=p.id AND m.user_id=?2 WHERE p.id=?1",
    )
    .bind(project)
    .bind(&caller.user)
    .fetch_one(db)
    .await?;
    Ok(project_row(&r))
}
const COVER_SIZE: u32 = 640;
fn cover_path(s: &State, project: &str) -> std::path::PathBuf {
    s.config
        .data_dir
        .join("covers")
        .join(format!("{project}.webp"))
}
/// `PUT /api/v1/projects/{project}/cover`: sets the cover image from a PNG, JPEG or WebP body.
/// It is stored resized, apart from uploads, so it never counts as a file of the project.
pub async fn set_cover(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    body: axum::body::Bytes,
) -> Result<Json<Project>> {
    caller.owner(&s, &project).await?;
    if body.len() > 5 * 1024 * 1024 {
        return Err(Error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            "The image can be at most 5 MiB".into(),
        ));
    }
    let webp = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let mut reader =
            image::ImageReader::new(std::io::Cursor::new(body)).with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let img = reader
            .decode()?
            .thumbnail(COVER_SIZE, COVER_SIZE)
            .to_rgba8();
        let mut out = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut out).encode(
            &img,
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(out)
    })
    .await
    .map_err(|_| Error::bad("The image could not be read"))?
    .map_err(|_| {
        Error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "not_an_image",
            "Use a PNG, JPEG or WebP image".into(),
        )
    })?;
    let target = cover_path(&s, &project);
    tokio::fs::create_dir_all(target.parent().unwrap()).await?;
    let temp = target.with_extension(format!("{}.tmp", id()));
    tokio::fs::write(&temp, &webp).await?;
    tokio::fs::rename(&temp, &target).await?;
    sqlx::query("UPDATE projects SET cover=cover+1 WHERE id=?")
        .bind(&project)
        .execute(&s.db)
        .await?;
    Ok(Json(project_for(&s.db, &project, &caller).await?))
}
/// `DELETE /api/v1/projects/{project}/cover`.
pub async fn remove_cover(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<Json<Project>> {
    caller.owner(&s, &project).await?;
    sqlx::query("UPDATE projects SET cover=0 WHERE id=?")
        .bind(&project)
        .execute(&s.db)
        .await?;
    let _ = tokio::fs::remove_file(cover_path(&s, &project)).await;
    Ok(Json(project_for(&s.db, &project, &caller).await?))
}
/// `GET /api/v1/projects/{project}/cover`: the cover image, for any member.
pub async fn cover(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    headers: HeaderMap,
) -> Result<axum::response::Response> {
    use axum::http::header;
    caller.role(&s, &project, false).await?;
    let version: i64 = sqlx::query_scalar("SELECT cover FROM projects WHERE id=?")
        .bind(&project)
        .fetch_one(&s.db)
        .await?;
    if version == 0 {
        return Err(Error::missing());
    }
    let etag = format!("\"c-{project}-{version}\"");
    let builder = || {
        axum::response::Response::builder()
            .header(header::ETAG, &etag)
            .header(header::CACHE_CONTROL, "private, max-age=86400")
    };
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h.split(',').any(|t| t.trim() == etag))
    {
        return Ok(builder()
            .status(StatusCode::NOT_MODIFIED)
            .body(axum::body::Body::empty())
            .unwrap());
    }
    let bytes = tokio::fs::read(cover_path(&s, &project))
        .await
        .map_err(|_| Error::missing())?;
    Ok(builder()
        .header(header::CONTENT_TYPE, "image/webp")
        .header(header::CONTENT_LENGTH, bytes.len())
        .body(axum::body::Body::from(bytes))
        .unwrap())
}
/// A member who is not the owner leaves a project.
pub async fn leave_project(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<StatusCode> {
    caller.human()?;
    if caller.role(&s, &project, false).await? == "owner" {
        return Err(
            Error::bad("Transfer the project to someone else or delete it first")
                .code("owner_cannot_leave"),
        );
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM members WHERE project_id=? AND user_id=?")
        .bind(&project)
        .bind(&caller.user)
        .execute(&mut *tx)
        .await?;
    // Tokens and connected apps limited to this project have nothing left to do.
    sqlx::query("DELETE FROM oauth_grants WHERE user_id=? AND project_id=?")
        .bind(&caller.user)
        .bind(&project)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM tokens WHERE user_id=? AND project_id=?")
        .bind(&caller.user)
        .bind(&project)
        .execute(&mut *tx)
        .await?;
    event_tx(&mut tx, &project, None, "member_left", &caller).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
pub struct Transfer {
    pub user_id: String,
}
/// Hands the project to another member; the previous owner stays as an editor.
pub async fn transfer_project(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<Transfer>,
) -> Result<StatusCode> {
    caller.owner(&s, &project).await?;
    if input.user_id == caller.user {
        return Err(Error::bad("You already own this project"));
    }
    let mut tx = s.db.begin().await?;
    let updated = sqlx::query("UPDATE members SET role='owner' WHERE project_id=? AND user_id=?")
        .bind(&project)
        .bind(&input.user_id)
        .execute(&mut *tx)
        .await?;
    if updated.rows_affected() != 1 {
        return Err(Error::bad("The new owner must already be a member").code("not_a_member"));
    }
    sqlx::query("UPDATE members SET role='editor' WHERE project_id=? AND user_id=?")
        .bind(&project)
        .bind(&caller.user)
        .execute(&mut *tx)
        .await?;
    event_tx(&mut tx, &project, None, "ownership_transferred", &caller).await?;
    super::comments::notify(
        &mut tx,
        std::slice::from_ref(&input.user_id),
        "ownership",
        &project,
        None,
        Some(&caller.user),
        None,
    )
    .await?;
    super::audit::record(
        &mut *tx,
        Some(&caller.user),
        "project_transferred",
        Some(&project),
        None,
        Some(input.user_id.clone()),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
/// Deletes a project with everything in it: publications, versions, files, activity,
/// invitations and tokens limited to it. It cannot be undone.
pub async fn delete_project(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<StatusCode> {
    caller.owner(&s, &project).await?;
    let name: String = sqlx::query_scalar("SELECT name FROM projects WHERE id=?")
        .bind(&project)
        .fetch_one(&s.db)
        .await?;
    let _guard = s.writes.lock().await;
    remove_project(&s, &project).await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "project_deleted",
        None,
        None,
        Some(name),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
pub(crate) async fn remove_project(s: &State, project: &str) -> Result<()> {
    let uploads: Vec<String> = sqlx::query_scalar("SELECT id FROM uploads WHERE project_id=?")
        .bind(project)
        .fetch_all(&s.db)
        .await?;
    let mut tx = s.db.begin().await?;
    for sql in [
        "DELETE FROM search WHERE rowid IN (SELECT seq FROM items WHERE project_id=?)",
        "DELETE FROM shares WHERE item_id IN (SELECT id FROM items WHERE project_id=?)",
        "DELETE FROM comments WHERE item_id IN (SELECT id FROM items WHERE project_id=?)",
        "DELETE FROM notifications WHERE project_id=?",
        "DELETE FROM webhooks WHERE project_id=?",
        "DELETE FROM oauth_codes WHERE project_id=?",
        "DELETE FROM oauth_grants WHERE project_id=?",
        "DELETE FROM tokens WHERE project_id=?",
        "DELETE FROM invites WHERE project_id=?",
        "DELETE FROM attachments WHERE item_id IN (SELECT id FROM items WHERE project_id=?)",
        "DELETE FROM revisions WHERE item_id IN (SELECT id FROM items WHERE project_id=?)",
        "DELETE FROM items WHERE project_id=?",
        "DELETE FROM statuses WHERE project_id=?",
        "DELETE FROM events WHERE project_id=?",
        "DELETE FROM uploads WHERE project_id=?",
        "DELETE FROM members WHERE project_id=?",
        "DELETE FROM projects WHERE id=?",
    ] {
        sqlx::query(sql).bind(project).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    for upload in uploads {
        let _ = tokio::fs::remove_file(super::transfers::partial_path(s, &upload)).await;
    }
    let _ = tokio::fs::remove_file(cover_path(s, project)).await;
    let blobs = s.config.data_dir.join("blobs").join(project);
    if tokio::fs::try_exists(&blobs).await? {
        // Not while a snapshot is linking these files.
        let _lock = super::admin::maintenance_lock(s).await?;
        tokio::fs::remove_dir_all(blobs).await?;
    }
    Ok(())
}
/// `GET /api/v1/projects/{project}/usage`: storage the project uses and its limit, if any.
pub async fn usage(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<Json<serde_json::Value>> {
    caller.role(&s, &project, false).await?;
    let r = sqlx::query("SELECT quota,(SELECT COALESCE(sum(size),0) FROM uploads WHERE project_id=p.id) AS used,(SELECT count(*) FROM items WHERE project_id=p.id AND trashed=0) AS items FROM projects p WHERE id=?")
        .bind(&project)
        .fetch_one(&s.db)
        .await?;
    Ok(Json(serde_json::json!({
        "used_bytes": r.get::<i64, _>("used"),
        "quota_bytes": r.get::<Option<i64>, _>("quota"),
        "items": r.get::<i64, _>("items"),
    })))
}
pub async fn members(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.role(&s, &project, false).await?;
    let rows=sqlx::query("SELECT u.id,u.username,u.display_name,m.role FROM members m JOIN users u ON u.id=m.user_id WHERE m.project_id=? ORDER BY u.username").bind(project).fetch_all(&s.db).await?;
    Ok(Json(rows.into_iter().map(|r|serde_json::json!({"id":r.get::<String,_>("id"),"username":r.get::<String,_>("username"),"display_name":r.get::<String,_>("display_name"),"role":r.get::<String,_>("role")})).collect()))
}
#[derive(Deserialize)]
pub struct MemberInput {
    pub username: String,
    pub role: String,
}
pub async fn set_member(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<MemberInput>,
) -> Result<StatusCode> {
    caller.owner(&s, &project).await?;
    if !["editor", "reader"].contains(&input.role.as_str()) {
        return Err(Error::bad("Invalid role"));
    }
    // Anyone on the server can be added; `GET /users` helps find them by name.
    let user: String = sqlx::query_scalar(
        "SELECT id FROM users WHERE username=? AND disabled=0 AND password_hash!='!'",
    )
    .bind(input.username)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(Error::missing)?;
    if user == caller.user {
        return Err(Error::bad("You cannot change your own owner role").code("owner_role"));
    }
    let mut tx = s.db.begin().await?;
    let existed: Option<String> =
        sqlx::query_scalar("SELECT role FROM members WHERE project_id=? AND user_id=?")
            .bind(&project)
            .bind(&user)
            .fetch_optional(&mut *tx)
            .await?;
    sqlx::query("INSERT INTO members(project_id,user_id,role) VALUES (?,?,?) ON CONFLICT(project_id,user_id) DO UPDATE SET role=excluded.role WHERE members.role!='owner'").bind(&project).bind(&user).bind(&input.role).execute(&mut *tx).await?;
    event_tx(&mut tx, &project, None, "member_updated", &caller).await?;
    let kind = if existed.is_none() {
        "added"
    } else {
        "role_changed"
    };
    super::comments::notify(
        &mut tx,
        std::slice::from_ref(&user),
        kind,
        &project,
        None,
        Some(&caller.user),
        Some(&input.role),
    )
    .await?;
    super::audit::record(
        &mut *tx,
        Some(&caller.user),
        "member_set",
        Some(&user),
        None,
        Some(format!("{project}:{}", input.role)),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn remove_member(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path((project, user)): Path<(String, String)>,
) -> Result<StatusCode> {
    caller.owner(&s, &project).await?;
    if user == caller.user {
        return Err(Error::bad("You cannot remove the owner").code("owner_role"));
    }
    sqlx::query("DELETE FROM members WHERE project_id=? AND user_id=? AND role!='owner'")
        .bind(&project)
        .bind(&user)
        .execute(&s.db)
        .await?;
    event(&s, &project, None, "member_removed", &caller).await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "member_removed",
        Some(&user),
        None,
        Some(project.clone()),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Default, Deserialize)]
pub struct Filters {
    pub cursor: Option<i64>,
    pub limit: Option<i64>,
    pub q: Option<String>,
    pub kind: Option<String>,
    pub author: Option<String>,
    pub trash: Option<bool>,
    /// `desc` lists newest first.
    pub order: Option<String>,
    /// Only items with this exact tag.
    pub tag: Option<String>,
    /// `title`, `updated` or `size`; the cursor is then a position. Without it, by creation.
    pub sort: Option<String>,
    /// `asc` or `desc` (the default) for `sort`.
    pub dir: Option<String>,
    /// Current version saved on or after this date (`2026-10-01`).
    pub from: Option<String>,
    /// Current version saved before this date.
    pub to: Option<String>,
    /// Workflow status names or ids, comma-separated.
    pub status: Option<String>,
    /// `open` (still to do: todo + active), or categories (`todo`, `active`, `done`, `closed`).
    pub stage: Option<String>,
}
pub async fn items(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Query(f): Query<Filters>,
) -> Result<Json<Page<ItemSummary>>> {
    caller.role(&s, &project, false).await?;
    let statuses = super::workflow::filter(&s, &project, f.status.as_deref(), f.stage.as_deref())
        .await?
        .map(|ids| serde_json::to_string(&ids))
        .transpose()?;
    let limit = f.limit.unwrap_or(50).clamp(1, 100);
    // Text search goes through the full-text index; text with nothing searchable filters nothing.
    let q = f.q.as_deref().and_then(super::search::fts_query);
    let desc = f.order.as_deref() == Some("desc");
    let sorted = match f.sort.as_deref() {
        Some("title") => Some("r.title COLLATE NOCASE"),
        Some("updated") => Some("r.created_at"),
        Some("size") => Some("size"),
        _ => None,
    };
    // Newest-first pages continue below the cursor; oldest-first (the default, used by the CLI)
    // above it. Other orders page by position.
    let (seq_filter, order, cursor, offset) = match sorted {
        Some(expr) => {
            let dir = if f.dir.as_deref() == Some("asc") {
                "ASC"
            } else {
                "DESC"
            };
            let offset = f.cursor.unwrap_or(0).max(0);
            ("i.seq>?", format!("{expr} {dir}, i.seq DESC"), 0, offset)
        }
        None if desc => (
            "i.seq<?",
            "i.seq DESC".into(),
            f.cursor.unwrap_or(i64::MAX),
            0,
        ),
        None => ("i.seq>?", "i.seq ASC".into(), f.cursor.unwrap_or(0), 0),
    };
    // The page is chosen first; sizes, covers and statuses are worked out for its rows only
    // (sorting by size still needs every item's size).
    let size = "COALESCE((SELECT sum(up.size) FROM attachments a JOIN uploads up ON up.id=a.upload_id WHERE a.item_id=i.id AND a.version=i.head),0)";
    let sort_size = if sorted == Some("size") {
        format!(",{size} AS size")
    } else {
        String::new()
    };
    let sql = format!(
        "WITH page AS (SELECT i.seq{sort_size} \
         FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head JOIN users u ON u.id=r.author_id \
         WHERE i.project_id=? AND {seq_filter} AND i.trashed=? AND (? IS NULL OR i.seq IN (SELECT rowid FROM search WHERE search MATCH ?)) AND (? IS NULL OR i.kind=?) AND (? IS NULL OR u.username=?) \
         AND (? IS NULL OR EXISTS (SELECT 1 FROM json_each(r.tags) WHERE value=?)) \
         AND (? IS NULL OR r.created_at>=?) AND (? IS NULL OR r.created_at<?) \
         AND (? IS NULL OR i.status_id IN (SELECT value FROM json_each(?))) \
         ORDER BY {order} LIMIT ? OFFSET {offset}) \
         SELECT i.seq,i.id,i.project_id,i.kind,i.head,i.trashed,r.title,r.tags,r.created_at,substr(r.body,1,280) AS excerpt,u.display_name AS author,\
         {size} AS size,\
         (SELECT count(*) FROM attachments a WHERE a.item_id=i.id AND a.version=i.head) AS files,\
         (SELECT a.id FROM attachments a WHERE a.item_id=i.id AND a.version=i.head ORDER BY a.rowid LIMIT 1) AS cover_id,\
         (SELECT up.name FROM attachments a JOIN uploads up ON up.id=a.upload_id WHERE a.item_id=i.id AND a.version=i.head ORDER BY a.rowid LIMIT 1) AS cover_name,\
         (SELECT up.media_type FROM attachments a JOIN uploads up ON up.id=a.upload_id WHERE a.item_id=i.id AND a.version=i.head ORDER BY a.rowid LIMIT 1) AS cover_type,{status_columns} \
         FROM page JOIN items i ON i.seq=page.seq JOIN revisions r ON r.item_id=i.id AND r.version=i.head JOIN users u ON u.id=r.author_id \
         ORDER BY {order}",
        status_columns = super::workflow::COLUMNS
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(project)
        .bind(cursor)
        .bind(f.trash.unwrap_or(false))
        .bind(&q)
        .bind(&q)
        .bind(&f.kind)
        .bind(&f.kind)
        .bind(&f.author)
        .bind(&f.author)
        .bind(&f.tag)
        .bind(&f.tag)
        .bind(&f.from)
        .bind(&f.from)
        .bind(&f.to)
        .bind(&f.to)
        .bind(&statuses)
        .bind(&statuses)
        .bind(limit + 1)
        .fetch_all(&s.db)
        .await?;
    let next = if rows.len() <= limit as usize {
        None
    } else if sorted.is_some() {
        Some(offset + limit)
    } else {
        Some(rows[limit as usize - 1].get::<i64, _>("seq"))
    };
    Ok(Json(Page {
        items: rows
            .iter()
            .take(limit as usize)
            .map(summary)
            .collect::<Result<_>>()?,
        next_cursor: next,
    }))
}
fn summary(r: &sqlx::sqlite::SqliteRow) -> Result<ItemSummary> {
    Ok(ItemSummary {
        id: r.get("id"),
        project_id: r.get("project_id"),
        kind: r.get("kind"),
        title: r.get("title"),
        tags: serde_json::from_str(&r.get::<String, _>("tags"))?,
        version: r.get("head"),
        author: r.get("author"),
        updated_at: r.get("created_at"),
        size: r.get("size"),
        trashed: r.get::<i64, _>("trashed") != 0,
        cover: r
            .try_get::<Option<String>, _>("cover_id")
            .ok()
            .flatten()
            .map(|file_id| supersync_core::Cover {
                file_id,
                name: r.get("cover_name"),
                media_type: r.get("cover_type"),
            }),
        files: r.try_get("files").unwrap_or(0),
        excerpt: r.try_get("excerpt").unwrap_or_default(),
        status: super::workflow::from_row(r),
    })
}
pub async fn item_project(
    s: &State,
    caller: &Caller,
    item: &str,
    write: bool,
) -> Result<(String, i64, bool)> {
    let r = sqlx::query("SELECT project_id,head,trashed FROM items WHERE id=?")
        .bind(item)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    let project: String = r.get("project_id");
    caller.role(s, &project, write).await?;
    Ok((project, r.get("head"), r.get::<i64, _>("trashed") != 0))
}
pub async fn item(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
) -> Result<Json<Revision>> {
    let (_, head, _) = item_project(&s, &caller, &item, false).await?;
    Ok(Json(read_revision(&s, &item, head).await?))
}
pub async fn revision(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path((item, version)): Path<(String, i64)>,
) -> Result<Json<Revision>> {
    item_project(&s, &caller, &item, false).await?;
    Ok(Json(read_revision(&s, &item, version).await?))
}
pub async fn read_revision(s: &State, item: &str, version: i64) -> Result<Revision> {
    let sql = format!(
        "SELECT r.*,i.kind,i.project_id,i.trashed,u.display_name AS author,{} FROM revisions r JOIN items i ON i.id=r.item_id JOIN users u ON u.id=r.author_id WHERE r.item_id=? AND r.version=?",
        super::workflow::COLUMNS
    );
    let r = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(item)
        .bind(version)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    let files=sqlx::query("SELECT a.id,a.upload_id,u.name,u.size,u.sha256,u.media_type FROM attachments a JOIN uploads u ON u.id=a.upload_id WHERE a.item_id=? AND a.version=? ORDER BY a.rowid").bind(item).bind(version).fetch_all(&s.db).await?;
    Ok(Revision {
        item_id: item.into(),
        project_id: r.get("project_id"),
        kind: r.get("kind"),
        version,
        title: r.get("title"),
        body: r.get("body"),
        tags: serde_json::from_str(&r.get::<String, _>("tags"))?,
        author: r.get("author"),
        created_at: r.get("created_at"),
        origin: r.get("origin"),
        trashed: r.get::<i64, _>("trashed") != 0,
        status: super::workflow::from_row(&r),
        attachments: files
            .into_iter()
            .map(|r| Attachment {
                id: r.get("id"),
                upload_id: r.get("upload_id"),
                name: r.get("name"),
                size: r.get("size"),
                sha256: r.get("sha256"),
                media_type: r.get("media_type"),
            })
            .collect(),
    })
}
pub async fn history(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
    Query(f): Query<Filters>,
) -> Result<Json<Page<serde_json::Value>>> {
    item_project(&s, &caller, &item, false).await?;
    let limit = f.limit.unwrap_or(50).clamp(1, 100);
    let rows=sqlx::query("SELECT r.version,r.title,r.created_at,u.display_name AS author FROM revisions r JOIN users u ON u.id=r.author_id WHERE item_id=? AND version>? ORDER BY version LIMIT ?").bind(item).bind(f.cursor.unwrap_or(0)).bind(limit+1).fetch_all(&s.db).await?;
    let next = if rows.len() > limit as usize {
        Some(rows[limit as usize - 1].get("version"))
    } else {
        None
    };
    Ok(Json(Page{items:rows.iter().take(limit as usize).map(|r|serde_json::json!({"version":r.get::<i64,_>("version"),"title":r.get::<String,_>("title"),"created_at":r.get::<String,_>("created_at"),"author":r.get::<String,_>("author")})).collect(),next_cursor:next}))
}
pub(crate) fn validate(input: &Publication) -> Result<()> {
    text(&input.title, 200, "Title")?;
    if !["file", "note", "paste", "artifact"].contains(&input.kind.as_str())
        || input.body.len() > 2 * 1024 * 1024
        || input.tags.len() > 20
        || input.upload_ids.len() > 100
        || input.origin.as_ref().is_some_and(|o| o.len() > 200)
    {
        return Err(Error::bad("Invalid or too large publication"));
    }
    for tag in &input.tags {
        text(tag, 64, "Tag")?;
    }
    if input.body.trim().is_empty() && input.upload_ids.is_empty() {
        return Err(Error::bad("Add text or files").code("empty_publication"));
    }
    Ok(())
}
async fn write_revision(
    tx: &mut Transaction<'_, Sqlite>,
    item: &str,
    project: &str,
    version: i64,
    user: &str,
    input: &Publication,
) -> Result<()> {
    sqlx::query("INSERT INTO revisions VALUES (?,?,?,?,?,?,?,?)")
        .bind(item)
        .bind(version)
        .bind(&input.title)
        .bind(&input.body)
        .bind(serde_json::to_string(&input.tags)?)
        .bind(user)
        .bind(now())
        .bind(&input.origin)
        .execute(&mut **tx)
        .await?;
    for upload in &input.upload_ids {
        let valid:i64=sqlx::query_scalar("SELECT count(*) FROM uploads up WHERE up.id=? AND up.project_id=? AND up.complete=1 AND (up.user_id=? OR EXISTS (SELECT 1 FROM attachments a WHERE a.upload_id=up.id AND a.item_id=?))").bind(upload).bind(project).bind(user).bind(item).fetch_one(&mut **tx).await?;
        if valid == 0 {
            return Err(Error::bad("Invalid, incomplete or foreign attachment"));
        }
        sqlx::query("INSERT INTO attachments VALUES (?,?,?,?)")
            .bind(id())
            .bind(item)
            .bind(version)
            .bind(upload)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}
/// Who did something: a person, and the agent token when one acted for them.
#[derive(Clone, Copy)]
pub(crate) struct Actor<'a> {
    pub user: &'a str,
    pub via: Option<&'a str>,
    pub token: Option<&'a str>,
}
impl<'a> From<&'a str> for Actor<'a> {
    fn from(user: &'a str) -> Self {
        Self {
            user,
            via: None,
            token: None,
        }
    }
}
impl<'a> From<&'a Caller> for Actor<'a> {
    fn from(c: &'a Caller) -> Self {
        let agent = c.scope != "session";
        Self {
            user: &c.user,
            via: agent.then_some(c.label.as_str()),
            token: agent.then_some(c.token_hash.as_str()),
        }
    }
}
pub(crate) async fn event_tx<'a>(
    tx: &mut Transaction<'_, Sqlite>,
    project: &str,
    item: Option<&str>,
    action: &str,
    actor: impl Into<Actor<'a>>,
) -> Result<()> {
    event_detail_tx(tx, project, item, action, actor, None).await
}
/// An activity event with a JSON `detail` (e.g. the old and new status).
pub(crate) async fn event_detail_tx<'a>(
    tx: &mut Transaction<'_, Sqlite>,
    project: &str,
    item: Option<&str>,
    action: &str,
    actor: impl Into<Actor<'a>>,
    detail: Option<&serde_json::Value>,
) -> Result<()> {
    let actor = actor.into();
    sqlx::query(
        "INSERT INTO events(project_id,item_id,action,author_id,created_at,via,token_hash,detail) VALUES (?,?,?,?,?,?,?,?)",
    )
    .bind(project)
    .bind(item)
    .bind(action)
    .bind(actor.user)
    .bind(now())
    .bind(actor.via)
    .bind(actor.token)
    .bind(detail.map(|d| d.to_string()))
    .execute(&mut **tx)
    .await?;
    Ok(())
}
async fn event(
    s: &State,
    project: &str,
    item: Option<&str>,
    action: &str,
    caller: &Caller,
) -> Result<()> {
    let mut tx = s.db.begin().await?;
    event_tx(&mut tx, project, item, action, caller).await?;
    tx.commit().await?;
    Ok(())
}
pub async fn publish(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Publication>,
) -> Result<Json<Published>> {
    caller.role(&s, &project, true).await?;
    validate(&input)?;
    let key = headers
        .get("idempotency-key")
        .and_then(|h| h.to_str().ok())
        .ok_or_else(|| Error::bad("Missing Idempotency-Key"))?;
    text(key, 128, "Idempotency-Key")?;
    let fingerprint = hash(format!("{project}:{}", serde_json::to_string(&input)?));
    let _guard = s.writes.lock().await;
    let mut tx = s.db.begin().await?;
    if let Some(r) =
        sqlx::query("SELECT fingerprint,result FROM idempotency WHERE user_id=? AND key=?")
            .bind(&caller.user)
            .bind(key)
            .fetch_optional(&mut *tx)
            .await?
    {
        if r.get::<String, _>("fingerprint") != fingerprint {
            return Err(Error::conflict(
                "This key was already used for another publication",
            ));
        }
        return Ok(Json(serde_json::from_str(&r.get::<String, _>("result"))?));
    }
    let item = id();
    // New publications start in the workflow's first status.
    let status = super::workflow::first(&mut tx, &project, None).await?;
    sqlx::query("INSERT INTO items(id,project_id,kind,head,status_id,status_at,status_by) VALUES (?,?,?,1,?,?,?)")
        .bind(&item)
        .bind(&project)
        .bind(&input.kind)
        .bind(&status)
        .bind(now())
        .bind(&caller.user)
        .execute(&mut *tx)
        .await?;
    write_revision(&mut tx, &item, &project, 1, &caller.user, &input).await?;
    super::search::index(&mut tx, &item).await?;
    event_tx(&mut tx, &project, Some(&item), "published", &caller).await?;
    let result = Published {
        id: item.clone(),
        version: 1,
        uri: format!("supersync://items/{item}"),
    };
    sqlx::query("INSERT INTO idempotency VALUES (?,?,?,?)")
        .bind(caller.user)
        .bind(key)
        .bind(fingerprint)
        .bind(serde_json::to_string(&result)?)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(result))
}
pub async fn revise(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Publication>,
) -> Result<Json<Published>> {
    validate(&input)?;
    let _guard = s.writes.lock().await;
    let (project, head, trashed) = item_project(&s, &caller, &item, true).await?;
    let key = headers
        .get("idempotency-key")
        .and_then(|h| h.to_str().ok())
        .ok_or_else(|| Error::bad("Missing Idempotency-Key"))?;
    text(key, 128, "Idempotency-Key")?;
    let fingerprint = hash(format!("revise:{item}:{}", serde_json::to_string(&input)?));
    if let Some(r) =
        sqlx::query("SELECT fingerprint,result FROM idempotency WHERE user_id=? AND key=?")
            .bind(&caller.user)
            .bind(key)
            .fetch_optional(&s.db)
            .await?
    {
        if r.get::<String, _>("fingerprint") != fingerprint {
            return Err(Error::conflict(
                "This key was already used for another revision",
            ));
        }
        return Ok(Json(serde_json::from_str(&r.get::<String, _>("result"))?));
    }
    if trashed {
        return Err(
            Error::conflict("Restore the item from the trash before editing").code("item_trashed"),
        );
    }
    if input.base_version != Some(head) {
        return Err(Error::conflict(format!(
            "The current version is {head}; keep your draft and compare"
        ))
        .code("version_conflict"));
    }
    let mut tx = s.db.begin().await?;
    let updated = sqlx::query("UPDATE items SET head=head+1 WHERE id=? AND head=?")
        .bind(&item)
        .bind(head)
        .execute(&mut *tx)
        .await?;
    if updated.rows_affected() != 1 {
        return Err(Error::conflict("The item changed"));
    }
    write_revision(&mut tx, &item, &project, head + 1, &caller.user, &input).await?;
    super::search::index(&mut tx, &item).await?;
    event_tx(&mut tx, &project, Some(&item), "revised", &caller).await?;
    // Whoever first published it hears about new versions by others.
    if let Some(creator) = super::comments::creator(&mut tx, &item).await? {
        let version = (head + 1).to_string();
        super::comments::notify(
            &mut tx,
            &[creator],
            "revised",
            &project,
            Some(&item),
            Some(&caller.user),
            Some(&version),
        )
        .await?;
    }
    let result = Published {
        id: item.clone(),
        version: head + 1,
        uri: format!("supersync://items/{item}"),
    };
    sqlx::query("INSERT INTO idempotency VALUES (?,?,?,?)")
        .bind(caller.user)
        .bind(key)
        .bind(fingerprint)
        .bind(serde_json::to_string(&result)?)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(result))
}
pub async fn restore(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
    Json(input): Json<Restore>,
) -> Result<Json<Published>> {
    let _guard = s.writes.lock().await;
    let (project, head, trashed) = item_project(&s, &caller, &item, true).await?;
    if trashed || head != input.base_version {
        return Err(Error::conflict("The item changed or is in the trash"));
    }
    let mut tx = s.db.begin().await?;
    let r = sqlx::query("SELECT * FROM revisions WHERE item_id=? AND version=?")
        .bind(&item)
        .bind(input.version)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(Error::missing)?;
    sqlx::query("INSERT INTO revisions VALUES (?,?,?,?,?,?,?,?)")
        .bind(&item)
        .bind(head + 1)
        .bind(r.get::<String, _>("title"))
        .bind(r.get::<String, _>("body"))
        .bind(r.get::<String, _>("tags"))
        .bind(&caller.user)
        .bind(now())
        .bind(format!("Restaurado de v{}", input.version))
        .execute(&mut *tx)
        .await?;
    let attachments: Vec<String> =
        sqlx::query_scalar("SELECT upload_id FROM attachments WHERE item_id=? AND version=?")
            .bind(&item)
            .bind(input.version)
            .fetch_all(&mut *tx)
            .await?;
    for up in attachments {
        sqlx::query("INSERT INTO attachments VALUES (?,?,?,?)")
            .bind(id())
            .bind(&item)
            .bind(head + 1)
            .bind(up)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE items SET head=? WHERE id=?")
        .bind(head + 1)
        .bind(&item)
        .execute(&mut *tx)
        .await?;
    super::search::index(&mut tx, &item).await?;
    event_tx(&mut tx, &project, Some(&item), "restored", &caller).await?;
    tx.commit().await?;
    Ok(Json(Published {
        id: item.clone(),
        version: head + 1,
        uri: format!("supersync://items/{item}"),
    }))
}
async fn set_trash(s: &State, caller: &Caller, item: &str, value: bool) -> Result<StatusCode> {
    let (project, _, _) = item_project(s, caller, item, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE items SET trashed=?,trashed_at=? WHERE id=?")
        .bind(value)
        .bind(value.then(|| Utc::now().timestamp()))
        .bind(item)
        .execute(&mut *tx)
        .await?;
    event_tx(
        &mut tx,
        &project,
        Some(item),
        if value { "trashed" } else { "untrashed" },
        caller,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn trash(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
) -> Result<StatusCode> {
    let _guard = s.writes.lock().await;
    set_trash(&s, &caller, &item, true).await
}
pub async fn untrash(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
) -> Result<StatusCode> {
    let _guard = s.writes.lock().await;
    set_trash(&s, &caller, &item, false).await
}
pub async fn purge(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
) -> Result<StatusCode> {
    let _guard = s.writes.lock().await;
    let (project, _, trashed) = item_project(&s, &caller, &item, true).await?;
    caller.owner(&s, &project).await?;
    if !trashed {
        return Err(Error::bad("Move the item to the trash first").code("not_trashed"));
    }
    let mut tx = s.db.begin().await?;
    for sql in [
        "DELETE FROM search WHERE rowid=(SELECT seq FROM items WHERE id=?)",
        "DELETE FROM shares WHERE item_id=?",
        "DELETE FROM comments WHERE item_id=?",
        "DELETE FROM notifications WHERE item_id=?",
    ] {
        sqlx::query(sql).bind(&item).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM attachments WHERE item_id=?")
        .bind(&item)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM revisions WHERE item_id=?")
        .bind(&item)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM items WHERE id=?")
        .bind(&item)
        .execute(&mut *tx)
        .await?;
    event_tx(&mut tx, &project, Some(&item), "purged", &caller).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn events(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Query(f): Query<Filters>,
) -> Result<Json<Page<Activity>>> {
    caller.role(&s, &project, false).await?;
    let limit = f.limit.unwrap_or(50).clamp(1, 100);
    // Same paging as `items`: oldest-first by default (the MCP tool tails it), `order=desc` for the web.
    let desc = f.order.as_deref() == Some("desc");
    let sql = if desc {
        "SELECT e.*,u.display_name AS author FROM events e JOIN users u ON u.id=e.author_id WHERE project_id=? AND seq<? ORDER BY seq DESC LIMIT ?"
    } else {
        "SELECT e.*,u.display_name AS author FROM events e JOIN users u ON u.id=e.author_id WHERE project_id=? AND seq>? ORDER BY seq LIMIT ?"
    };
    let cursor = f.cursor.unwrap_or(if desc { i64::MAX } else { 0 });
    let rows = sqlx::query(sql)
        .bind(project)
        .bind(cursor)
        .bind(limit + 1)
        .fetch_all(&s.db)
        .await?;
    let next = if rows.len() > limit as usize {
        Some(rows[limit as usize - 1].get("seq"))
    } else {
        None
    };
    Ok(Json(Page {
        items: rows
            .iter()
            .take(limit as usize)
            .map(|r| Activity {
                seq: r.get("seq"),
                project_id: r.get("project_id"),
                item_id: r.get("item_id"),
                action: r.get("action"),
                author: r.get("author"),
                created_at: r.get("created_at"),
                via: r.get("via"),
                detail: r
                    .get::<Option<String>, _>("detail")
                    .and_then(|d| serde_json::from_str(&d).ok()),
            })
            .collect(),
        next_cursor: next,
    }))
}
