//! Databases written by earlier versions: migrations upgrade them in place.
use serde_json::Value;
use std::borrow::Cow;
use supersync_server::Config;

#[tokio::test]
async fn search_and_storage_totals_survive_the_0014_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(data.join("supersync.sqlite"))
        .create_if_missing(true);
    let db = sqlx::SqlitePool::connect_with(options).await.unwrap();
    let mut before = sqlx::migrate!("./migrations");
    before.migrations = Cow::Owned(
        before
            .migrations
            .iter()
            .filter(|m| m.version < 14)
            .cloned()
            .collect(),
    );
    before.run(&db).await.unwrap();
    // What the previous version wrote: search rows took whatever rowid FTS5 gave them, and a
    // purged publication left a gap in the item sequence.
    for sql in [
        "INSERT INTO users(id,username,display_name,password_hash,created_at) VALUES ('u','olga','Olga','x','2026-01-01T00:00:00+00:00')",
        "INSERT INTO projects(id,name,created_at) VALUES ('p','Old','2026-01-01T00:00:00+00:00')",
        "INSERT INTO members(project_id,user_id,role) VALUES ('p','u','owner')",
        "INSERT INTO tokens(hash,user_id,scope,label,expires_at,created_at) VALUES ('{token}','u','session','Session',9999999999,'2026-01-01T00:00:00+00:00')",
        "INSERT INTO items(id,project_id,kind,head) VALUES ('gone','p','note',1),('a','p','note',2),('b','p','file',1)",
        "DELETE FROM items WHERE id='gone'",
        "INSERT INTO revisions(item_id,version,title,body,tags,author_id,created_at) VALUES
           ('a',1,'Plan','old words','[]','u','2026-01-01T00:00:00+00:00'),
           ('a',2,'Plan','current alpha words','[]','u','2026-01-02T00:00:00+00:00'),
           ('b',1,'Footage','','[\"video\"]','u','2026-01-01T00:00:00+00:00')",
        "INSERT INTO uploads(id,project_id,user_id,name,size,sha256,media_type,complete,last_active) VALUES
           ('f','p','u','beach.mp4',700,'h','video/mp4',1,0),('w','p','u','half.bin',300,'','application/octet-stream',0,0)",
        "INSERT INTO attachments(id,item_id,version,upload_id) VALUES ('x','b',1,'f')",
        "INSERT INTO search(item_id,project_id,title,body,tags,files) VALUES
           ('b','p','Footage','','[\"video\"]','beach.mp4'),('a','p','Plan','current alpha words','[]','')",
    ] {
        let sql = sql.replace("{token}", &supersync_server::hash("old-token"));
        sqlx::query(&sql).execute(&db).await.unwrap();
    }
    db.close().await;

    let state = supersync_server::open(Config::new(data)).await.unwrap();
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT s.rowid,s.item_id FROM search s ORDER BY s.rowid")
            .fetch_all(&state.db)
            .await
            .unwrap();
    let seqs: Vec<(i64, String)> = sqlx::query_as("SELECT seq,id FROM items ORDER BY seq")
        .fetch_all(&state.db)
        .await
        .unwrap();
    assert_eq!(rows, seqs, "each search row is keyed by its item's seq");
    let used: i64 = sqlx::query_scalar("SELECT bytes FROM storage_used")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(used, 1000);

    // Old publications are still found, by text and by file name.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = supersync_server::router(state.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let http = reqwest::Client::new();
    for (q, id) in [("alpha", "a"), ("beach", "b")] {
        let found: Value = http
            .get(format!("{url}/api/v1/search?q={q}"))
            .bearer_auth("old-token")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(found["items"].as_array().unwrap().len(), 1, "{found}");
        assert_eq!(found["items"][0]["id"], id);
    }
    task.abort();
}
