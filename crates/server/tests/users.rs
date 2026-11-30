use reqwest::StatusCode;
use serde_json::{Value, json};
use supersync_server::{Config, admin};

struct Server {
    _dir: tempfile::TempDir,
    url: String,
    http: reqwest::Client,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn server() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let state = supersync_server::open(Config::new(dir.path().join("data")))
        .await
        .unwrap();
    admin::create_admin(&state, "alice", "a-long-test-password")
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = supersync_server::router(state);
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Server {
        _dir: dir,
        url,
        http: reqwest::Client::new(),
        task,
    }
}
impl Server {
    async fn call(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let r = self
            .http
            .request(
                method.parse().unwrap(),
                format!("{}/api/v1{path}", self.url),
            )
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = r.status();
        (status, r.json().await.unwrap_or(Value::Null))
    }
    async fn login(&self, username: &str, password: &str) -> (StatusCode, String) {
        let (status, body) = self
            .call(
                "POST",
                "/auth/login",
                "",
                json!({"username":username,"password":password}),
            )
            .await;
        (
            status,
            body["token"].as_str().unwrap_or_default().to_string(),
        )
    }
    async fn accept(&self, invite: &str, username: &str) -> (StatusCode, String) {
        let (status, body) = self
            .call(
                "POST",
                "/auth/accept",
                "",
                json!({"invite":invite,"username":username,"password":"another-long-password","display_name":username}),
            )
            .await;
        (
            status,
            body["token"].as_str().unwrap_or_default().to_string(),
        )
    }
}

