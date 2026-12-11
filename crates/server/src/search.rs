//! Full-text search (SQLite FTS5) over each publication's current version: title, text, tags and
//! file names, ranked with title and tag matches first.
use super::auth::Caller;
use super::*;
use axum::extract::{Query, State as ExtractState};
use sqlx::{Row, Sqlite, Transaction};

/// Refreshes the search row of `item` from its current version. Runs inside the transaction that
/// changed the item, so search never sees a half-written version. A row's rowid is its item's
/// `seq`, so replacing it is a rowid lookup rather than a scan of the whole index.
pub(crate) async fn index(tx: &mut Transaction<'_, Sqlite>, item: &str) -> Result<()> {
    sqlx::query("DELETE FROM search WHERE rowid=(SELECT seq FROM items WHERE id=?)")
        .bind(item)
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO search(rowid,item_id,project_id,title,body,tags,files) SELECT i.seq,i.id,i.project_id,r.title,r.body,r.tags,COALESCE((SELECT group_concat(up.name,' ') FROM attachments a JOIN uploads up ON up.id=a.upload_id WHERE a.item_id=i.id AND a.version=i.head),'') FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head WHERE i.id=?")
        .bind(item)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// What people type, as an FTS5 query: every word must match (as a prefix) and no operator
/// syntax gets through. `None` when nothing searchable is left.
pub(crate) fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[derive(Deserialize, Default)]
pub struct SearchQuery {
    pub q: String,
    pub project: Option<String>,
    pub kind: Option<String>,
    pub tag: Option<String>,
    pub author: Option<String>,
    /// Versions saved on or after this date (`2026-10-01`).
    pub from: Option<String>,
    /// Versions saved before this date.
    pub to: Option<String>,
    pub cursor: Option<i64>,
    pub limit: Option<i64>,
}

/// `GET /api/v1/search`: publications across every project the caller can read, best first.
/// Matched words in `snippet` and `title_marked` sit between the characters U+0001 and U+0002,
/// which clients turn into highlights.
pub async fn search(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Query(f): Query<SearchQuery>,
) -> Result<Json<serde_json::Value>> {
    let Some(query) = fts_query(&f.q) else {
        return Ok(Json(serde_json::json!({"items": [], "next_cursor": null})));
    };
    // A token limited to one project searches only that project.
    let project = match (&caller.project, &f.project) {
        (Some(only), Some(asked)) if only != asked => return Err(Error::forbidden()),
        (Some(only), _) => Some(only.clone()),
        (None, asked) => asked.clone(),
    };
    let limit = f.limit.unwrap_or(20).clamp(1, 50);
    let offset = f.cursor.unwrap_or(0).max(0);
    let rows = sqlx::query(
        "SELECT i.id,i.project_id,p.name AS project_name,i.kind,i.head,r.title,r.tags,r.created_at,u.display_name AS author,\
         snippet(search,3,char(1),char(2),'…',14) AS snippet,highlight(search,2,char(1),char(2)) AS title_marked \
         FROM search JOIN items i ON i.seq=search.rowid JOIN revisions r ON r.item_id=i.id AND r.version=i.head \
         JOIN users u ON u.id=r.author_id JOIN projects p ON p.id=i.project_id JOIN members m ON m.project_id=i.project_id AND m.user_id=? \
         WHERE search MATCH ? AND i.trashed=0 AND (? IS NULL OR i.project_id=?) AND (? IS NULL OR i.kind=?) AND (? IS NULL OR u.username=?) \
         AND (? IS NULL OR EXISTS (SELECT 1 FROM json_each(r.tags) WHERE value=?)) AND (? IS NULL OR r.created_at>=?) AND (? IS NULL OR r.created_at<?) \
         ORDER BY bm25(search,0,0,10.0,1.0,5.0,3.0) LIMIT ? OFFSET ?",
    )
    .bind(&caller.user)
    .bind(&query)
    .bind(&project)
    .bind(&project)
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
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(&s.db)
    .await?;
    let next = (rows.len() > limit as usize).then_some(offset + limit);
    let items: Vec<serde_json::Value> = rows
        .iter()
        .take(limit as usize)
        .map(|r| {
            Ok(serde_json::json!({
                "id": r.get::<String, _>("id"),
                "project_id": r.get::<String, _>("project_id"),
                "project_name": r.get::<String, _>("project_name"),
                "kind": r.get::<String, _>("kind"),
                "version": r.get::<i64, _>("head"),
                "title": r.get::<String, _>("title"),
                "title_marked": r.get::<String, _>("title_marked"),
                "snippet": r.get::<String, _>("snippet"),
                "tags": serde_json::from_str::<Vec<String>>(&r.get::<String, _>("tags"))?,
                "author": r.get::<String, _>("author"),
                "updated_at": r.get::<String, _>("created_at"),
            }))
        })
        .collect::<Result<_>>()?;
    Ok(Json(
        serde_json::json!({"items": items, "next_cursor": next}),
    ))
}

#[cfg(test)]
mod tests {
    use super::fts_query;
    #[test]
    fn queries_are_words_only() {
        assert_eq!(
            fts_query("hero banner"),
            Some("\"hero\"* \"banner\"*".into())
        );
        assert_eq!(
            fts_query("NEAR(a b) OR \"x\" -y*"),
            Some("\"NEAR\"* \"a\"* \"b\"* \"OR\"* \"x\"* \"y\"*".into())
        );
        assert_eq!(fts_query("año ñandú"), Some("\"año\"* \"ñandú\"*".into()));
        assert_eq!(fts_query(" -- ** "), None);
    }
}
