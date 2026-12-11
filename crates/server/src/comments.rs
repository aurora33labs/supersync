//! Comments on publications and the notifications people get about their work: replies,
//! @mentions, new versions of what they published, and changes to their memberships.
use super::auth::Caller;
use super::content::{event_tx, item_project};
use super::*;
use axum::extract::{Path, Query, State as ExtractState};
use sqlx::{Row, Sqlite, Transaction};

const COMMENT_LIMIT: usize = 10_000;

/// Usernames mentioned as `@name` in a text.
pub(crate) fn mentions(text: &str) -> Vec<String> {
    let mut names: Vec<String> = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '@'))
        .filter_map(|w| w.strip_prefix('@'))
        .filter(|n| (3..=64).contains(&n.len()) && !n.contains('@'))
        .map(str::to_string)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Tells `recipients` about something in `project`. The actor and people who are not members
/// any more are skipped. Runs inside the caller's transaction.
pub(crate) async fn notify(
    tx: &mut Transaction<'_, Sqlite>,
    recipients: &[String],
    kind: &str,
    project: &str,
    item: Option<&str>,
    actor: Option<&str>,
    detail: Option<&str>,
) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for user in recipients {
        if Some(user.as_str()) == actor || !seen.insert(user) {
            continue;
        }
        sqlx::query("INSERT INTO notifications(id,user_id,kind,project_id,item_id,actor_id,detail,created_at) SELECT ?,?,?,?,?,?,?,? WHERE EXISTS (SELECT 1 FROM members WHERE project_id=? AND user_id=?)")
            .bind(id())
            .bind(user)
            .bind(kind)
            .bind(project)
            .bind(item)
            .bind(actor)
            .bind(detail)
            .bind(now())
            .bind(project)
            .bind(user)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// The person who first published `item`.
pub(crate) async fn creator(
    tx: &mut Transaction<'_, Sqlite>,
    item: &str,
) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT author_id FROM revisions WHERE item_id=? AND version=1")
            .bind(item)
            .fetch_optional(&mut **tx)
            .await?,
    )
}

fn comment_json(r: &sqlx::sqlite::SqliteRow) -> serde_json::Value {
    serde_json::json!({
        "id": r.get::<String, _>("id"),
        "item_id": r.get::<String, _>("item_id"),
        "version": r.get::<i64, _>("version"),
        "author_id": r.get::<String, _>("author_id"),
        "author": r.get::<String, _>("author"),
        "username": r.get::<String, _>("username"),
        "body": r.get::<String, _>("body"),
        "created_at": r.get::<String, _>("created_at"),
        "edited_at": r.get::<Option<String>, _>("edited_at"),
        "via": r.get::<Option<String>, _>("via"),
    })
}
const SELECT: &str = "SELECT c.*,u.display_name AS author,u.username FROM comments c JOIN users u ON u.id=c.author_id";

pub async fn list(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>> {
    item_project(&s, &caller, &item, false).await?;
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE c.item_id=? ORDER BY c.created_at,c.rowid"
    )))
    .bind(&item)
    .fetch_all(&s.db)
    .await?;
    Ok(Json(rows.iter().map(comment_json).collect()))
}

