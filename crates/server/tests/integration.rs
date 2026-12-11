use reqwest::{Method, StatusCode};
use serde_json::json;
use std::sync::Arc;
use supersync_client::{Client, TransferControl};
use supersync_core::*;
use supersync_server::{Config, State, admin};
struct Fixture {
    _dir: tempfile::TempDir,
    state: State,
    url: String,
    client: Client,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let state = supersync_server::open(Config::new(dir.path().into()))
            .await
            .unwrap();
        admin::create_admin(&state, "alice", "a-long-test-password")
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = supersync_server::router(state.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let session = Client::new(&url, "")
            .unwrap()
            .login("alice".into(), "a-long-test-password".into())
            .await
            .unwrap();
        let client = Client::new(&url, session.token).unwrap();
        Self {
            _dir: dir,
            state,
            url,
            client,
            task,
        }
    }
    async fn project(&self) -> Project {
        self.client
            .call(
                Method::POST,
                "/projects",
                Some(&json!({"name":"Shared project"})),
            )
            .await
            .unwrap()
    }
    async fn other(&self) -> Client {
        let invite = admin::account_invite(&self.state).await.unwrap();
        let session:Session=Client::new(&self.url,"").unwrap().call(Method::POST,"/auth/accept",Some(&json!({"invite":invite,"username":"bob","password":"another-test-password","display_name":"Bob"}))).await.unwrap();
        Client::new(&self.url, session.token).unwrap()
    }
}
fn note(title: &str, body: &str) -> Publication {
    Publication {
        kind: "note".into(),
        title: title.into(),
        body: body.into(),
        tags: vec!["test".into()],
        upload_ids: vec![],
        base_version: None,
        origin: None,
    }
}
#[tokio::test]
async fn revisions_conflicts_restore_and_idempotency() {
    let f = Fixture::new().await;
    let p = f.project().await;
    let input = note("Decisions", "First version");
    let a = f.client.publish(&p.id, &input, "same-key").await.unwrap();
    let b = f.client.publish(&p.id, &input, "same-key").await.unwrap();
    assert_eq!(a.id, b.id);
    assert!(
        f.client
            .publish(&p.id, &note("Other", "Different"), "same-key")
            .await
            .is_err()
    );
    let mut changed = note("Decisions", "Second version");
    changed.base_version = Some(1);
    let updated = f.client.revise(&a.id, &changed).await.unwrap();
    assert_eq!(updated.version, 2);
    assert_eq!(f.client.revise(&a.id, &changed).await.unwrap().version, 2); // Retry after an ambiguous successful response.
    let mut stale = changed.clone();
    stale.body = "Conflicting version".into();
    let error = f.client.revise(&a.id, &stale).await.unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<supersync_client::RemoteError>()
            .unwrap()
            .status,
        409
    );
    assert_eq!(
        f.client.revision(&a.id, Some(1)).await.unwrap().body,
        "First version"
    );
    let restored: Published = f
        .client
        .call(
            Method::POST,
            &format!("/items/{}/restore", a.id),
            Some(&json!({"version":1,"base_version":2})),
        )
        .await
        .unwrap();
    assert_eq!(restored.version, 3);
    assert_eq!(
        f.client.revision(&a.id, None).await.unwrap().body,
        "First version"
    );
}
#[tokio::test]
async fn project_permissions_and_scoped_tokens() {
    let f = Fixture::new().await;
    let p = f.project().await;
    let bob = f.other().await;
    let item = f
        .client
        .publish(&p.id, &note("Private", "Confidential"), "private")
        .await
        .unwrap();
    assert!(bob.revision(&item.id, None).await.is_err());
    f.client
        .empty(
            Method::PUT,
            &format!("/projects/{}/members", p.id),
            Some(&json!({"username":"bob","role":"reader"})),
        )
        .await
        .unwrap();
    assert!(bob.revision(&item.id, None).await.is_ok());
    assert!(
        bob.publish(&p.id, &note("Not allowed", "Write"), "denied")
            .await
            .is_err()
    );
    let token: serde_json::Value = bob
        .call(
            Method::POST,
            "/tokens",
            Some(&json!({"project_id":p.id,"scope":"read","label":"Reader agent"})),
        )
        .await
        .unwrap();
    let agent = Client::new(&f.url, token["token"].as_str().unwrap()).unwrap();
    assert!(agent.revision(&item.id, None).await.is_ok());
    assert!(agent.publish(&p.id, &note("No", "No"), "no").await.is_err());
    f.client
        .empty(
            Method::DELETE,
            &format!(
                "/projects/{}/members/{}",
                p.id,
                bob.call::<serde_json::Value>(Method::GET, "/me", None)
                    .await
                    .unwrap()["id"]
                    .as_str()
                    .unwrap()
            ),
            None,
        )
        .await
        .unwrap();
    assert!(agent.revision(&item.id, None).await.is_err());
}
#[tokio::test]
async fn upload_download_range_integrity_and_catalog() {
    let f = Fixture::new().await;
    let p = f.project().await;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("image.bin");
    let payload = vec![42; CHUNK_SIZE + 193];
    tokio::fs::write(&source, &payload).await.unwrap();
    let upload = f
        .client
        .upload(
            &p.id,
            &source,
            &dir.path().join("checkpoint"),
            &TransferControl::default(),
        )
        .await
        .unwrap();
    let input = Publication {
        upload_ids: vec![upload],
        body: String::new(),
        kind: "file".into(),
        ..note("Image", "")
    };
    let item = f.client.publish(&p.id, &input, "image").await.unwrap();
    let catalog = f.client.items(&p.id, None).await.unwrap();
    assert_eq!(catalog.items[0].size, payload.len() as i64);
    assert_eq!(catalog.items.len(), 1);
    let revision = f.client.revision(&item.id, None).await.unwrap();
    let file = &revision.attachments[0];
    let out = dir.path().join("download.bin");
    f.client
        .download(&item.id, 1, file, &out, &TransferControl::default())
        .await
        .unwrap();
    assert_eq!(tokio::fs::read(&out).await.unwrap(), payload);
    let bob = f.other().await;
    assert!(
        bob.download(
            &item.id,
            1,
            file,
            &dir.path().join("stolen.bin"),
            &TransferControl::default()
        )
        .await
        .is_err()
    );
    let cancelled = TransferControl {
        paused: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        progress: None,
    };
    assert!(
        f.client
            .download(
                &item.id,
                1,
                file,
                &dir.path().join("paused.bin"),
                &cancelled
            )
            .await
            .is_err()
    );
    assert!(!dir.path().join("paused.bin").exists());
}
#[tokio::test]
async fn bad_upload_and_wrong_offset_are_rejected() {
    let f = Fixture::new().await;
    let p = f.project().await;
    let bad:UploadStatus=f.client.call(Method::POST,&format!("/projects/{}/uploads",p.id),Some(&json!({"name":"bad.bin","size":3,"sha256":"0".repeat(64),"media_type":"application/octet-stream"}))).await.unwrap();
    let token: serde_json::Value = f
        .client
        .call(
            Method::POST,
            "/tokens",
            Some(&json!({"project_id":p.id,"scope":"write","label":"Upload test"})),
        )
        .await
        .unwrap();
    let http = reqwest::Client::new();
    let auth = token["token"].as_str().unwrap();
    let response = http
        .patch(format!("{}/api/v1/uploads/{}", f.url, bad.id))
        .bearer_auth(auth)
        .header("Upload-Offset", "1")
        .body("abc")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let response = http
        .patch(format!("{}/api/v1/uploads/{}", f.url, bad.id))
        .bearer_auth(auth)
        .header("Upload-Offset", "0")
        .body("abc")
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    assert!(
        f.client
            .call::<UploadStatus>(Method::POST, &format!("/uploads/{}/finish", bad.id), None)
            .await
            .is_err()
    );
    assert!(
        f.client
            .publish(
                &p.id,
                &Publication {
                    kind: "file".into(),
                    upload_ids: vec![bad.id],
                    body: String::new(),
                    ..note("Bad", "")
                },
                "bad"
            )
            .await
            .is_err()
    );
}
#[tokio::test]
async fn snapshot_restore_and_trash() {
    let f = Fixture::new().await;
    let p = f.project().await;
    let item = f
        .client
        .publish(&p.id, &note("Keep", "Retained"), "keep")
        .await
        .unwrap();
    f.client
        .empty(Method::DELETE, &format!("/items/{}", item.id), None)
        .await
        .unwrap();
    assert!(f.client.items(&p.id, None).await.unwrap().items.is_empty());
    f.client
        .empty(Method::POST, &format!("/items/{}/untrash", item.id), None)
        .await
        .unwrap();
    let destination = tempfile::tempdir().unwrap();
    admin::snapshot(&f.state, destination.path()).await.unwrap();
    let restored = supersync_server::open(Config::new(destination.path().into()))
        .await
        .unwrap();
    let body: String = sqlx::query_scalar("SELECT body FROM revisions WHERE item_id=?")
        .bind(item.id)
        .fetch_one(&restored.db)
        .await
        .unwrap();
    assert_eq!(body, "Retained");
}