#[tokio::test]
async fn invites_create_accounts_and_add_existing_users() {
    let s = server().await;
    let (_, alice) = s.login("alice", "a-long-test-password").await;

    // The admin invites a brand-new account with no project.
    let (status, invite) = s.call("POST", "/admin/invites", &alice, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let code = invite["token"].as_str().unwrap();
    let (status, info) = s
        .call("POST", "/invites/lookup", "", json!({"invite":code}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["project_name"], Value::Null);
    let (status, bob) = s.accept(code, "bob").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = s
        .call("POST", "/invites/lookup", "", json!({"invite":code}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "used invites disappear");
    let (status, projects) = s.call("GET", "/projects", &bob, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(projects.as_array().unwrap().len(), 0);
    let (status, _) = s.login("bob", "another-long-password").await;
    assert_eq!(status, StatusCode::OK);

    // A project invitation names the project and adds an existing user.
    let (_, project) = s
        .call("POST", "/projects", &alice, json!({"name":"Juego"}))
        .await;
    let p = project["id"].as_str().unwrap();
    let (_, invite) = s
        .call(
            "POST",
            &format!("/projects/{p}/invites"),
            &alice,
            json!({"role":"reader"}),
        )
        .await;
    let code = invite["token"].as_str().unwrap();
    let (_, info) = s
        .call("POST", "/invites/lookup", "", json!({"invite":code}))
        .await;
    assert_eq!(info["project_name"], "Juego");
    assert_eq!(info["role"], "reader");
    // Accepting with a taken name fails without consuming the invite, so the join below works.
    assert_eq!(s.accept(code, "bob").await.0, StatusCode::CONFLICT);
    let (status, joined) = s
        .call("POST", "/invites/join", &bob, json!({"invite":code}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(joined["role"], "reader");
    let (status, _) = s
        .call("POST", "/invites/join", &bob, json!({"invite":code}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Joining with a reader invite never demotes an owner; an editor invite upgrades a reader.
    let (_, owner_invite) = s
        .call(
            "POST",
            &format!("/projects/{p}/invites"),
            &alice,
            json!({"role":"reader"}),
        )
        .await;
    let (status, joined) = s
        .call(
            "POST",
            "/invites/join",
            &alice,
            json!({"invite":owner_invite["token"]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(joined["role"], "owner");
    let (_, editor_invite) = s
        .call(
            "POST",
            &format!("/projects/{p}/invites"),
            &alice,
            json!({"role":"editor"}),
        )
        .await;
    let (_, joined) = s
        .call(
            "POST",
            "/invites/join",
            &bob,
            json!({"invite":editor_invite["token"]}),
        )
        .await;
    assert_eq!(joined["role"], "editor");

    // Account invites cannot be redeemed through join.
    let (_, account) = s.call("POST", "/admin/invites", &alice, json!({})).await;
    let (status, _) = s
        .call(
            "POST",
            "/invites/join",
            &bob,
            json!({"invite":account["token"]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (_, events) = s
        .call("GET", &format!("/projects/{p}/events"), &alice, Value::Null)
        .await;
    assert!(
        events["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "member_joined")
    );
}

#[tokio::test]
async fn password_change_keeps_current_session_only() {
    let s = server().await;
    let (_, current) = s.login("alice", "a-long-test-password").await;
    let (_, other) = s.login("alice", "a-long-test-password").await;
    let (_, project) = s
        .call("POST", "/projects", &current, json!({"name":"Agentes"}))
        .await;
    let (_, agent) = s
        .call(
            "POST",
            "/tokens",
            &current,
            json!({"project_id":project["id"],"scope":"write","label":"Codex"}),
        )
        .await;
    let agent = agent["token"].as_str().unwrap();

    let (status, _) = s
        .call(
            "POST",
            "/me/password",
            &current,
            json!({"current":"wrong-password-here","new":"a-brand-new-password"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = s
        .call(
            "POST",
            "/me/password",
            agent,
            json!({"current":"a-long-test-password","new":"a-brand-new-password"}),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "agent tokens cannot change passwords"
    );
    // Agent tokens survive only when asked to (the default revokes them).
    let (status, _) = s
        .call(
            "POST",
            "/me/password",
            &current,
            json!({"current":"a-long-test-password","new":"a-brand-new-password","revoke_tokens":false}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    assert_eq!(
        s.call("GET", "/me", &current, Value::Null).await.0,
        StatusCode::OK
    );
    assert_eq!(
        s.call("GET", "/me", &other, Value::Null).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        s.call("GET", "/projects", agent, Value::Null).await.0,
        StatusCode::OK
    );
    assert_eq!(
        s.login("alice", "a-long-test-password").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        s.login("alice", "a-brand-new-password").await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn admin_routes_and_reset_links() {
    let s = server().await;
    let (_, alice) = s.login("alice", "a-long-test-password").await;
    let (_, invite) = s.call("POST", "/admin/invites", &alice, json!({})).await;
    let (_, bob) = s.accept(invite["token"].as_str().unwrap(), "bob").await;

    for (method, path) in [
        ("GET", "/admin/users"),
        ("POST", "/admin/invites"),
        ("GET", "/admin/status"),
    ] {
        assert_eq!(
            s.call(method, path, &bob, json!({})).await.0,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    let (status, users) = s.call("GET", "/admin/users", &alice, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let users = users.as_array().unwrap();
    assert_eq!(users.len(), 2);
    let bob_id = users.iter().find(|u| u["username"] == "bob").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(users[0]["admin"], true);

    let (status, _) = s
        .call("POST", "/admin/users/nobody/reset", &alice, json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, code) = s
        .call(
            "POST",
            &format!("/admin/users/{bob_id}/reset"),
            &alice,
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = s
        .call(
            "POST",
            "/auth/reset",
            "",
            json!({"code":code["token"],"password":"reset-long-password"}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        s.call("GET", "/me", &bob, Value::Null).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        s.login("bob", "reset-long-password").await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn only_owners_rename_projects() {
    let s = server().await;
    let (_, alice) = s.login("alice", "a-long-test-password").await;
    let (_, project) = s
        .call("POST", "/projects", &alice, json!({"name":"Juego"}))
        .await;
    let p = project["id"].as_str().unwrap();
    let path = format!("/projects/{p}");

    let (_, invite) = s
        .call(
            "POST",
            &format!("/projects/{p}/invites"),
            &alice,
            json!({"role":"editor"}),
        )
        .await;
    let (_, bob) = s.accept(invite["token"].as_str().unwrap(), "bob").await;
    let (status, _) = s.call("PATCH", &path, &bob, json!({"name":"Mío"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "editors cannot rename");
    let (_, token) = s
        .call(
            "POST",
            "/tokens",
            &alice,
            json!({"project_id":p,"scope":"write","label":"agente"}),
        )
        .await;
    let (status, _) = s
        .call(
            "PATCH",
            &path,
            token["token"].as_str().unwrap(),
            json!({"name":"Agente"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "agent tokens cannot rename");
    let (status, _) = s.call("PATCH", &path, &alice, json!({"name":"   "})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, renamed) = s
        .call("PATCH", &path, &alice, json!({"name":"  Juego 2  "}))
        .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["name"], "Juego 2");
    let (_, projects) = s.call("GET", "/projects", &bob, Value::Null).await;
    assert_eq!(projects[0]["name"], "Juego 2");
    assert_eq!(projects[0]["role"], "editor");
    let (_, events) = s
        .call("GET", &format!("/projects/{p}/events"), &alice, Value::Null)
        .await;
    assert!(events.to_string().contains("project_renamed"), "{events}");
}
