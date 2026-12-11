//! Per-project workflows: an ordered list of statuses (New → Approved → Published…) that each
//! publication sits in. Names and colors are the project's own; every status belongs to one of four
//! fixed categories, so "what is still pending" means the same in every project. The status lives
//! on the publication, so changing it never creates a version.
use super::auth::Caller;
use super::content::{Actor, event_detail_tx, item_project};
use super::*;
use axum::extract::{Path, State as ExtractState};
use sqlx::{Row, Sqlite, Transaction};
use std::collections::HashMap;
use supersync_core::ItemStatus;

pub const CATEGORIES: [&str; 4] = ["todo", "active", "done", "closed"];
pub const COLORS: [&str; 9] = [
    "gray", "blue", "teal", "green", "amber", "orange", "red", "pink", "violet",
];
const MAX_STATUSES: usize = 12;
const MAX_ITEMS: usize = 200;

/// One status of a template: English name, Spanish name, color, category.
type TemplateStatus = (&'static str, &'static str, &'static str, &'static str);
/// Ready-made workflows. The first is the default for projects created without choosing one.
pub const TEMPLATES: [(&str, &[TemplateStatus]); 2] = [
    (
        "basic",
        &[
            ("Draft", "Borrador", "gray", "todo"),
            ("In review", "En revisión", "amber", "active"),
            ("Approved", "Aprobado", "blue", "active"),
            ("Final", "Final", "green", "done"),
            ("Discarded", "Descartado", "red", "closed"),
        ],
    ),
    (
        "social",
        &[
            ("New", "Nuevo", "gray", "todo"),
            ("In review", "En revisión", "amber", "active"),
            ("Approved", "Aprobado", "blue", "active"),
            ("Scheduled", "Programado", "violet", "active"),
            ("Published", "Publicado", "green", "done"),
            ("Discarded", "Descartado", "red", "closed"),
        ],
    ),
];

/// A template's statuses with names in `locale` (`es`, otherwise English).
pub(crate) fn template(key: &str, locale: &str) -> Result<Vec<StatusInput>> {
    let (_, list) = TEMPLATES
        .iter()
        .find(|(k, _)| *k == key)
        .ok_or_else(|| Error::bad("Unknown workflow template; use basic or social"))?;
    let spanish = locale.to_ascii_lowercase().starts_with("es");
    Ok(list
        .iter()
        .map(|(en, es, color, category)| StatusInput {
            id: None,
            name: (if spanish { *es } else { *en }).into(),
            color: (*color).into(),
            category: (*category).into(),
        })
        .collect())
}

/// `GET /api/v1/workflow/templates?locale=es`
pub async fn templates(
    caller: Caller,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Result<Json<serde_json::Value>> {
    let _ = caller;
    let locale = q.get("locale").map(String::as_str).unwrap_or("en");
    let mut out = Vec::new();
    for (key, _) in TEMPLATES {
        let statuses: Vec<serde_json::Value> = template(key, locale)?
            .into_iter()
            .map(|s| serde_json::json!({"name": s.name, "color": s.color, "category": s.category}))
            .collect();
        out.push(serde_json::json!({"key": key, "statuses": statuses}));
    }
    Ok(Json(serde_json::json!({"templates": out})))
}

/// Checks a list of statuses: 2 to 12, known colors and categories, distinct names.
pub(crate) fn validate(list: &[StatusInput]) -> Result<()> {
    if list.len() < 2 || list.len() > MAX_STATUSES {
        return Err(Error::bad(format!(
            "A workflow has between 2 and {MAX_STATUSES} statuses"
        ))
        .code("workflow_required"));
    }
    let mut seen = Vec::new();
    for st in list {
        text(&st.name, 40, "Status name")?;
        if st.name.contains(',') {
            return Err(Error::bad("Status names can't contain commas"));
        }
        if !COLORS.contains(&st.color.as_str()) || !CATEGORIES.contains(&st.category.as_str()) {
            return Err(Error::bad("Unknown color or category"));
        }
        let folded = fold(&st.name);
        if seen.contains(&folded) {
            return Err(Error::bad(format!(
                "Two statuses are called \"{}\"",
                st.name
            )));
        }
        seen.push(folded);
    }
    Ok(())
}

/// Adds a new project's statuses (already validated); returns the first one's id.
pub(crate) async fn install(
    tx: &mut Transaction<'_, Sqlite>,
    project: &str,
    list: &[StatusInput],
) -> Result<String> {
    let mut first = None;
    for (position, st) in list.iter().enumerate() {
        let status = id();
        sqlx::query(
            "INSERT INTO statuses(id,project_id,name,color,category,position) VALUES (?,?,?,?,?,?)",
        )
        .bind(&status)
        .bind(project)
        .bind(st.name.trim())
        .bind(&st.color)
        .bind(&st.category)
        .bind(position as i64)
        .execute(&mut **tx)
        .await?;
        first.get_or_insert(status);
    }
    first.ok_or_else(|| Error::bad("A workflow needs statuses"))
}

/// Every project has a workflow. Projects from before that rule get the default template, with
/// their publications in its first status, and a note for the owner to review it.
pub async fn backfill(db: &sqlx::SqlitePool, locale: &str) -> Result<usize> {
    let projects: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT p.id,(SELECT user_id FROM members m WHERE m.project_id=p.id AND m.role='owner' LIMIT 1) FROM projects p WHERE NOT EXISTS (SELECT 1 FROM statuses s WHERE s.project_id=p.id)",
    )
    .fetch_all(db)
    .await?;
    let list = template(TEMPLATES[0].0, locale)?;
    for (project, owner) in &projects {
        let mut tx = db.begin().await?;
        let first = install(&mut tx, project, &list).await?;
        sqlx::query("UPDATE items SET status_id=?,status_at=?,status_by=NULL WHERE project_id=? AND status_id IS NULL")
            .bind(&first)
            .bind(now())
            .bind(project)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE projects SET workflow_auto=1 WHERE id=?")
            .bind(project)
            .execute(&mut *tx)
            .await?;
        if let Some(owner) = owner {
            let detail = serde_json::json!({"statuses": list.iter().map(|s| &s.name).collect::<Vec<_>>(), "automatic": true});
            let actor = Actor {
                user: owner,
                via: Some("SuperSync"),
                token: None,
            };
            event_detail_tx(
                &mut tx,
                project,
                None,
                "workflow_changed",
                actor,
                Some(&detail),
            )
            .await?;
        }
        tx.commit().await?;
    }
    Ok(projects.len())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub id: String,
    pub name: String,
    pub color: String,
    pub category: String,
    #[serde(default)]
    pub count: i64,
}