#[tokio::test]
async fn paused_upload_resumes_and_partial_download_verifies() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let f = Fixture::new().await;
    let project = f.project().await;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("resume.bin");
    let payload = vec![93; CHUNK_SIZE + 211];
    tokio::fs::write(&source, &payload).await.unwrap();
    let pause = Arc::new(AtomicBool::new(false));
    let flag = pause.clone();
    let control = TransferControl {
        paused: pause,
        progress: Some(Arc::new(move |offset, _| {
            if offset > 0 {
                flag.store(true, Ordering::Relaxed);
            }
        })),
    };
    let checkpoint = dir.path().join("resume-checkpoint");
    assert!(
        f.client
            .upload(&project.id, &source, &checkpoint, &control)
            .await
            .is_err()
    );
    let state: serde_json::Value =
        serde_json::from_slice(&tokio::fs::read(&checkpoint).await.unwrap()).unwrap();
    let upload_id = state["id"].as_str().unwrap();
    assert_eq!(
        f.client.upload_status(upload_id).await.unwrap().offset,
        CHUNK_SIZE as u64
    );
    let resumed = f
        .client
        .upload(
            &project.id,
            &source,
            &checkpoint,
            &TransferControl::default(),
        )
        .await
        .unwrap();
    assert_eq!(resumed, upload_id);
    let item = f
        .client
        .publish(
            &project.id,
            &Publication {
                kind: "file".into(),
                title: "Resumed".into(),
                body: String::new(),
                tags: vec![],
                upload_ids: vec![resumed],
                base_version: None,
                origin: None,
            },
            "resumed",
        )
        .await
        .unwrap();
    let revision = f.client.revision(&item.id, None).await.unwrap();
    let attachment = &revision.attachments[0];
    let out = dir.path().join("received.bin");
    let partial = supersync_client::partial_path(&out);
    tokio::fs::write(&partial, &payload[..137]).await.unwrap();
    tokio::fs::write(
        partial.with_extension("supersync-part.json"),
        format!("{}:{}:1:{}", f.url, item.id, attachment.sha256),
    )
    .await
    .unwrap();
    f.client
        .download(&item.id, 1, attachment, &out, &TransferControl::default())
        .await
        .unwrap();
    assert_eq!(tokio::fs::read(out).await.unwrap(), payload);
    let snapshot = dir.path().join("snapshot");
    admin::snapshot(&f.state, &snapshot).await.unwrap();
    assert_eq!(
        tokio::fs::read(
            snapshot
                .join("blobs")
                .join(&project.id)
                .join(&attachment.sha256)
        )
        .await
        .unwrap(),
        payload
    );
}

