//! Test server and request helpers shared by the integration tests.
#![allow(dead_code)]
use reqwest::StatusCode;
use serde_json::{Value, json};
use supersync_server::{Config, State, admin};

pub struct Server {
    pub _dir: tempfile::TempDir,
    pub state: State,
    pub url: String,
    pub http: reqwest::Client,
    pub task: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
pub async fn server() -> Server {
    server_with(|_| {}).await
}
/// A server whose configuration `tweak` adjusts first (SMTP, single sign-on, limits…).
pub async fn server_with(tweak: impl FnOnce(&mut Config)) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::new(dir.path().join("data"));
    tweak(&mut config);
    let state = supersync_server::open(config).await.unwrap();
    admin::create_admin(&state, "root", "a-long-test-password")
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = supersync_server::router(state.clone());
    let task = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Server {
        _dir: dir,
        state,
        url,
        http: reqwest::Client::new(),
        task,
    }
}
impl Server {
    pub async fn call(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut r = self
            .http
            .request(
                method.parse().unwrap(),
                format!("{}/api/v1{path}", self.url),
            )
            .bearer_auth(token);
        if !body.is_null() {
            r = r.json(&body);
        }
        if method == "POST" && (path.ends_with("/items") || path.ends_with("/revisions")) {
            r = r.header("idempotency-key", uuid::Uuid::new_v4().to_string());
        }
        let r = r.send().await.unwrap();
        let status = r.status();
        (status, r.json().await.unwrap_or(Value::Null))
    }
    pub async fn ok(&self, method: &str, path: &str, token: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, token, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {value}");
        value
    }
    pub async fn login(&self, username: &str) -> String {
        self.login_as(username, "a-long-test-password").await
    }
    pub async fn login_as(&self, username: &str, password: &str) -> String {
        let (_, body) = self
            .call(
                "POST",
                "/auth/login",
                "",
                json!({"username":username,"password":password}),
            )
            .await;
        body["token"].as_str().unwrap().to_string()
    }
    /// A new account from an admin invitation; returns its session token.
    pub async fn account(&self, username: &str) -> String {
        let invite = admin::account_invite(&self.state).await.unwrap();
        let body = self
            .ok(
                "POST",
                "/auth/accept",
                "",
                json!({"invite":invite,"username":username,"password":"a-long-test-password","display_name":username}),
            )
            .await;
        body["token"].as_str().unwrap().to_string()
    }
    pub async fn join(&self, owner: &str, project: &str, member: &str, role: &str) {
        let invite = self
            .ok(
                "POST",
                &format!("/projects/{project}/invites"),
                owner,
                json!({"role":role}),
            )
            .await;
        self.ok(
            "POST",
            "/invites/join",
            member,
            json!({"invite":invite["token"]}),
        )
        .await;
    }
    pub async fn token(&self, session: &str, project: Option<&str>, scope: &str) -> String {
        let body = self
            .ok(
                "POST",
                "/tokens",
                session,
                json!({"project_id":project,"scope":scope,"label":"agent"}),
            )
            .await;
        body["token"].as_str().unwrap().to_string()
    }
}
pub fn note(title: &str) -> Value {
    json!({"kind":"note","title":title,"body":"Body","tags":[],"upload_ids":[],"base_version":null,"origin":null})
}
