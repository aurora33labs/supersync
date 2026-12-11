//! Work on several files or publications at once: ZIP downloads, moving a publication to another
//! project, and adding or removing tags across a selection.
use super::auth::Caller;
use super::content::{Actor, event_tx, item_project, read_revision};
use super::zipstream::{self, Entry, Source};
use super::*;
use axum::extract::{Path, Query, State as ExtractState};
use axum::http::header;
use sqlx::Row;
use std::collections::HashSet;
use supersync_core::Revision;

const MAX_ITEMS: usize = 200;

fn zip_response(entries: Vec<Entry>, name: &str) -> Response {
    let (body, length) = zipstream::stream(entries);
    let filename: String = zipstream::clean_name(name)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " ._-()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    Response::builder()
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_LENGTH, length)
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{filename}.zip\""),
        )
        .body(body)
        .unwrap()
}
/// The files of one version (and its text as README.md) under `folder`.
fn entries_for(s: &State, rev: &Revision, folder: &str, entries: &mut Vec<Entry>) {
    let mut taken = HashSet::new();
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    if !rev.body.trim().is_empty() {
        taken.insert("readme.md".to_string());
        entries.push(Entry {
            name: format!("{prefix}README.md"),
            size: rev.body.len() as u64,
            source: Source::Text(rev.body.clone()),
        });
    }
    for a in &rev.attachments {
        let name = zipstream::unique(zipstream::clean_name(&a.name), &mut taken);
        entries.push(Entry {
            name: format!("{prefix}{name}"),
            size: a.size as u64,
            source: Source::File(super::transfers::blob_path(s, &rev.project_id, &a.sha256)),
        });
    }
}

/// `GET /api/v1/items/{item}/revisions/{version}/zip`
pub async fn item_zip(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path((item, version)): Path<(String, i64)>,
) -> Result<Response> {
    item_project(&s, &caller, &item, false).await?;
    let rev = read_revision(&s, &item, version).await?;
    let mut entries = vec![];
    entries_for(&s, &rev, "", &mut entries);
    if entries.is_empty() {
        return Err(Error::bad("This version has no text or files"));
    }
    Ok(zip_response(
        entries,
        &format!("{} v{}", rev.title, rev.version),
    ))
}

#[derive(Deserialize)]
pub struct Selection {
    /// Comma-separated publication ids.
    pub items: String,
}
/// `GET /api/v1/projects/{project}/zip?items=a,b`: the current version of each, one folder each.
pub async fn project_zip(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Query(q): Query<Selection>,
) -> Result<Response> {
    caller.role(&s, &project, false).await?;
    let ids: Vec<&str> = q
        .items
        .split(',')
        .map(str::trim)
        .filter(|i| !i.is_empty())
        .collect();
    if ids.is_empty() || ids.len() > MAX_ITEMS {
        return Err(Error::bad("Choose between 1 and 200 publications"));
    }
    let name: String = sqlx::query_scalar("SELECT name FROM projects WHERE id=?")
        .bind(&project)
        .fetch_one(&s.db)
        .await?;
    let mut folders = HashSet::new();
    let mut entries = vec![];
    for item in ids {
        let Some(head) = sqlx::query_scalar::<_, i64>(
            "SELECT head FROM items WHERE id=? AND project_id=? AND trashed=0",
        )
        .bind(item)
        .bind(&project)
        .fetch_optional(&s.db)
        .await?
        else {
            continue;
        };
        let rev = read_revision(&s, item, head).await?;
        let folder = zipstream::unique(zipstream::clean_name(&rev.title), &mut folders);
        entries_for(&s, &rev, &folder, &mut entries);
    }
    if entries.is_empty() {
        return Err(Error::missing());
    }
    Ok(zip_response(entries, &name))
}

