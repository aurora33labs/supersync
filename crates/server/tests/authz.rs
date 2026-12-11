//! Who may do what: every role and token kind against the routes that guard content, plus the
//! destructive paths (purge, garbage collection, expired tickets, snapshots with files).
mod common;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};
use supersync_server::{Config, admin};

#[tokio::test]
async fn roles_and_tokens_matrix() {
    let s = server().await;
    let owner = s.account("olga").await;
    let editor = s.account("eddie").await;
    let reader = s.account("rita").await;
    let stranger = s.account("sam").await;
    let p = s
        .ok("POST", "/projects", &owner, json!({"name":"Shared"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let q = s
        .ok("POST", "/projects", &owner, json!({"name":"Other"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Owners add anyone with an account; unknown names are refused.
    let (status, _) = s
        .call(
            "PUT",
            &format!("/projects/{p}/members"),
            &owner,
            json!({"username":"nobody-here","role":"editor"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    s.join(&owner, &p, &editor, "editor").await;
    s.join(&owner, &p, &reader, "reader").await;
    // Ed can be added to the other one directly.
    s.ok(
        "PUT",
        &format!("/projects/{q}/members"),
        &owner,
        json!({"username":"eddie","role":"reader"}),
    )
    .await;

    let item = s
        .ok(
            "POST",
            &format!("/projects/{p}/items"),
            &owner,
            note("Plan"),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let editor_write = s.token(&editor, Some(&p), "write").await;
    let editor_read = s.token(&editor, Some(&p), "read").await;
    let editor_other = s.token(&editor, Some(&q), "read").await;
    let owner_pat = s.token(&owner, None, "write").await;
    // A reader may hold a read token but never a write one.
    let (status, _) = s
        .call(
            "POST",
            "/tokens",
            &reader,
            json!({"project_id":p,"scope":"write","label":"x"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    struct Case<'a> {
        who: &'a str,
        token: &'a str,
        read: bool,
        write: bool,
        manage: bool,
    }
    let cases = [
        Case {
            who: "owner",
            token: &owner,
            read: true,
            write: true,
            manage: true,
        },
        Case {
            who: "editor",
            token: &editor,
            read: true,
            write: true,
            manage: false,
        },
        Case {
            who: "reader",
            token: &reader,
            read: true,
            write: false,
            manage: false,
        },
        Case {
            who: "stranger",
            token: &stranger,
            read: false,
            write: false,
            manage: false,
        },
        Case {
            who: "editor write token",
            token: &editor_write,
            read: true,
            write: true,
            manage: false,
        },
        Case {
            who: "editor read token",
            token: &editor_read,
            read: true,
            write: false,
            manage: false,
        },
        Case {
            who: "token for another project",
            token: &editor_other,
            read: false,
            write: false,
            manage: false,
        },
        // Agent tokens never manage members or settings, even the owner's.
        Case {
            who: "owner's token",
            token: &owner_pat,
            read: true,
            write: true,
            manage: false,
        },
    ];
    for c in cases {
        let expect = |allowed: bool| if allowed { "allowed" } else { "refused" };
        let (status, _) = s
            .call("GET", &format!("/projects/{p}/items"), c.token, Value::Null)
            .await;
        assert_eq!(status.is_success(), c.read, "{} list: {status}", c.who);
        let (status, _) = s
            .call("GET", &format!("/items/{item}"), c.token, Value::Null)
            .await;
        assert_eq!(status.is_success(), c.read, "{} read item: {status}", c.who);
        let (status, _) = s
            .call(
                "GET",
                &format!("/projects/{p}/events"),
                c.token,
                Value::Null,
            )
            .await;
        assert_eq!(status.is_success(), c.read, "{} activity: {status}", c.who);
        let (status, body) = s
            .call(
                "POST",
                &format!("/projects/{p}/items"),
                c.token,
                note(c.who),
            )
            .await;
        assert_eq!(
            status.is_success(),
            c.write,
            "{} publish should be {}: {status} {body}",
            c.who,
            expect(c.write)
        );
        let (status, _) = s
            .call(
                "POST",
                &format!("/projects/{p}/uploads"),
                c.token,
                json!({"name":"a.txt","size":1,"sha256":"","media_type":"text/plain"}),
            )
            .await;
        assert_eq!(status.is_success(), c.write, "{} upload: {status}", c.who);
        let (status, _) = s
            .call(
                "PATCH",
                &format!("/projects/{p}"),
                c.token,
                json!({"name":"Renamed"}),
            )
            .await;
        assert_eq!(status.is_success(), c.manage, "{} rename: {status}", c.who);
        let (status, _) = s
            .call(
                "POST",
                &format!("/projects/{p}/invites"),
                c.token,
                json!({"role":"reader"}),
            )
            .await;
        assert_eq!(status.is_success(), c.manage, "{} invite: {status}", c.who);
        let (status, _) = s.call("GET", "/admin/users", c.token, Value::Null).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{} admin", c.who);
    }
    // Purging is for owners only, and only from the trash.
    let (status, _) = s
        .call("POST", &format!("/items/{item}/purge"), &owner, Value::Null)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    s.ok("DELETE", &format!("/items/{item}"), &editor, Value::Null)
        .await;
    let (status, _) = s
        .call(
            "POST",
            &format!("/items/{item}/purge"),
            &editor,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = s
        .call(
            "POST",
            &format!("/items/{item}/purge"),
            &owner_pat,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    s.ok("POST", &format!("/items/{item}/purge"), &owner, Value::Null)
        .await;
    let (status, _) = s
        .call("GET", &format!("/items/{item}"), &owner, Value::Null)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A password change ends other sessions and, by default, agent tokens.
    let second = s.login("eddie").await;
    s.ok(
        "POST",
        "/me/password",
        &editor,
        json!({"current":"a-long-test-password","new":"another-long-password"}),
    )
    .await;
    for gone in [&second, &editor_write, &editor_read] {
        let (status, _) = s.call("GET", "/me", gone, Value::Null).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = s.call("GET", "/me", &editor, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
}

/// Upload a small file through the chunked API and return its upload id.
async fn upload(s: &Server, token: &str, project: &str, bytes: &'static [u8]) -> String {
    let created = s
        .ok(
            "POST",
            &format!("/projects/{project}/uploads"),
            token,
            json!({"name":"data.bin","size":bytes.len(),"sha256":"","media_type":"application/octet-stream"}),
        )
        .await;
    let id = created["id"].as_str().unwrap().to_string();
    let r = s
        .http
        .patch(format!("{}/api/v1/uploads/{id}", s.url))
        .bearer_auth(token)
        .header("upload-offset", "0")
        .body(bytes)
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    let sha = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(bytes))
    };
    // A wrong hash is refused; the right one finishes.
    let (status, _) = s
        .call(
            "POST",
            &format!("/uploads/{id}/finish"),
            token,
            json!({"sha256":"0".repeat(64)}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    s.ok(
        "POST",
        &format!("/uploads/{id}/finish"),
        token,
        json!({"sha256":sha}),
    )
    .await;
    id
}

#[tokio::test]
async fn purge_then_cleanup_removes_the_file_and_snapshots_keep_files() {
    let s = server().await;
    let root = s.login("root").await;
    let p = s
        .ok("POST", "/projects", &root, json!({"name":"Files"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let kept_upload = upload(&s, &root, &p, b"kept forever").await;
    let gone_upload = upload(&s, &root, &p, b"purged soon").await;
    let mut file = note("Kept");
    file["upload_ids"] = json!([kept_upload]);
    s.ok("POST", &format!("/projects/{p}/items"), &root, file)
        .await;
    let mut file = note("Gone");
    file["upload_ids"] = json!([gone_upload]);
    let gone = s
        .ok("POST", &format!("/projects/{p}/items"), &root, file)
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let blob = |bytes: &[u8]| {
        use sha2::Digest;
        s.state
            .config
            .data_dir
            .join("blobs")
            .join(&p)
            .join(hex::encode(sha2::Sha256::digest(bytes)))
    };
    assert!(blob(b"purged soon").exists());
    s.ok("DELETE", &format!("/items/{gone}"), &root, Value::Null)
        .await;
    s.ok("POST", &format!("/items/{gone}/purge"), &root, Value::Null)
        .await;
    // Files of purged items go with the next cleanup once they have sat unused for a week.
    sqlx::query("UPDATE uploads SET last_active=0 WHERE id=?")
        .bind(&gone_upload)
        .execute(&s.state.db)
        .await
        .unwrap();
    admin::cleanup(&s.state).await.unwrap();
    assert!(!blob(b"purged soon").exists());
    assert!(blob(b"kept forever").exists());

    // Snapshots carry the files their publications use, byte for byte.
    let out = tempfile::tempdir().unwrap();
    admin::snapshot(&s.state, out.path()).await.unwrap();
    let copy = {
        use sha2::Digest;
        out.path()
            .join("blobs")
            .join(&p)
            .join(hex::encode(sha2::Sha256::digest(b"kept forever")))
    };
    assert_eq!(std::fs::read(copy).unwrap(), b"kept forever");
    let restored = supersync_server::open(Config::new(out.path().into()))
        .await
        .unwrap();
    let titles: Vec<String> = sqlx::query_scalar("SELECT title FROM revisions")
        .fetch_all(&restored.db)
        .await
        .unwrap();
    assert_eq!(titles, ["Kept"]);
}

#[tokio::test]
async fn cancelled_uploads_free_their_space_and_pending_bytes_are_capped() {
    let mut config = Config::new(tempfile::tempdir().unwrap().keep());
    config.max_file_size = 100;
    let dir = tempfile::tempdir().unwrap();
    config.data_dir = dir.path().join("data");
    let state = supersync_server::open(config).await.unwrap();
    admin::create_admin(&state, "root", "a-long-test-password")
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = supersync_server::router(state.clone());
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let s = Server {
        _dir: dir,
        state,
        url,
        http: reqwest::Client::new(),
        task,
    };
    let root = s.login("root").await;
    let p = s
        .ok("POST", "/projects", &root, json!({"name":"Quota"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let start = |size: u64| {
        let s = &s;
        let root = root.clone();
        let p = p.clone();
        async move {
            s.call(
                "POST",
                &format!("/projects/{p}/uploads"),
                &root,
                json!({"name":"big.bin","size":size,"sha256":"","media_type":"application/octet-stream"}),
            )
            .await
        }
    };
    // Four files' worth of unfinished uploads is the most one person can hold.
    let mut ids = vec![];
    for _ in 0..4 {
        let (status, body) = start(100).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        ids.push(body["id"].as_str().unwrap().to_string());
    }
    let (status, body) = start(1).await;
    assert_eq!(status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(body["code"], "too_many_pending");
    s.ok(
        "DELETE",
        &format!("/uploads/{}", ids[0]),
        &root,
        Value::Null,
    )
    .await;
    let (status, _) = start(1).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = s
        .call("GET", &format!("/uploads/{}", ids[0]), &root, Value::Null)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_storage_budget_counts_every_reserved_byte() {
    let s = server_with(|c| {
        c.storage_budget = 1000;
        c.disk_reserve = 0;
    })
    .await;
    let root = s.login("root").await;
    let olga = s.account("olga").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Budget"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let start = |size: u64| {
        let (s, olga, p) = (&s, &olga, &p);
        async move {
            s.call(
                "POST",
                &format!("/projects/{p}/uploads"),
                olga,
                json!({"name":"big.bin","size":size,"sha256":"","media_type":"application/octet-stream"}),
            )
            .await
        }
    };
    // The running total always matches the uploads table.
    let check = || async {
        let (total, sum): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT bytes FROM storage_used),(SELECT COALESCE(sum(size),0) FROM uploads)",
        )
        .fetch_one(&s.state.db)
        .await
        .unwrap();
        assert_eq!(total, sum);
        total
    };
    let finished = upload(&s, &olga, &p, b"twelve bytes").await;
    let (status, body) = start(900).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let pending = body["id"].as_str().unwrap().to_string();
    assert_eq!(check().await, 912);
    let (status, body) = start(100).await;
    assert_eq!(status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(body["code"], "storage_full");
    // Cancelling frees the space at once.
    s.ok("DELETE", &format!("/uploads/{pending}"), &olga, Value::Null)
        .await;
    assert_eq!(check().await, 12);
    let (status, body) = start(100).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    sqlx::query("UPDATE uploads SET size=size+8 WHERE id=?")
        .bind(&finished)
        .execute(&s.state.db)
        .await
        .unwrap();
    assert_eq!(check().await, 120);
    let status = s.ok("GET", "/admin/status", &root, Value::Null).await;
    assert_eq!(status["reserved_bytes"], 120);
    // Deleting the project releases everything it held.
    s.ok("DELETE", &format!("/projects/{p}"), &olga, Value::Null)
        .await;
    assert_eq!(check().await, 0);
}

#[tokio::test]
async fn project_and_account_lifecycle() {
    let s = server().await;
    let root = s.login("root").await;
    let olga = s.account("olga").await;
    let eddie = s.account("eddie").await;
    let sam = s.account("sam").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Shared"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let alone = s
        .ok("POST", "/projects", &olga, json!({"name":"Mine"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.join(&olga, &p, &eddie, "editor").await;

    // Members leave; owners can't until they hand the project over.
    s.ok("POST", &format!("/projects/{p}/leave"), &eddie, Value::Null)
        .await;
    let (status, _) = s
        .call("GET", &format!("/projects/{p}/items"), &eddie, Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = s
        .call("POST", &format!("/projects/{p}/leave"), &olga, Value::Null)
        .await;
    assert_eq!(body["code"], "owner_cannot_leave", "{status}");
    s.join(&olga, &p, &eddie, "editor").await;

    // Agent work shows which token did it, and each token has its own history.
    let agent = s.token(&eddie, Some(&p), "write").await;
    s.ok(
        "POST",
        &format!("/projects/{p}/items"),
        &agent,
        note("From the agent"),
    )
    .await;
    let events = s
        .ok(
            "GET",
            &format!("/projects/{p}/events?order=desc"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(events["items"][0]["action"], "published");
    assert_eq!(events["items"][0]["via"], "agent");
    let tokens = s.ok("GET", "/tokens", &eddie, Value::Null).await;
    let id = tokens
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["scope"] == "write")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.ok(
        "PATCH",
        &format!("/tokens/{id}"),
        &eddie,
        json!({"label":"Claude Code"}),
    )
    .await;
    let history = s
        .ok("GET", &format!("/tokens/{id}/events"), &eddie, Value::Null)
        .await;
    assert_eq!(history[0]["action"], "published");
    assert_eq!(history[0]["project_name"], "Shared");
    let (status, _) = s
        .call("GET", &format!("/tokens/{id}/events"), &olga, Value::Null)
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "other people's token history is just empty"
    );
    // Lifetimes are chosen within limits.
    let (status, _) = s
        .call(
            "POST",
            "/tokens",
            &eddie,
            json!({"project_id":p,"scope":"read","label":"x","days":400}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Ownership moves to a member; the old owner stays as an editor.
    let (status, _) = s
        .call(
            "POST",
            &format!("/projects/{p}/transfer"),
            &olga,
            json!({"user_id":"nobody"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let eddie_id = s.ok("GET", "/me", &eddie, Value::Null).await["id"].clone();
    s.ok(
        "POST",
        &format!("/projects/{p}/transfer"),
        &olga,
        json!({"user_id":eddie_id}),
    )
    .await;
    let (status, _) = s
        .call(
            "PATCH",
            &format!("/projects/{p}"),
            &olga,
            json!({"name":"No"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    s.ok(
        "PATCH",
        &format!("/projects/{p}"),
        &eddie,
        json!({"name":"Shared 2"}),
    )
    .await;

    // Owners of shared projects can't close their account; sole projects go with it.
    let (status, body) = s
        .call(
            "DELETE",
            "/me",
            &eddie,
            json!({"password":"a-long-test-password"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "owns_projects");
    let (status, _) = s
        .call(
            "DELETE",
            "/me",
            &olga,
            json!({"password":"wrong-password-x"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    s.ok(
        "DELETE",
        "/me",
        &olga,
        json!({"password":"a-long-test-password"}),
    )
    .await;
    let (status, _) = s.call("GET", "/me", &olga, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = s
        .call(
            "POST",
            "/auth/login",
            "",
            json!({"username":"olga","password":"a-long-test-password"}),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = s
        .call(
            "GET",
            &format!("/projects/{alone}/items"),
            &root,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM projects WHERE id=?")
        .bind(&alone)
        .fetch_one(&s.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let history = s
        .ok("GET", &format!("/projects/{p}/events"), &eddie, Value::Null)
        .await;
    assert!(
        history["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["author"] == "Deleted user")
    );

    // Deleting a project removes it and its files.
    s.ok("DELETE", &format!("/projects/{p}"), &eddie, Value::Null)
        .await;
    let (status, _) = s
        .call("GET", &format!("/projects/{p}/items"), &eddie, Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Administrators turn accounts off and on; the server always keeps one active admin.
    let sam_id = s.ok("GET", "/me", &sam, Value::Null).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let root_id = s.ok("GET", "/me", &root, Value::Null).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, _) = s
        .call(
            "PATCH",
            &format!("/admin/users/{sam_id}"),
            &sam,
            json!({"disabled":true}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    s.ok(
        "PATCH",
        &format!("/admin/users/{sam_id}"),
        &root,
        json!({"disabled":true}),
    )
    .await;
    let (status, _) = s.call("GET", "/me", &sam, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = s
        .call(
            "POST",
            "/auth/login",
            "",
            json!({"username":"sam","password":"a-long-test-password"}),
        )
        .await;
    assert_eq!(body["code"], "account_disabled", "{status}");
    s.ok(
        "PATCH",
        &format!("/admin/users/{sam_id}"),
        &root,
        json!({"disabled":false,"admin":true}),
    )
    .await;
    let sam = s.login("sam").await;
    let (status, body) = s
        .call(
            "PATCH",
            &format!("/admin/users/{root_id}"),
            &root,
            json!({"admin":false}),
        )
        .await;
    assert_eq!(body["code"], "own_account", "{status}");
    s.ok(
        "PATCH",
        &format!("/admin/users/{root_id}"),
        &sam,
        json!({"admin":false}),
    )
    .await;
    let (status, body) = s
        .call(
            "PATCH",
            &format!("/admin/users/{sam_id}"),
            &sam,
            json!({"admin":false}),
        )
        .await;
    assert_eq!(body["code"], "own_account", "{status}");
    let users = s.ok("GET", "/admin/users", &sam, Value::Null).await;
    assert!(
        users
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["username"] != "olga")
    );
}

#[tokio::test]
async fn catalog_filters_by_tag_and_sorts_by_title() {
    let s = server().await;
    let root = s.login("root").await;
    let p = s
        .ok("POST", "/projects", &root, json!({"name":"Catalog"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    for (title, tags) in [
        ("banana", json!(["fruit"])),
        ("Apple", json!(["fruit", "red"])),
        ("carrot", json!(["veg"])),
    ] {
        let mut n = note(title);
        n["tags"] = tags;
        s.ok("POST", &format!("/projects/{p}/items"), &root, n)
            .await;
    }
    let titles = |page: &Value| -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["title"].as_str().unwrap().to_string())
            .collect()
    };
    let fruit = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?tag=fruit&order=desc"),
            &root,
            Value::Null,
        )
        .await;
    assert_eq!(titles(&fruit), ["Apple", "banana"]);
    // "red" must not match a tag that merely contains it.
    let red = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?tag=re"),
            &root,
            Value::Null,
        )
        .await;
    assert!(titles(&red).is_empty());
    let first = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?sort=title&dir=asc&limit=2"),
            &root,
            Value::Null,
        )
        .await;
    assert_eq!(titles(&first), ["Apple", "banana"]);
    assert_eq!(first["next_cursor"], 2);
    let rest = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?sort=title&dir=asc&limit=2&cursor=2"),
            &root,
            Value::Null,
        )
        .await;
    assert_eq!(titles(&rest), ["carrot"]);
    assert!(rest["next_cursor"].is_null());
}

#[tokio::test]
async fn catalog_pages_sorted_by_size_keep_sizes_and_covers() {
    let s = server().await;
    let olga = s.account("olga").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Sizes"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    for (title, bytes) in [
        ("Mid", Some(&b"three"[..3])),
        ("Empty", None),
        ("Big", Some(&b"fives"[..])),
    ] {
        let mut n = note(title);
        if let Some(bytes) = bytes {
            n["upload_ids"] = json!([upload(&s, &olga, &p, bytes).await]);
        }
        s.ok("POST", &format!("/projects/{p}/items"), &olga, n)
            .await;
    }
    let page = |query: &'static str| {
        let (s, olga, p) = (&s, &olga, &p);
        async move {
            s.ok(
                "GET",
                &format!("/projects/{p}/items?{query}"),
                olga,
                Value::Null,
            )
            .await
        }
    };
    let rows = |page: &Value| -> Vec<(String, i64, i64)> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                (
                    i["title"].as_str().unwrap().to_string(),
                    i["size"].as_i64().unwrap(),
                    i["files"].as_i64().unwrap(),
                )
            })
            .collect()
    };
    let first = page("sort=size&limit=2").await;
    assert_eq!(
        rows(&first),
        [("Big".to_string(), 5, 1), ("Mid".to_string(), 3, 1)]
    );
    assert_eq!(first["items"][0]["cover"]["name"], "data.bin");
    assert_eq!(first["next_cursor"], 2);
    let rest = page("sort=size&limit=2&cursor=2").await;
    assert_eq!(rows(&rest), [("Empty".to_string(), 0, 0)]);
    assert!(rest["items"][0]["cover"].is_null());
    assert!(rest["next_cursor"].is_null());
    let up = page("sort=size&dir=asc").await;
    assert_eq!(
        rows(&up).into_iter().map(|r| r.0).collect::<Vec<_>>(),
        ["Empty", "Mid", "Big"]
    );
}

#[tokio::test]
async fn administrators_reach_every_project_from_the_web() {
    let s = server().await;
    let olga = s.account("olga").await;
    let root = s.login("root").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Private"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let item = s
        .ok(
            "POST",
            &format!("/projects/{p}/items"),
            &olga,
            note("Secret plan"),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Listed apart from their own projects, and readable.
    let listed = s.ok("GET", "/projects", &root, Value::Null).await;
    let private = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == p)
        .unwrap();
    assert_eq!(private["admin_view"], true);
    assert_eq!(private["role"], "owner");
    assert!(
        s.ok("GET", "/projects", &olga, Value::Null).await[0]
            .get("admin_view")
            .is_none()
    );
    s.ok("GET", &format!("/items/{item}"), &root, Value::Null)
        .await;

    // Their agent tokens stay limited to their own memberships.
    let pat = s.token(&root, None, "write").await;
    let (status, _) = s
        .call("GET", &format!("/items/{item}"), &pat, Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        !s.ok("GET", "/projects", &pat, Value::Null)
            .await
            .to_string()
            .contains(&p)
    );
    let normal = s.account("sam").await;
    let (status, _) = s
        .call("GET", &format!("/items/{item}"), &normal, Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // They can trash, purge and delete, and each write is in the audit log.
    s.ok("DELETE", &format!("/items/{item}"), &root, Value::Null)
        .await;
    s.ok("POST", &format!("/items/{item}/purge"), &root, Value::Null)
        .await;
    s.ok("DELETE", &format!("/projects/{p}"), &root, Value::Null)
        .await;
    assert!(
        !s.ok("GET", "/projects", &olga, Value::Null)
            .await
            .to_string()
            .contains(&p)
    );
    let log = s.ok("GET", "/admin/audit", &root, Value::Null).await;
    assert!(log.to_string().contains("admin_override"), "{log}");
    let (status, _) = s
        .call("DELETE", "/projects/no-such-project", &root, Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn cleanup_only_suggests() {
    let s = server().await;
    let root = s.login("root").await;
    let olga = s.account("olga").await;
    let rita = s.account("rita").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Studio"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.join(&olga, &p, &rita, "reader").await;
    let publish = |title: &'static str, upload: Option<String>| {
        let mut n = note(title);
        if let Some(u) = upload {
            n["upload_ids"] = json!([u]);
        }
        let (s, olga, p) = (&s, &olga, &p);
        async move {
            s.ok("POST", &format!("/projects/{p}/items"), olga, n).await["id"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let db = &s.state.db;
    let long_ago = "2020-01-01T00:00:00+00:00";

    let original = publish("Logo", Some(upload(&s, &olga, &p, b"logo bytes").await)).await;
    let copy = publish(
        "Logo copy",
        Some(upload(&s, &olga, &p, b"logo bytes").await),
    )
    .await;
    let fresh = publish("Fresh draft", None).await;
    let dropped = publish("Dropped idea", None).await;
    s.ok(
        "PUT",
        &format!("/items/{dropped}/status"),
        &olga,
        json!({"status":"Discarded"}),
    )
    .await;
    let big = publish(
        "Raw footage",
        Some(upload(&s, &olga, &p, b"pretend this is big").await),
    )
    .await;
    let old = publish("Old trash", None).await;
    s.ok("DELETE", &format!("/items/{old}"), &olga, Value::Null)
        .await;
    // Time passes: the discarded idea, the footage and the trash get old; the footage is huge.
    for sql in [
        "UPDATE items SET status_at=?1 WHERE id=?2",
        "UPDATE revisions SET created_at=?1 WHERE item_id=?2",
    ] {
        for item in [&dropped, &big] {
            sqlx::query(sql)
                .bind(long_ago)
                .bind(item)
                .execute(db)
                .await
                .unwrap();
        }
    }
    sqlx::query("UPDATE uploads SET size=200*1024*1024 WHERE id IN (SELECT upload_id FROM attachments WHERE item_id=?)")
        .bind(&big)
        .execute(db)
        .await
        .unwrap();
    sqlx::query("UPDATE items SET trashed_at=1577836800 WHERE id=?")
        .bind(&old)
        .execute(db)
        .await
        .unwrap();

    let found = s
        .ok("GET", &format!("/projects/{p}/cleanup"), &olga, Value::Null)
        .await;
    let reasons: Vec<(String, String)> = found["to_trash"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            (
                x["item_id"].as_str().unwrap().into(),
                x["reason"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert!(
        reasons.contains(&(dropped.clone(), "discarded".into())),
        "{found}"
    );
    assert!(
        reasons.contains(&(copy.clone(), "duplicate".into())),
        "{found}"
    );
    assert!(reasons.contains(&(big.clone(), "idle".into())), "{found}");
    assert!(!found.to_string().contains(&original), "the original stays");
    assert!(!found.to_string().contains(&fresh));
    assert_eq!(found["to_purge"][0]["item_id"], old.as_str());
    assert_eq!(
        found["to_trash"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["item_id"] == copy.as_str())
            .unwrap()["detail"],
        "Logo"
    );
    // Suggesting changed nothing.
    for item in [&dropped, &copy, &big] {
        let r = s
            .ok("GET", &format!("/items/{item}"), &olga, Value::Null)
            .await;
        assert_eq!(r["trashed"], false);
    }
    s.ok("GET", &format!("/items/{old}"), &olga, Value::Null)
        .await;

    // Readers don't get suggestions; dismissed ones stop showing.
    let (status, _) = s
        .call("GET", &format!("/projects/{p}/cleanup"), &rita, Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    s.ok(
        "POST",
        &format!("/projects/{p}/cleanup/dismiss"),
        &olga,
        json!({"item_id":copy,"kind":"trash"}),
    )
    .await;
    let found = s
        .ok("GET", &format!("/projects/{p}/cleanup"), &olga, Value::Null)
        .await;
    assert!(!found["to_trash"].to_string().contains(&copy));

    // The owner hears about it once a week; administrators see every project at a glance.
    supersync_server::cleanup::notify_owners(&s.state)
        .await
        .unwrap();
    supersync_server::cleanup::notify_owners(&s.state)
        .await
        .unwrap();
    let notes = s.ok("GET", "/notifications", &olga, Value::Null).await;
    assert_eq!(
        notes.to_string().matches("\"cleanup\"").count(),
        1,
        "{notes}"
    );
    let overview = s.ok("GET", "/admin/cleanup", &root, Value::Null).await;
    assert_eq!(overview[0]["project_id"], p.as_str());
    assert_eq!(overview[0]["to_purge"], 1);

    // Thresholds are a server setting.
    s.ok(
        "PATCH",
        "/admin/instance",
        &root,
        json!({"cleanup":{"stale_days":3650,"purge_days":3650,"idle_days":3650}}),
    )
    .await;
    let found = s
        .ok("GET", &format!("/projects/{p}/cleanup"), &olga, Value::Null)
        .await;
    assert_eq!(found["to_trash"].as_array().unwrap().len(), 0, "{found}");
    assert_eq!(found["to_purge"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn long_cleanup_lists_are_capped_but_counted() {
    let s = server().await;
    let root = s.login("root").await;
    let olga = s.account("olga").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Hoard"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    for n in 0..205 {
        s.ok(
            "POST",
            &format!("/projects/{p}/items"),
            &olga,
            note(&format!("Idea {n}")),
        )
        .await;
    }
    let trashed = s
        .ok("POST", &format!("/projects/{p}/items"), &olga, note("Gone"))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.ok("DELETE", &format!("/items/{trashed}"), &olga, Value::Null)
        .await;
    // Every idea was discarded long ago; the trashed one has waited long enough too.
    let db = &s.state.db;
    for sql in [
        "UPDATE items SET status_id=(SELECT id FROM statuses WHERE project_id=?1 AND category='closed' LIMIT 1),status_at='2020-01-01T00:00:00+00:00' WHERE project_id=?1 AND trashed=0",
        "UPDATE revisions SET created_at='2020-01-01T00:00:00+00:00' WHERE item_id IN (SELECT id FROM items WHERE project_id=?1)",
        "UPDATE items SET trashed_at=1577836800 WHERE project_id=?1 AND trashed=1",
    ] {
        sqlx::query(sql).bind(&p).execute(db).await.unwrap();
    }
    let found = s
        .ok("GET", &format!("/projects/{p}/cleanup"), &olga, Value::Null)
        .await;
    assert_eq!(found["to_trash"].as_array().unwrap().len(), 200);
    assert_eq!(found["to_trash_count"], 205);
    assert_eq!(found["to_trash"][0]["reason"], "discarded");
    assert_eq!(found["to_purge"][0]["item_id"], trashed.as_str());
    assert_eq!(found["to_purge_count"], 1);
    let overview = s.ok("GET", "/admin/cleanup", &root, Value::Null).await;
    assert_eq!(overview[0]["to_trash"], 205, "{overview}");
    assert_eq!(overview[0]["to_purge"], 1);
}