/// Compares names the way people type them: case and accents don't matter.
pub(crate) fn fold(name: &str) -> String {
    name.trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// The project's statuses in order, with how many publications (not in the trash) are in each.
/// Counting by project and status reads the `items_status` index instead of every item.
pub(crate) async fn statuses(db: &sqlx::SqlitePool, project: &str) -> Result<Vec<Status>> {
    let rows = sqlx::query("SELECT s.id,s.name,s.color,s.category,(SELECT count(*) FROM items i WHERE i.project_id=s.project_id AND i.status_id=s.id AND i.trashed=0) AS count FROM statuses s WHERE s.project_id=? ORDER BY s.position")
        .bind(project)
        .fetch_all(db)
        .await?;
    Ok(rows
        .iter()
        .map(|r| Status {
            id: r.get("id"),
            name: r.get("name"),
            color: r.get("color"),
            category: r.get("category"),
            count: r.get("count"),
        })
        .collect())
}

fn unknown(name: &str, list: &[Status]) -> Error {
    let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
    Error::bad(format!(
        "Unknown status \"{name}\"; this project's statuses are: {}",
        names.join(", ")
    ))
    .code("unknown_status")
}
fn no_workflow() -> Error {
    Error::bad("This project has no workflow").code("no_workflow")
}

/// Finds a status by id or by name (ignoring case and accents).
pub(crate) fn find<'a>(list: &'a [Status], wanted: &str) -> Result<&'a Status> {
    if list.is_empty() {
        return Err(no_workflow());
    }
    let folded = fold(wanted);
    list.iter()
        .find(|s| s.id == wanted || fold(&s.name) == folded)
        .ok_or_else(|| unknown(wanted, list))
}

/// Status ids matching `status` (names or ids, comma-separated) and `stage` (`open` for
/// todo+active, or categories, comma-separated); `None` when neither filters anything.
pub(crate) async fn filter(
    s: &State,
    project: &str,
    status: Option<&str>,
    stage: Option<&str>,
) -> Result<Option<Vec<String>>> {
    let status = status.map(str::trim).filter(|v| !v.is_empty());
    let stage = stage.map(str::trim).filter(|v| !v.is_empty());
    if status.is_none() && stage.is_none() {
        return Ok(None);
    }
    let list = statuses(&s.db, project).await?;
    if list.is_empty() {
        return Err(no_workflow());
    }
    let mut ids: Vec<String> = list.iter().map(|s| s.id.clone()).collect();
    if let Some(status) = status {
        let wanted = status
            .split(',')
            .filter(|v| !v.trim().is_empty())
            .map(|v| find(&list, v).map(|s| s.id.clone()))
            .collect::<Result<Vec<_>>>()?;
        ids.retain(|id| wanted.contains(id));
    }
    if let Some(stage) = stage {
        let mut categories = Vec::new();
        for c in stage.split(',').map(str::trim) {
            match c {
                "open" => categories.extend(["todo", "active"]),
                c if CATEGORIES.contains(&c) => categories.push(c),
                _ => {
                    return Err(Error::bad(
                        "stage must be open, todo, active, done or closed",
                    ));
                }
            }
        }
        ids.retain(|id| {
            list.iter()
                .any(|s| &s.id == id && categories.contains(&s.category.as_str()))
        });
    }
    Ok(Some(ids))
}