#[derive(Deserialize)]
pub struct Move {
    pub project: String,
}
/// `POST /api/v1/items/{item}/move`: moves a publication, its versions, files, comments and links
/// to another project where the caller can also write. Files are copied into the new project's
/// storage; the old copies go as soon as nothing in the old project uses them.
pub async fn move_item(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
    Json(input): Json<Move>,
) -> Result<Json<serde_json::Value>> {
    let (from, _, trashed) = item_project(&s, &caller, &item, true).await?;
    caller.role(&s, &input.project, true).await?;
    if from == input.project {
        return Err(Error::bad("The publication is already in that project"));
    }
    if trashed {
        return Err(Error::conflict("Restore the item from the trash first").code("item_trashed"));
    }
    let _guard = s.writes.lock().await;
    let uploads = sqlx::query("SELECT DISTINCT up.id,up.user_id,up.name,up.size,up.sha256,up.media_type FROM attachments a JOIN uploads up ON up.id=a.upload_id WHERE a.item_id=?")
        .bind(&item)
        .fetch_all(&s.db)
        .await?;
    let total: u64 = uploads.iter().map(|u| u.get::<i64, _>("size") as u64).sum();
    super::transfers::check_quota(&s, &input.project, total).await?;
    let mut copies = vec![];
    for u in &uploads {
        let sha: String = u.get("sha256");
        let source = super::transfers::blob_path(&s, &from, &sha);
        let target = super::transfers::blob_path(&s, &input.project, &sha);
        if !tokio::fs::try_exists(&target).await? {
            tokio::fs::create_dir_all(target.parent().unwrap()).await?;
            // A hard link costs no space; across file systems, copy.
            if tokio::fs::hard_link(&source, &target).await.is_err() {
                tokio::fs::copy(&source, &target).await?;
            }
        }
        copies.push((u.get::<String, _>("id"), id(), u));
    }
    let mut tx = s.db.begin().await?;
    for (old, new, u) in &copies {
        sqlx::query("INSERT INTO uploads(id,project_id,user_id,name,size,sha256,media_type,offset,complete,last_active) VALUES (?,?,?,?,?,?,?,?,1,?)")
            .bind(new)
            .bind(&input.project)
            .bind(u.get::<String, _>("user_id"))
            .bind(u.get::<String, _>("name"))
            .bind(u.get::<i64, _>("size"))
            .bind(u.get::<String, _>("sha256"))
            .bind(u.get::<String, _>("media_type"))
            .bind(u.get::<i64, _>("size"))
            .bind(Utc::now().timestamp())
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE attachments SET upload_id=? WHERE item_id=? AND upload_id=?")
            .bind(new)
            .bind(&item)
            .bind(old)
            .execute(&mut *tx)
            .await?;
        // Left unattached, the old upload would count against the old project's storage for a
        // week; other publications may still use it.
        sqlx::query("DELETE FROM uploads WHERE id=? AND NOT EXISTS(SELECT 1 FROM attachments a WHERE a.upload_id=uploads.id)")
            .bind(old)
            .execute(&mut *tx)
            .await?;
    }
    // Statuses belong to each project: keep one with the same name, else start over.
    let current: Option<String> = sqlx::query_scalar(
        "SELECT s.name FROM items i JOIN statuses s ON s.id=i.status_id WHERE i.id=?",
    )
    .bind(&item)
    .fetch_optional(&mut *tx)
    .await?;
    let status = super::workflow::first(&mut tx, &input.project, current.as_deref()).await?;
    sqlx::query("UPDATE items SET project_id=?,status_id=?,status_at=?,status_by=? WHERE id=?")
        .bind(&input.project)
        .bind(&status)
        .bind(now())
        .bind(&caller.user)
        .bind(&item)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE notifications SET project_id=? WHERE item_id=?")
        .bind(&input.project)
        .bind(&item)
        .execute(&mut *tx)
        .await?;
    super::search::index(&mut tx, &item).await?;
    event_tx(&mut tx, &from, Some(&item), "moved_out", &caller).await?;
    event_tx(&mut tx, &input.project, Some(&item), "moved_in", &caller).await?;
    tx.commit().await?;
    // The new project has its own link or copy; the old file goes once no upload there uses it.
    for (_, _, u) in &copies {
        let sha: String = u.get("sha256");
        if !super::transfers::blob_in_use(&s, &from, &sha).await? {
            let stale = super::transfers::blob_path(&s, &from, &sha);
            if let Err(error) = tokio::fs::remove_file(&stale).await
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(%error, "could not remove a moved file");
            }
        }
    }
    Ok(Json(
        serde_json::json!({"id": item, "project_id": input.project}),
    ))
}

#[derive(Deserialize)]
pub struct Retag {
    pub items: Vec<String>,
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
}
/// `POST /api/v1/projects/{project}/tags`: adds and removes tags on many publications; each one
/// that changes gets a new version (same text and files).
pub async fn retag(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<Retag>,
) -> Result<Json<serde_json::Value>> {
    caller.role(&s, &project, true).await?;
    if input.items.len() > MAX_ITEMS || input.add.len() > 20 || input.remove.len() > 20 {
        return Err(Error::bad("Too many publications or tags"));
    }
    for tag in &input.add {
        text(tag, 64, "Tag")?;
    }
    let _guard = s.writes.lock().await;
    let mut changed = 0;
    let mut tx = s.db.begin().await?;
    for item in &input.items {
        let Some(r) = sqlx::query("SELECT i.head,r.* FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head WHERE i.id=? AND i.project_id=? AND i.trashed=0")
            .bind(item)
            .bind(&project)
            .fetch_optional(&mut *tx)
            .await?
        else {
            continue;
        };
        let current: Vec<String> = serde_json::from_str(&r.get::<String, _>("tags"))?;
        let mut tags: Vec<String> = current
            .iter()
            .filter(|t| !input.remove.iter().any(|x| x.eq_ignore_ascii_case(t)))
            .cloned()
            .collect();
        for tag in &input.add {
            if !tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) && tags.len() < 20 {
                tags.push(tag.trim().to_string());
            }
        }
        if tags == current {
            continue;
        }
        let head: i64 = r.get("head");
        sqlx::query("INSERT INTO revisions(item_id,version,title,body,tags,author_id,created_at,origin) VALUES (?,?,?,?,?,?,?,?)")
            .bind(item)
            .bind(head + 1)
            .bind(r.get::<String, _>("title"))
            .bind(r.get::<String, _>("body"))
            .bind(serde_json::to_string(&tags)?)
            .bind(&caller.user)
            .bind(now())
            .bind("tags")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO attachments(id,item_id,version,upload_id) SELECT lower(hex(randomblob(16))),item_id,?,upload_id FROM attachments WHERE item_id=? AND version=? ORDER BY rowid")
            .bind(head + 1)
            .bind(item)
            .bind(head)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE items SET head=? WHERE id=?")
            .bind(head + 1)
            .bind(item)
            .execute(&mut *tx)
            .await?;
        super::search::index(&mut tx, item).await?;
        event_tx(
            &mut tx,
            &project,
            Some(item),
            "revised",
            Actor::from(&caller),
        )
        .await?;
        changed += 1;
    }
    tx.commit().await?;
    Ok(Json(serde_json::json!({"changed": changed})))
}
