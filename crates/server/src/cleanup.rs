//! Cleanup suggestions: publications that could go to the trash, and trashed ones that could be
//! deleted for good. Nothing here deletes anything; people act on a suggestion with the usual
//! trash and purge endpoints, or dismiss it.
use super::auth::Caller;
use super::*;
use axum::extract::{Path, State as ExtractState};
use sqlx::Row;

/// Files at least this large, untouched for `idle_days`, are worth a second look.
const LARGE: i64 = 100 * 1024 * 1024;
const DAY: i64 = 86_400;

#[derive(Clone, Copy, Serialize)]
pub struct Thresholds {
    /// Days a publication stays in a discarded status before it is suggested for the trash.
    pub stale_days: i64,
    /// Days without changes before large publications are suggested for the trash.
    pub idle_days: i64,
    /// Days in the trash before a publication is suggested for deletion.
    pub purge_days: i64,
}
impl Default for Thresholds {
    fn default() -> Self {
        Self {
            stale_days: 30,
            idle_days: 180,
            purge_days: 30,
        }
    }
}
pub async fn thresholds(s: &State) -> Result<Thresholds> {
    let d = Thresholds::default();
    let get = |key: &'static str, default: i64| async move {
        Ok::<_, Error>(
            super::instance::setting(s, key)
                .await?
                .and_then(|v| v.parse().ok())
                .unwrap_or(default),
        )
    };
    Ok(Thresholds {
        stale_days: get("cleanup_stale_days", d.stale_days).await?,
        idle_days: get("cleanup_idle_days", d.idle_days).await?,
        purge_days: get("cleanup_purge_days", d.purge_days).await?,
    })
}

#[derive(Serialize)]
pub struct Suggestion {
    pub item_id: String,
    pub title: String,
    pub kind: String,
    /// `discarded`, `duplicate`, `idle` (for the trash) or `trashed` (for deletion).
    pub reason: &'static str,
    /// The status name, the title of the original, or nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Since when the reason applies, Unix seconds.
    pub since: i64,
    /// Bytes of every version's files; deleting frees at most this.
    pub bytes: i64,
}
#[derive(Serialize)]
pub struct Suggestions {
    pub to_trash: Vec<Suggestion>,
    pub to_purge: Vec<Suggestion>,
    /// What deleting everything in `to_purge` would free, at most.
    pub purge_bytes: i64,
}

pub async fn suggestions(s: &State, project: &str) -> Result<Suggestions> {
    let t = thresholds(s).await?;
    let now = Utc::now().timestamp();
    // Size of each publication: its files in every version, counted once.
    let size = "(SELECT coalesce(sum(size),0) FROM uploads WHERE id IN (SELECT upload_id FROM attachments WHERE item_id=i.id))";
    let dismissed = "NOT EXISTS (SELECT 1 FROM cleanup_dismissed d WHERE d.item_id=i.id AND d.kind=?2 AND d.until>?3)";
    let mut to_trash = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |list: &mut Vec<Suggestion>, r: &sqlx::sqlite::SqliteRow, reason, detail| {
        let item: String = r.get("id");
        if seen.insert(item.clone()) {
            list.push(Suggestion {
                item_id: item,
                title: r.get("title"),
                kind: r.get("kind"),
                reason,
                detail,
                since: r.get("since"),
                bytes: r.get("bytes"),
            });
        }
    };

    // Discarded (closed) long enough ago, with no new version since.
    let rows = sqlx::query(&format!(
        "SELECT i.id,i.kind,r.title,st.name AS status,{size} AS bytes,
         CAST(max(coalesce(strftime('%s',i.status_at),0),strftime('%s',r.created_at)) AS INTEGER) AS since
         FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head JOIN statuses st ON st.id=i.status_id
         WHERE i.project_id=?1 AND i.trashed=0 AND st.category='closed' AND {dismissed}
         AND since<?4 ORDER BY since"
    ))
    .bind(project)
    .bind("trash")
    .bind(now)
    .bind(now - t.stale_days * DAY)
    .fetch_all(&s.db)
    .await?;
    for r in &rows {
        push(&mut to_trash, r, "discarded", Some(r.get("status")));
    }

    // Exact copies: every file of the current version is already in an older publication.
    let rows = sqlx::query(&format!(
        "SELECT i.id,i.seq,i.kind,r.title,up.sha256,CAST(strftime('%s',r.created_at) AS INTEGER) AS since,
         {size} AS bytes,{dismissed} AS open
         FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head
         JOIN attachments a ON a.item_id=i.id AND a.version=i.head JOIN uploads up ON up.id=a.upload_id
         WHERE i.project_id=?1 AND i.trashed=0 ORDER BY i.seq"
    ))
    .bind(project)
    .bind("trash")
    .bind(now)
    .fetch_all(&s.db)
    .await?;
    // The first publication holding each file, and each publication's files.
    let mut first: std::collections::HashMap<String, (i64, String)> = Default::default();
    let mut files: std::collections::BTreeMap<i64, Vec<&sqlx::sqlite::SqliteRow>> =
        Default::default();
    for r in &rows {
        let seq: i64 = r.get("seq");
        first
            .entry(r.get("sha256"))
            .or_insert_with(|| (seq, r.get("title")));
        files.entry(seq).or_default().push(r);
    }
    for (seq, list) in &files {
        let originals: Vec<&(i64, String)> = list
            .iter()
            .filter_map(|r| first.get(&r.get::<String, _>("sha256")))
            .filter(|(at, _)| at < seq)
            .collect();
        if originals.len() == list.len() && list[0].get::<bool, _>("open") {
            push(
                &mut to_trash,
                list[0],
                "duplicate",
                Some(originals[0].1.clone()),
            );
        }
    }

    // Large and untouched for a long time: no version, comment or status change.
    let rows = sqlx::query(&format!(
        "SELECT * FROM (SELECT i.id,i.kind,r.title,{size} AS bytes,
           CAST(max(
             (SELECT max(strftime('%s',created_at)) FROM revisions WHERE item_id=i.id),
             coalesce((SELECT max(strftime('%s',created_at)) FROM comments WHERE item_id=i.id),0),
             coalesce(strftime('%s',i.status_at),0)) AS INTEGER) AS since
         FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head
         WHERE i.project_id=?1 AND i.trashed=0 AND {dismissed})
         WHERE bytes>=?4 AND since<?5 ORDER BY bytes DESC"
    ))
    .bind(project)
    .bind("trash")
    .bind(now)
    .bind(LARGE)
    .bind(now - t.idle_days * DAY)
    .fetch_all(&s.db)
    .await?;
    for r in &rows {
        push(&mut to_trash, r, "idle", None);
    }

    // In the trash long enough to delete for good.
    let rows = sqlx::query(&format!(
        "SELECT i.id,i.kind,r.title,{size} AS bytes,i.trashed_at AS since
         FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head
         WHERE i.project_id=?1 AND i.trashed=1 AND {dismissed} AND i.trashed_at<?4 ORDER BY i.trashed_at"
    ))
    .bind(project)
    .bind("purge")
    .bind(now)
    .bind(now - t.purge_days * DAY)
    .fetch_all(&s.db)
    .await?;
    let mut to_purge = Vec::new();
    for r in &rows {
        push(&mut to_purge, r, "trashed", None);
    }
    let purge_bytes = to_purge.iter().map(|x| x.bytes).sum();
    Ok(Suggestions {
        to_trash,
        to_purge,
        purge_bytes,
    })
}