/// The status a new or moved-in publication gets: the project's first, or the one with the same
/// name as `like` when there is one.
pub(crate) async fn first(
    tx: &mut Transaction<'_, Sqlite>,
    project: &str,
    like: Option<&str>,
) -> Result<String> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id,name FROM statuses WHERE project_id=? ORDER BY position")
            .bind(project)
            .fetch_all(&mut **tx)
            .await?;
    let same = like.and_then(|name| rows.iter().find(|(_, n)| fold(n) == fold(name)));
    same.or(rows.first())
        .map(|(id, _)| id.clone())
        .ok_or_else(no_workflow)
}

/// The status shown with a publication; `row` must have the `status_*` columns of [`COLUMNS`].
pub(crate) fn from_row(r: &sqlx::sqlite::SqliteRow) -> Option<ItemStatus> {
    let id: Option<String> = r.try_get("status_id").ok().flatten();
    Some(ItemStatus {
        id: id?,
        name: r.try_get("status_name").ok()?,
        color: r.try_get("status_color").ok()?,
        category: r.try_get("status_category").ok()?,
        at: r.try_get("status_at").ok().flatten(),
        by: r.try_get("status_by_name").ok().flatten(),
    })
}
/// Columns for [`from_row`], for a query over `items i`.
pub(crate) const COLUMNS: &str = "i.status_id,i.status_at,(SELECT name FROM statuses WHERE id=i.status_id) AS status_name,(SELECT color FROM statuses WHERE id=i.status_id) AS status_color,(SELECT category FROM statuses WHERE id=i.status_id) AS status_category,(SELECT display_name FROM users WHERE id=i.status_by) AS status_by_name";

/// Moves one publication to `to`; records who did it and what it was. False when already there.
async fn change(
    tx: &mut Transaction<'_, Sqlite>,
    project: &str,
    item: &str,
    to: &Status,
    list: &[Status],
    actor: Actor<'_>,
) -> Result<bool> {
    let current: Option<String> =
        sqlx::query_scalar("SELECT status_id FROM items WHERE id=? AND project_id=?")
            .bind(item)
            .bind(project)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(Error::missing)?;
    if current.as_deref() == Some(to.id.as_str()) {
        return Ok(false);
    }
    sqlx::query("UPDATE items SET status_id=?,status_at=?,status_by=? WHERE id=?")
        .bind(&to.id)
        .bind(now())
        .bind(actor.user)
        .bind(item)
        .execute(&mut **tx)
        .await?;
    let from = current.and_then(|id| list.iter().find(|s| s.id == id).map(|s| s.name.clone()));
    let detail = serde_json::json!({"from": from, "to": to.name, "category": to.category});
    event_detail_tx(
        tx,
        project,
        Some(item),
        "status_changed",
        actor,
        Some(&detail),
    )
    .await?;
    Ok(true)
}

