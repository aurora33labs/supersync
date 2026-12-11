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
    /// At most `LISTED` of each, best first; the totals below count them all.
    pub to_trash: Vec<Suggestion>,
    pub to_purge: Vec<Suggestion>,
    /// What deleting every publication suggested for deletion would free, at most.
    pub purge_bytes: i64,
    /// How many publications are suggested for the trash, listed or not.
    pub to_trash_count: i64,
    /// How many are suggested for deletion, listed or not.
    pub to_purge_count: i64,
    /// What trashing every suggested publication would free once deleted, at most.
    pub trash_bytes: i64,
}
/// How many suggestions there are and what they would free, without listing them.
pub struct Totals {
    pub to_trash: i64,
    pub to_purge: i64,
    pub trash_bytes: i64,
    pub purge_bytes: i64,
}

/// Suggestions listed per group; a project with more shows the first ones and the totals.
const LISTED: i64 = 200;
/// Size of the publication `item` (a table alias): its files in every version, counted once.
fn size(item: &str) -> String {
    format!(
        "(SELECT coalesce(sum(size),0) FROM uploads WHERE id IN (SELECT upload_id FROM attachments WHERE item_id={item}.id))"
    )
}

/// Publications that could go to the trash, one row per publication with its first reason
/// (`grp` 1 discarded, 2 duplicate, 3 idle) and the key that orders it within that reason.
/// Parameters: ?1 project, ?2 now, ?3 discarded before, ?4 untouched before.
fn trash_candidates() -> String {
    format!(
        "live AS (
           SELECT i.id,i.seq,i.head,i.status_id,i.status_at,r.created_at FROM items i
           JOIN revisions r ON r.item_id=i.id AND r.version=i.head
           WHERE i.project_id=?1 AND i.trashed=0
           AND NOT EXISTS (SELECT 1 FROM cleanup_dismissed d WHERE d.item_id=i.id AND d.kind='trash' AND d.until>?2)),
         found AS (
           -- Discarded (closed) long enough ago, with no new version since.
           SELECT 1 AS grp,l.id,
             CAST(max(coalesce(strftime('%s',l.status_at),0),strftime('%s',l.created_at)) AS INTEGER) AS since,
             CAST(max(coalesce(strftime('%s',l.status_at),0),strftime('%s',l.created_at)) AS INTEGER) AS key
           FROM live l JOIN statuses st ON st.id=l.status_id WHERE st.category='closed' AND since<?3
           UNION ALL
           -- Exact copies: every file of the current version is in an older publication's current version.
           SELECT 2,l.id,CAST(strftime('%s',l.created_at) AS INTEGER),l.seq FROM live l
           WHERE EXISTS (SELECT 1 FROM attachments a WHERE a.item_id=l.id AND a.version=l.head)
           AND NOT EXISTS (SELECT 1 FROM attachments a JOIN uploads up ON up.id=a.upload_id
             WHERE a.item_id=l.id AND a.version=l.head AND NOT EXISTS ({older}))
           UNION ALL
           -- Large and untouched for a long time: no version, comment or status change.
           SELECT 3,id,since,-bytes FROM (SELECT l.id,{size} AS bytes,
             CAST(max(
               (SELECT max(strftime('%s',created_at)) FROM revisions WHERE item_id=l.id),
               coalesce((SELECT max(strftime('%s',created_at)) FROM comments WHERE item_id=l.id),0),
               coalesce(strftime('%s',l.status_at),0)) AS INTEGER) AS since
             FROM live l)
           WHERE bytes>={LARGE} AND since<?4),
         best AS (SELECT *,row_number() OVER (PARTITION BY id ORDER BY grp) AS n FROM found)",
        older = OLDER_COPY,
        size = size("l"),
    )
}
/// An older publication `j` whose current version holds the upload `up`'s bytes (`l` is newer).
/// CROSS JOIN keeps this order (by hash, then its attachments) instead of walking every older
/// item of the project for each file.
const OLDER_COPY: &str = "SELECT 1 FROM uploads u2 CROSS JOIN attachments b ON b.upload_id=u2.id
    CROSS JOIN items j ON j.id=b.item_id AND j.head=b.version
    WHERE u2.project_id=?1 AND u2.sha256=up.sha256 AND j.project_id=?1 AND j.trashed=0 AND j.seq<l.seq";
/// Trashed long enough to delete for good. Parameters: ?1 project, ?2 now, ?5 trashed before.
const PURGE_CANDIDATES: &str = "FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head
    WHERE i.project_id=?1 AND i.trashed=1 AND i.trashed_at<?5
    AND NOT EXISTS (SELECT 1 FROM cleanup_dismissed d WHERE d.item_id=i.id AND d.kind='purge' AND d.until>?2)";

/// Now and the three cutoffs, bound as ?2–?5 after the project.
fn cutoffs(t: Thresholds) -> [i64; 4] {
    let now = Utc::now().timestamp();
    [
        now,
        now - t.stale_days * DAY,
        now - t.idle_days * DAY,
        now - t.purge_days * DAY,
    ]
}