/// `GET /api/v1/projects/{project}/cleanup`: suggestions for people who can trash things.
pub async fn list(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<Json<Suggestions>> {
    caller.role(&s, &project, true).await?;
    Ok(Json(suggestions(&s, &project).await?))
}

#[derive(Deserialize)]
pub struct Dismiss {
    pub item_id: String,
    /// `trash` or `purge`.
    pub kind: String,
    /// How long to stop suggesting it; 90 days by default, at most ten years.
    pub days: Option<i64>,
}
/// `POST /api/v1/projects/{project}/cleanup/dismiss`: stop suggesting one publication for a while.
pub async fn dismiss(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<Dismiss>,
) -> Result<StatusCode> {
    caller.role(&s, &project, true).await?;
    if !["trash", "purge"].contains(&input.kind.as_str()) {
        return Err(Error::bad("kind must be trash or purge"));
    }
    let days = input.days.unwrap_or(90).clamp(1, 3650);
    let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM items WHERE id=? AND project_id=?")
        .bind(&input.item_id)
        .bind(&project)
        .fetch_optional(&s.db)
        .await?;
    found.ok_or_else(Error::missing)?;
    sqlx::query("INSERT INTO cleanup_dismissed(item_id,kind,until) VALUES (?,?,?) ON CONFLICT(item_id,kind) DO UPDATE SET until=excluded.until")
        .bind(&input.item_id)
        .bind(&input.kind)
        .bind(Utc::now().timestamp() + days * DAY)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/admin/cleanup`: projects with suggestions, largest savings first.
pub async fn overview(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.human()?;
    if !caller.admin {
        return Err(Error::forbidden());
    }
    let projects = sqlx::query("SELECT id,name FROM projects ORDER BY name")
        .fetch_all(&s.db)
        .await?;
    let mut out = Vec::new();
    for p in projects {
        let id: String = p.get("id");
        let found = suggestions(&s, &id).await?;
        if found.to_trash.is_empty() && found.to_purge.is_empty() {
            continue;
        }
        out.push(serde_json::json!({
            "project_id": id,
            "name": p.get::<String, _>("name"),
            "to_trash": found.to_trash.len(),
            "to_purge": found.to_purge.len(),
            "trash_bytes": found.to_trash.iter().map(|x| x.bytes).sum::<i64>(),
            "purge_bytes": found.purge_bytes,
        }));
    }
    out.sort_by_key(|p| {
        std::cmp::Reverse(
            p["purge_bytes"].as_i64().unwrap_or(0) + p["trash_bytes"].as_i64().unwrap_or(0),
        )
    });
    Ok(Json(out))
}

/// Tells each project's owner, at most once a week, that there are suggestions to review.
pub async fn notify_owners(s: &State) -> anyhow::Result<()> {
    let now = Utc::now().timestamp();
    let due = sqlx::query(
        "SELECT p.id,(SELECT user_id FROM members m WHERE m.project_id=p.id AND m.role='owner' LIMIT 1) AS owner
         FROM projects p WHERE p.cleanup_notified_at IS NULL OR p.cleanup_notified_at<?",
    )
    .bind(now - 7 * DAY)
    .fetch_all(&s.db)
    .await?;
    for p in due {
        let (project, owner): (String, Option<String>) = (p.get("id"), p.get("owner"));
        let Some(owner) = owner else { continue };
        let found = suggestions(s, &project)
            .await
            .map_err(|e| anyhow::anyhow!(e.2))?;
        let count = found.to_trash.len() + found.to_purge.len();
        if count == 0 {
            continue;
        }
        let mut tx = s.db.begin().await?;
        super::comments::notify(
            &mut tx,
            &[owner],
            "cleanup",
            &project,
            None,
            None,
            Some(&count.to_string()),
        )
        .await
        .map_err(|e| anyhow::anyhow!(e.2))?;
        sqlx::query("UPDATE projects SET cleanup_notified_at=? WHERE id=?")
            .bind(now)
            .bind(&project)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    }
    Ok(())
}