/// `GET /api/v1/projects/{project}/workflow`
pub async fn get(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<Json<serde_json::Value>> {
    caller.role(&s, &project, false).await?;
    let list = statuses(&s.db, &project).await?;
    let auto: bool = sqlx::query_scalar("SELECT workflow_auto FROM projects WHERE id=?")
        .bind(&project)
        .fetch_one(&s.db)
        .await?;
    Ok(Json(
        serde_json::json!({"statuses": list, "automatic": auto}),
    ))
}

/// `POST /api/v1/projects/{project}/workflow/ack`: the owner keeps the workflow set up for them.
pub async fn ack(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<StatusCode> {
    caller.owner(&s, &project).await?;
    sqlx::query("UPDATE projects SET workflow_auto=0 WHERE id=?")
        .bind(&project)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Clone)]
pub struct StatusInput {
    pub id: Option<String>,
    pub name: String,
    pub color: String,
    pub category: String,
}
#[derive(Deserialize)]
pub struct WorkflowInput {
    /// The whole list, in order (2 to 12; a project always has a workflow).
    pub statuses: Vec<StatusInput>,
    /// For each removed status that still has publications: the name of the status they move to.
    #[serde(default)]
    pub reassign: HashMap<String, String>,
}

/// `PUT /api/v1/projects/{project}/workflow`: owners replace the list (rename, reorder, add, remove).
pub async fn put(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<WorkflowInput>,
) -> Result<Json<serde_json::Value>> {
    caller.owner(&s, &project).await?;
    validate(&input.statuses)?;
    let _guard = s.writes.lock().await;
    let old = statuses(&s.db, &project).await?;
    for st in &input.statuses {
        if let Some(id) = &st.id
            && !old.iter().any(|o| &o.id == id)
        {
            return Err(Error::bad("Unknown status id"));
        }
    }
    let mut tx = s.db.begin().await?;
    // Keep ids of statuses that stay (renaming doesn't move anything); new ones get one.
    let mut next: Vec<Status> = Vec::new();
    for (position, st) in input.statuses.iter().enumerate() {
        let id = st.id.clone().unwrap_or_else(id);
        if st.id.is_some() {
            sqlx::query("UPDATE statuses SET name=?,color=?,category=?,position=? WHERE id=?")
                .bind(st.name.trim())
                .bind(&st.color)
                .bind(&st.category)
                .bind(position as i64)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query("INSERT INTO statuses(id,project_id,name,color,category,position) VALUES (?,?,?,?,?,?)")
                .bind(&id)
                .bind(&project)
                .bind(st.name.trim())
                .bind(&st.color)
                .bind(&st.category)
                .bind(position as i64)
                .execute(&mut *tx)
                .await?;
        }
        next.push(Status {
            id,
            name: st.name.trim().into(),
            color: st.color.clone(),
            category: st.category.clone(),
            count: 0,
        });
    }
    let actor = Actor::from(&caller);
    // Publications in removed statuses move where the owner said.
    for gone in old.iter().filter(|o| !next.iter().any(|n| n.id == o.id)) {
        let items: Vec<String> = sqlx::query_scalar("SELECT id FROM items WHERE status_id=?")
            .bind(&gone.id)
            .fetch_all(&mut *tx)
            .await?;
        if !items.is_empty() {
            let target = input
                .reassign
                .get(&gone.id)
                .or_else(|| input.reassign.get(&gone.name))
                .ok_or_else(|| {
                    Error::bad(format!(
                        "Choose where the publications in \"{}\" go",
                        gone.name
                    ))
                    .code("reassign_required")
                })?;
            let to = find(&next, target)?.clone();
            for item in &items {
                change(&mut tx, &project, item, &to, &old, actor).await?;
            }
        }
        sqlx::query("DELETE FROM statuses WHERE id=?")
            .bind(&gone.id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE projects SET workflow_auto=0 WHERE id=?")
        .bind(&project)
        .execute(&mut *tx)
        .await?;
    let detail = serde_json::json!({"statuses": next.iter().map(|s| &s.name).collect::<Vec<_>>()});
    event_detail_tx(
        &mut tx,
        &project,
        None,
        "workflow_changed",
        actor,
        Some(&detail),
    )
    .await?;
    tx.commit().await?;
    let list = statuses(&s.db, &project).await?;
    Ok(Json(
        serde_json::json!({"statuses": list, "automatic": false}),
    ))
}

#[derive(Deserialize)]
pub struct SetStatus {
    /// Status name (case and accents don't matter) or id.
    pub status: String,
}
/// `PUT /api/v1/items/{item}/status`
pub async fn set(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
    Json(input): Json<SetStatus>,
) -> Result<Json<serde_json::Value>> {
    let (project, _, _) = item_project(&s, &caller, &item, true).await?;
    let list = statuses(&s.db, &project).await?;
    let to = find(&list, &input.status)?;
    let _guard = s.writes.lock().await;
    let mut tx = s.db.begin().await?;
    let changed = change(&mut tx, &project, &item, to, &list, Actor::from(&caller)).await?;
    tx.commit().await?;
    Ok(Json(serde_json::json!({"changed": changed, "status": to})))
}

#[derive(Deserialize)]
pub struct SetMany {
    pub items: Vec<String>,
    pub status: String,
}
/// `POST /api/v1/projects/{project}/status`: moves a selection to one status.
pub async fn set_many(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<SetMany>,
) -> Result<Json<serde_json::Value>> {
    caller.role(&s, &project, true).await?;
    if input.items.len() > MAX_ITEMS {
        return Err(Error::bad("Too many publications"));
    }
    let list = statuses(&s.db, &project).await?;
    let to = find(&list, &input.status)?;
    let _guard = s.writes.lock().await;
    let mut tx = s.db.begin().await?;
    let mut changed = 0;
    for item in &input.items {
        match change(&mut tx, &project, item, to, &list, Actor::from(&caller)).await {
            Ok(true) => changed += 1,
            Ok(false) => {}
            // Publications from another project are skipped, like the other bulk actions.
            Err(e) if e.0 == StatusCode::NOT_FOUND => {}
            Err(e) => return Err(e),
        }
    }
    tx.commit().await?;
    Ok(Json(serde_json::json!({"changed": changed, "status": to})))
}
