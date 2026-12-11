//! Security log: sign-ins, password and token changes, account and project administration.
//! Administrators read all of it; everyone can read the entries about their own account.
use super::auth::Caller;
use super::guard::ClientIp;
use super::*;
use axum::extract::{Query, State as ExtractState};
use sqlx::{Row, SqliteExecutor};

/// Records one entry. `actor` did `action` to `target` (a user, project or token id).
pub(crate) async fn record<'e>(
    db: impl SqliteExecutor<'e>,
    actor: Option<&str>,
    action: &str,
    target: Option<&str>,
    ip: Option<&ClientIp>,
    detail: Option<String>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO audit(created_at,actor_id,action,target,ip,detail) VALUES (?,?,?,?,?,?)",
    )
    .bind(now())
    .bind(actor)
    .bind(action)
    .bind(target)
    .bind(ip.map(|i| i.0.clone()))
    .bind(detail)
    .execute(db)
    .await?;
    Ok(())
}
/// Like `record`, for places where a failed log line must not fail the request.
pub(crate) async fn note(
    s: &State,
    actor: Option<&str>,
    action: &str,
    target: Option<&str>,
    ip: Option<&ClientIp>,
    detail: Option<String>,
) {
    if let Err(Error(_, _, message)) = record(&s.db, actor, action, target, ip, detail).await {
        tracing::warn!(message, action, "could not write the audit log");
    }
}

#[derive(Deserialize, Default)]
pub struct AuditQuery {
    pub cursor: Option<i64>,
    pub user: Option<String>,
    pub action: Option<String>,
}
fn entry(r: &sqlx::sqlite::SqliteRow) -> serde_json::Value {
    serde_json::json!({
        "seq": r.get::<i64, _>("seq"),
        "created_at": r.get::<String, _>("created_at"),
        "action": r.get::<String, _>("action"),
        "actor": r.get::<Option<String>, _>("actor"),
        "actor_id": r.get::<Option<String>, _>("actor_id"),
        "target": r.get::<Option<String>, _>("target"),
        "target_name": r.get::<Option<String>, _>("target_name"),
        "ip": r.get::<Option<String>, _>("ip"),
        "detail": r.get::<Option<String>, _>("detail"),
    })
}
const SELECT: &str = "SELECT a.*,u.username AS actor,COALESCE(t.username,p.name) AS target_name FROM audit a LEFT JOIN users u ON u.id=a.actor_id LEFT JOIN users t ON t.id=a.target LEFT JOIN projects p ON p.id=a.target";

/// `GET /api/v1/admin/audit`: newest first, 100 per page, optionally for one user or action.
pub async fn list(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Query(q): Query<AuditQuery>,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    if !caller.admin {
        return Err(Error::forbidden());
    }
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE a.seq<? AND (? IS NULL OR a.actor_id=? OR a.target=?) AND (? IS NULL OR a.action=?) ORDER BY a.seq DESC LIMIT 101"
    )))
    .bind(q.cursor.unwrap_or(i64::MAX))
    .bind(&q.user)
    .bind(&q.user)
    .bind(&q.user)
    .bind(&q.action)
    .bind(&q.action)
    .fetch_all(&s.db)
    .await?;
    let next = (rows.len() > 100).then(|| rows[99].get::<i64, _>("seq"));
    Ok(Json(serde_json::json!({
        "items": rows.iter().take(100).map(entry).collect::<Vec<_>>(),
        "next_cursor": next,
    })))
}
/// `GET /api/v1/me/audit`: the latest security events about your own account.
pub async fn mine(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.human()?;
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE a.actor_id=? OR a.target=? ORDER BY a.seq DESC LIMIT 50"
    )))
    .bind(&caller.user)
    .bind(&caller.user)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(rows.iter().map(entry).collect()))
}