#[tokio::test]
async fn activity_pages_newest_first() {
    let f = Fixture::new().await;
    let p = f.project().await;
    for i in 0..3 {
        f.client
            .publish(&p.id, &note(&format!("Note {i}"), "Body"), &format!("k{i}"))
            .await
            .unwrap();
    }
    let path = format!("/projects/{}/events", p.id);
    let oldest: Page<Activity> = f
        .client
        .call(Method::GET, &format!("{path}?limit=100"), None)
        .await
        .unwrap();
    let newest: Page<Activity> = f
        .client
        .call(Method::GET, &format!("{path}?order=desc&limit=2"), None)
        .await
        .unwrap();
    let last = oldest.items.last().unwrap().seq;
    assert_eq!(newest.items[0].seq, last);
    assert!(newest.items[0].seq > newest.items[1].seq);
    let cursor = newest.next_cursor.expect("more pages");
    let rest: Page<Activity> = f
        .client
        .call(
            Method::GET,
            &format!("{path}?order=desc&limit=100&cursor={cursor}"),
            None,
        )
        .await
        .unwrap();
    assert_eq!(rest.items.len() + 2, oldest.items.len());
    assert!(rest.items.iter().all(|e| e.seq < cursor));
}

#[tokio::test]
async fn cleanup_survives_an_interrupted_drop_and_purges_expired_secrets() {
    let f = Fixture::new().await;
    let p = f.project().await;
    let user: String = sqlx::query_scalar("SELECT id FROM users WHERE username='alice'")
        .fetch_one(&f.state.db)
        .await
        .unwrap();
    // An agent drop cut off mid-stream leaves an upload without a hash.
    sqlx::query("INSERT INTO uploads(id,project_id,user_id,name,size,sha256,media_type,last_active) VALUES ('stale',?,?,'big.bin',10,'','application/octet-stream',0)")
        .bind(&p.id)
        .bind(&user)
        .execute(&f.state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO tokens(hash,user_id,scope,label,expires_at,created_at) VALUES ('expired',?,'read','old',1,'2020-01-01')")
        .bind(&user)
        .execute(&f.state.db)
        .await
        .unwrap();
    // The project's blob folder exists once anything was uploaded; an empty hash used to point at it.
    std::fs::create_dir_all(f.state.config.data_dir.join("blobs").join(&p.id)).unwrap();
    assert_eq!(admin::cleanup(&f.state).await.unwrap(), 1);
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM uploads WHERE id='stale')+(SELECT count(*) FROM tokens WHERE hash='expired')",
    )
    .fetch_one(&f.state.db)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// Uploads `payload` and publishes it in `project`; returns the publication and the file's hash.