pub async fn suggestions(s: &State, project: &str) -> Result<Suggestions> {
    let [now, stale, idle, purge] = cutoffs(thresholds(s).await?);
    // The page of each group is chosen first; sizes and details only for the rows listed.
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "WITH {candidates},
         page AS (SELECT id,grp,since,key FROM best WHERE n=1 ORDER BY grp,key LIMIT ?6)
         SELECT i.id,i.kind,r.title,p.grp,p.since,{size} AS bytes,
           CASE p.grp WHEN 1 THEN (SELECT name FROM statuses WHERE id=i.status_id)
           WHEN 2 THEN (SELECT r2.title FROM attachments a JOIN uploads up ON up.id=a.upload_id
             CROSS JOIN uploads u2 ON u2.project_id=?1 AND u2.sha256=up.sha256
             CROSS JOIN attachments b ON b.upload_id=u2.id CROSS JOIN items j ON j.id=b.item_id AND j.head=b.version
             CROSS JOIN revisions r2 ON r2.item_id=j.id AND r2.version=j.head
             WHERE a.item_id=i.id AND a.version=i.head AND j.project_id=?1 AND j.trashed=0 AND j.seq<i.seq
             ORDER BY a.rowid,j.seq LIMIT 1) END AS detail
         FROM page p JOIN items i ON i.id=p.id JOIN revisions r ON r.item_id=i.id AND r.version=i.head
         ORDER BY p.grp,p.key",
        candidates = trash_candidates(),
        size = size("i"),
    )))
    .bind(project)
    .bind(now)
    .bind(stale)
    .bind(idle)
    .bind(purge)
    .bind(LISTED)
    .fetch_all(&s.db)
    .await?;
    let item = |r: &sqlx::sqlite::SqliteRow, reason| Suggestion {
        item_id: r.get("id"),
        title: r.get("title"),
        kind: r.get("kind"),
        reason,
        detail: r.get("detail"),
        since: r.get("since"),
        bytes: r.get("bytes"),
    };
    let to_trash: Vec<Suggestion> = rows
        .iter()
        .map(|r| {
            let reason = match r.get::<i64, _>("grp") {
                1 => "discarded",
                2 => "duplicate",
                _ => "idle",
            };
            item(r, reason)
        })
        .collect();
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "WITH page AS (SELECT i.id,i.trashed_at {PURGE_CANDIDATES} ORDER BY i.trashed_at LIMIT ?6)
         SELECT i.id,i.kind,r.title,{size} AS bytes,i.trashed_at AS since,NULL AS detail
         FROM page p JOIN items i ON i.id=p.id JOIN revisions r ON r.item_id=i.id AND r.version=i.head
         ORDER BY i.trashed_at",
        size = size("i"),
    )))
    .bind(project)
    .bind(now)
    .bind(stale)
    .bind(idle)
    .bind(purge)
    .bind(LISTED)
    .fetch_all(&s.db)
    .await?;
    let to_purge: Vec<Suggestion> = rows.iter().map(|r| item(r, "trashed")).collect();
    // Short lists are complete, so their totals need no second pass.
    let listed = |list: &[Suggestion]| (list.len() as i64, list.iter().map(|x| x.bytes).sum());
    let t = if to_trash.len() as i64 >= LISTED || to_purge.len() as i64 >= LISTED {
        totals(s, project).await?
    } else {
        let ((to_trash, trash_bytes), (to_purge, purge_bytes)) =
            (listed(&to_trash), listed(&to_purge));
        Totals {
            to_trash,
            to_purge,
            trash_bytes,
            purge_bytes,
        }
    };
    Ok(Suggestions {
        to_trash,
        to_purge,
        purge_bytes: t.purge_bytes,
        to_trash_count: t.to_trash,
        to_purge_count: t.to_purge,
        trash_bytes: t.trash_bytes,
    })
}

/// Counts and bytes of a project's suggestions, as aggregates (nothing is listed).
pub async fn totals(s: &State, project: &str) -> Result<Totals> {
    let [now, stale, idle, purge] = cutoffs(thresholds(s).await?);
    let r = sqlx::query(sqlx::AssertSqlSafe(format!(
        "WITH {candidates}
         SELECT (SELECT count(*) FROM best WHERE n=1) AS to_trash,
           (SELECT coalesce(sum({size}),0) FROM best b JOIN items i ON i.id=b.id WHERE b.n=1) AS trash_bytes,
           (SELECT count(*) {PURGE_CANDIDATES}) AS to_purge,
           (SELECT coalesce(sum({size}),0) {PURGE_CANDIDATES}) AS purge_bytes",
        candidates = trash_candidates(),
        size = size("i"),
    )))
    .bind(project)
    .bind(now)
    .bind(stale)
    .bind(idle)
    .bind(purge)
    .fetch_one(&s.db)
    .await?;
    Ok(Totals {
        to_trash: r.get("to_trash"),
        to_purge: r.get("to_purge"),
        trash_bytes: r.get("trash_bytes"),
        purge_bytes: r.get("purge_bytes"),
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
        let found = totals(&s, &id).await?;
        if found.to_trash == 0 && found.to_purge == 0 {
            continue;
        }
        out.push(serde_json::json!({
            "project_id": id,
            "name": p.get::<String, _>("name"),
            "to_trash": found.to_trash,
            "to_purge": found.to_purge,
            "trash_bytes": found.trash_bytes,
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
        let found = totals(s, &project)
            .await
            .map_err(|e| anyhow::anyhow!(e.2))?;
        let count = found.to_trash + found.to_purge;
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