#[derive(Deserialize)]
pub struct CommentInput {
    pub body: String,
}
fn validate(body: &str) -> Result<String> {
    let body = body.trim();
    if body.is_empty() || body.len() > COMMENT_LIMIT {
        return Err(Error::bad("Comments are 1 to 10,000 characters").code("invalid_length"));
    }
    Ok(body.to_string())
}
/// Anyone who can read a publication may comment, except read-only agent tokens.
pub async fn add(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(item): Path<String>,
    Json(input): Json<CommentInput>,
) -> Result<Json<serde_json::Value>> {
    if caller.scope == "read" {
        return Err(Error::forbidden());
    }
    let (project, head, trashed) = item_project(&s, &caller, &item, false).await?;
    if trashed {
        return Err(Error::conflict("Restore the item from the trash first").code("item_trashed"));
    }
    let body = validate(&input.body)?;
    let comment = id();
    let via = (caller.scope != "session").then_some(caller.label.as_str());
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO comments(id,item_id,version,author_id,body,created_at,via) VALUES (?,?,?,?,?,?,?)")
        .bind(&comment)
        .bind(&item)
        .bind(head)
        .bind(&caller.user)
        .bind(&body)
        .bind(now())
        .bind(via)
        .execute(&mut *tx)
        .await?;
    event_tx(&mut tx, &project, Some(&item), "commented", &caller).await?;
    // Mentioned members hear about it first; then whoever published or discussed the item.
    let mut mentioned = vec![];
    for name in mentions(&body) {
        if let Some(user) = sqlx::query_scalar::<_, String>("SELECT u.id FROM users u JOIN members m ON m.user_id=u.id AND m.project_id=? WHERE u.username=?")
            .bind(&project)
            .bind(&name)
            .fetch_optional(&mut *tx)
            .await?
        {
            mentioned.push(user);
        }
    }
    let excerpt: String = body.chars().take(140).collect();
    notify(
        &mut tx,
        &mentioned,
        "mention",
        &project,
        Some(&item),
        Some(&caller.user),
        Some(&excerpt),
    )
    .await?;
    let mut others: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT author_id FROM comments WHERE item_id=?")
            .bind(&item)
            .fetch_all(&mut *tx)
            .await?;
    others.extend(creator(&mut tx, &item).await?);
    others.retain(|u| !mentioned.contains(u));
    notify(
        &mut tx,
        &others,
        "comment",
        &project,
        Some(&item),
        Some(&caller.user),
        Some(&excerpt),
    )
    .await?;
    tx.commit().await?;
    let row = sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} WHERE c.id=?")))
        .bind(&comment)
        .fetch_one(&s.db)
        .await?;
    Ok(Json(comment_json(&row)))
}
async fn comment_row(
    s: &State,
    caller: &Caller,
    comment: &str,
) -> Result<(String, String, String)> {
    let r = sqlx::query("SELECT c.item_id,c.author_id,i.project_id FROM comments c JOIN items i ON i.id=c.item_id WHERE c.id=?")
        .bind(comment)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    let project: String = r.get("project_id");
    caller.role(s, &project, false).await?;
    Ok((r.get("item_id"), r.get("author_id"), project))
}
/// Authors edit their own comments.
pub async fn edit(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(comment): Path<String>,
    Json(input): Json<CommentInput>,
) -> Result<Json<serde_json::Value>> {
    if caller.scope == "read" {
        return Err(Error::forbidden());
    }
    let (_, author, _) = comment_row(&s, &caller, &comment).await?;
    if author != caller.user {
        return Err(Error::forbidden());
    }
    let body = validate(&input.body)?;
    sqlx::query("UPDATE comments SET body=?,edited_at=? WHERE id=?")
        .bind(&body)
        .bind(now())
        .bind(&comment)
        .execute(&s.db)
        .await?;
    let row = sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} WHERE c.id=?")))
        .bind(&comment)
        .fetch_one(&s.db)
        .await?;
    Ok(Json(comment_json(&row)))
}
/// Authors remove their comments; project owners can remove any.
pub async fn delete(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(comment): Path<String>,
) -> Result<StatusCode> {
    if caller.scope == "read" {
        return Err(Error::forbidden());
    }
    let (_, author, project) = comment_row(&s, &caller, &comment).await?;
    if author != caller.user && caller.role(&s, &project, true).await? != "owner" {
        return Err(Error::forbidden());
    }
    sqlx::query("DELETE FROM comments WHERE id=?")
        .bind(&comment)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
pub struct NotificationQuery {
    pub unread: Option<bool>,
}
/// `GET /api/v1/notifications`: the latest 50 and how many are unread. Names are current, so they
/// show only while the recipient can still see the project (it may have lost access, or the item
/// may have moved to another project); otherwise they are left out.
pub async fn notifications(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Query(q): Query<NotificationQuery>,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    let rows = sqlx::query(
        "SELECT n.*,a.display_name AS actor,\
         (SELECT p.name FROM projects p WHERE p.id=n.project_id AND (?3 OR EXISTS (SELECT 1 FROM members m WHERE m.project_id=p.id AND m.user_id=n.user_id))) AS project_name,\
         (SELECT r.title FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head WHERE i.id=n.item_id AND (?3 OR EXISTS (SELECT 1 FROM members m WHERE m.project_id=i.project_id AND m.user_id=n.user_id))) AS item_title \
         FROM notifications n LEFT JOIN users a ON a.id=n.actor_id WHERE n.user_id=?1 AND (?2 IS NOT 1 OR n.read_at IS NULL) ORDER BY n.created_at DESC LIMIT 50",
    )
        .bind(&caller.user)
        .bind(q.unread.unwrap_or(false))
        .bind(caller.sees_all())
        .fetch_all(&s.db)
        .await?;
    let unread: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications WHERE user_id=? AND read_at IS NULL",
    )
    .bind(&caller.user)
    .fetch_one(&s.db)
    .await?;
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<String, _>("id"),
                "kind": r.get::<String, _>("kind"),
                "project_id": r.get::<Option<String>, _>("project_id"),
                "project_name": r.get::<Option<String>, _>("project_name"),
                "item_id": r.get::<Option<String>, _>("item_id"),
                "item_title": r.get::<Option<String>, _>("item_title"),
                "actor": r.get::<Option<String>, _>("actor"),
                "detail": r.get::<Option<String>, _>("detail"),
                "created_at": r.get::<String, _>("created_at"),
                "read": r.get::<Option<String>, _>("read_at").is_some(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({"items": items, "unread": unread})))
}
#[derive(Deserialize)]
pub struct MarkRead {
    /// Notifications to mark; without it, all of them.
    pub ids: Option<Vec<String>>,
}
pub async fn mark_read(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Json(input): Json<MarkRead>,
) -> Result<StatusCode> {
    caller.human()?;
    match input.ids {
        None => {
            sqlx::query("UPDATE notifications SET read_at=? WHERE user_id=? AND read_at IS NULL")
                .bind(now())
                .bind(&caller.user)
                .execute(&s.db)
                .await?;
        }
        Some(ids) => {
            for id in ids.iter().take(200) {
                sqlx::query("UPDATE notifications SET read_at=? WHERE id=? AND user_id=? AND read_at IS NULL")
                    .bind(now())
                    .bind(id)
                    .bind(&caller.user)
                    .execute(&s.db)
                    .await?;
            }
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::mentions;
    #[test]
    fn finds_mentions() {
        assert_eq!(
            mentions("Thanks @ana_m and @bob-2, cc @ana_m."),
            ["ana_m", "bob-2"]
        );
        assert!(mentions("mail me at x@example.com or @ab").is_empty());
    }
}