async fn publish_file(f: &Fixture, project: &str, payload: &[u8]) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("file.bin");
    tokio::fs::write(&source, payload).await.unwrap();
    let upload = f
        .client
        .upload(
            project,
            &source,
            &dir.path().join("checkpoint"),
            &TransferControl::default(),
        )
        .await
        .unwrap();
    let input = Publication {
        upload_ids: vec![upload],
        kind: "file".into(),
        ..note("File", "")
    };
    let key = uuid::Uuid::new_v4().to_string();
    let item = f.client.publish(project, &input, &key).await.unwrap();
    let revision = f.client.revision(&item.id, None).await.unwrap();
    (item.id, revision.attachments[0].sha256.clone())
}

#[tokio::test]
async fn snapshot_links_blobs_and_survives_a_missing_file() {
    use std::os::unix::fs::MetadataExt;
    let f = Fixture::new().await;
    let kept = f.project().await;
    let gone = f.project().await;
    let (_, sha) = publish_file(&f, &kept.id, b"kept file").await;
    let (_, lost) = publish_file(&f, &gone.id, b"lost file").await;
    let data = &f.state.config.data_dir;
    // A file that vanished between the database copy and the links (e.g. a deleted project).
    tokio::fs::remove_file(data.join("blobs").join(&gone.id).join(&lost))
        .await
        .unwrap();
    let out = data.join(".snapshot");
    admin::snapshot(&f.state, &out).await.unwrap();
    let source = data.join("blobs").join(&kept.id).join(&sha);
    let copy = out.join("blobs").join(&kept.id).join(&sha);
    assert_eq!(
        std::fs::metadata(&source).unwrap().ino(),
        std::fs::metadata(&copy).unwrap().ino(),
        "inside the data volume blobs are hard links, not copies"
    );
    assert!(!out.join("blobs").join(&gone.id).join(&lost).exists());
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["missing_files"], 1);
    // Elsewhere (another file system in production) the same snapshot is a copy.
    let elsewhere = tempfile::tempdir().unwrap();
    admin::snapshot(&f.state, elsewhere.path()).await.unwrap();
    assert_eq!(
        std::fs::read(elsewhere.path().join("blobs").join(&kept.id).join(&sha)).unwrap(),
        b"kept file"
    );
}

#[tokio::test]
async fn moving_a_publication_frees_the_old_project_storage() {
    let f = Fixture::new().await;
    let from = f.project().await;
    let to = f.project().await;
    let (item, sha) = publish_file(&f, &from.id, b"moving file").await;
    // The same file in another publication of the old project stays there.
    let (_, shared) = publish_file(&f, &from.id, b"shared file").await;
    let other = {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("shared.bin");
        tokio::fs::write(&source, b"shared file").await.unwrap();
        f.client
            .upload(
                &from.id,
                &source,
                &dir.path().join("checkpoint"),
                &TransferControl::default(),
            )
            .await
            .unwrap()
    };
    let attach = Publication {
        upload_ids: vec![other],
        kind: "file".into(),
        ..note("With shared", "")
    };
    let with_shared = f.client.publish(&from.id, &attach, "both").await.unwrap();
    let _: serde_json::Value = f
        .client
        .call(
            Method::POST,
            &format!("/items/{}/move", with_shared.id),
            Some(&json!({"project": to.id})),
        )
        .await
        .unwrap();
    let _: serde_json::Value = f
        .client
        .call(
            Method::POST,
            &format!("/items/{item}/move"),
            Some(&json!({"project": to.id})),
        )
        .await
        .unwrap();
    let usage = |project: String| {
        let client = &f.client;
        async move {
            let body: serde_json::Value = client
                .call(Method::GET, &format!("/projects/{project}/usage"), None)
                .await
                .unwrap();
            body["used_bytes"].as_i64().unwrap()
        }
    };
    // Only the publication still in the old project counts there, and nothing is counted twice.
    assert_eq!(usage(from.id.clone()).await, b"shared file".len() as i64);
    assert_eq!(
        usage(to.id.clone()).await,
        (b"moving file".len() + b"shared file".len()) as i64
    );
    let data = &f.state.config.data_dir;
    assert!(!data.join("blobs").join(&from.id).join(&sha).exists());
    assert!(data.join("blobs").join(&from.id).join(&shared).exists());
    assert!(data.join("blobs").join(&to.id).join(&sha).exists());
    assert!(data.join("blobs").join(&to.id).join(&shared).exists());
}

#[tokio::test]
async fn migrations_keep_a_copy_and_maintenance_never_migrates() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_path_buf();
    let state = supersync_server::open(Config::new(data.clone()))
        .await
        .unwrap();
    // Undo the latest migration so it is pending again.
    for sql in [
        "DROP TRIGGER uploads_used_insert",
        "DROP TRIGGER uploads_used_delete",
        "DROP TRIGGER uploads_used_size",
        "DROP TABLE storage_used",
        "DROP INDEX uploads_pending",
        "DELETE FROM _sqlx_migrations WHERE version=14",
    ] {
        sqlx::query(sql).execute(&state.db).await.unwrap();
    }
    state.db.close().await;
    drop(state);
    let error = supersync_server::open_existing(Config::new(data.clone()))
        .await
        .err()
        .expect("a schema behind the binary is refused")
        .to_string();
    assert!(error.contains("does not match"), "{error}");
    {
        let db = sqlx::SqlitePool::connect(&format!(
            "sqlite://{}",
            data.join("supersync.sqlite").display()
        ))
        .await
        .unwrap();
        let applied: i64 =
            sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE version=14")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(applied, 0, "maintenance commands leave the schema alone");
        db.close().await;
    }
    for old in 1..=3 {
        std::fs::write(data.join(format!("pre-migrate-{old}.sqlite")), b"old").unwrap();
    }
    let state = supersync_server::open(Config::new(data.clone()))
        .await
        .unwrap();
    let copy = data.join("pre-migrate-13.sqlite");
    let before = sqlx::SqlitePool::connect(&format!("sqlite://{}", copy.display()))
        .await
        .unwrap();
    let latest: i64 = sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(&before)
        .await
        .unwrap();
    assert_eq!(latest, 13, "the copy is the database from before migrating");
    before.close().await;
    let mut kept: Vec<String> = std::fs::read_dir(&data)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("pre-migrate-"))
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        [
            "pre-migrate-13.sqlite",
            "pre-migrate-2.sqlite",
            "pre-migrate-3.sqlite"
        ]
    );
    // Up to date again: maintenance opens it, and a schema from a newer binary is refused.
    supersync_server::open_existing(Config::new(data.clone()))
        .await
        .unwrap();
    sqlx::query("INSERT INTO _sqlx_migrations(version,description,success,checksum,execution_time) VALUES (99999,'future',1,x'00',0)")
        .execute(&state.db)
        .await
        .unwrap();
    assert!(
        supersync_server::open_existing(Config::new(data.clone()))
            .await
            .is_err()
    );
    assert!(
        supersync_server::open_existing(Config::new(dir.path().join("empty")))
            .await
            .is_err(),
        "no database is not created by a maintenance command"
    );
}
