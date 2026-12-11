//! Self-hosting foundations: first-run setup, rate limits, security headers and token hygiene.
use reqwest::StatusCode;
use serde_json::{Value, json};
use supersync_server::{Config, State, instance};

struct Server {
    _dir: tempfile::TempDir,
    url: String,
    http: reqwest::Client,
    state: State,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn server(configure: impl FnOnce(&mut Config)) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::new(dir.path().join("data"));
    configure(&mut config);
    let state = supersync_server::open(config).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = supersync_server::router(state.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Server {
        _dir: dir,
        url,
        http: reqwest::Client::new(),
        state,
        task,
    }
}
impl Server {
    async fn post(&self, path: &str, body: Value, headers: &[(&str, &str)]) -> (StatusCode, Value) {
        let mut r = self
            .http
            .post(format!("{}/api/v1{path}", self.url))
            .json(&body);
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        let r = r.send().await.unwrap();
        let status = r.status();
        (status, r.json().await.unwrap_or(Value::Null))
    }
}

#[tokio::test]
async fn first_run_setup_creates_the_admin_once() {
    let s = server(|_| {}).await;
    let code = instance::bootstrap(&s.state, None, None)
        .await
        .unwrap()
        .expect("a setup code");
    let info: Value = s
        .http
        .get(format!("{}/api/v1/instance", s.url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(info["setup_required"], true);
    assert_eq!(info["name"], "SuperSync");

    let (status, body) = s
        .post(
            "/setup",
            json!({"code":"WRONG-CODE-0000","username":"ana","password":"a-long-test-password"}),
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "setup_code");

    // Codes are forgiving about case and separators.
    let typed = code.to_lowercase().replace('-', " ");
    let (status, session) = s
        .post(
            "/setup",
            json!({"code":typed,"username":"ana","password":"a-long-test-password","instance_name":"Estudio Ana","language":"es"}),
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{session}");
    let token = session["token"].as_str().unwrap();
    assert!(token.starts_with("ss_ses_"), "{token}");
    let me: Value = s
        .http
        .get(format!("{}/api/v1/me", s.url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["admin"], true);

    let (status, body) = s
        .post(
            "/setup",
            json!({"code":code,"username":"eve","password":"a-long-test-password"}),
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let info: Value = s
        .http
        .get(format!("{}/api/v1/instance", s.url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(info["setup_required"], false);
    assert_eq!(info["name"], "Estudio Ana");
    assert_eq!(info["language"], "es");

    // Agent tokens carry their own prefix; the token list marks the caller's own session.
    let r: Value = s
        .http
        .post(format!("{}/api/v1/tokens", s.url))
        .bearer_auth(token)
        .json(&json!({"project_id":null,"scope":"read","label":"bot"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(r["token"].as_str().unwrap().starts_with("ss_pat_"));
    let tokens: Value = s
        .http
        .get(format!("{}/api/v1/tokens", s.url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let current: Vec<&Value> = tokens
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["current"] == true)
        .collect();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0]["scope"], "session");
    assert_eq!(current[0]["last_ip"], "127.0.0.1");
}

#[tokio::test]
async fn environment_admin_skips_the_setup_code() {
    let s = server(|_| {}).await;
    let code = instance::bootstrap(
        &s.state,
        Some("root".into()),
        Some("a-long-test-password".into()),
    )
    .await
    .unwrap();
    assert!(code.is_none());
    let (status, _) = s
        .post(
            "/auth/login",
            json!({"username":"root","password":"a-long-test-password"}),
            &[],
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // A populated server never prints a new code.
    assert!(
        instance::bootstrap(&s.state, None, None)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn login_limits_follow_the_client_address() {
    let s = server(|c| c.trust_proxy = true).await;
    supersync_server::admin::create_admin(&s.state, "alice", "a-long-test-password")
        .await
        .unwrap();
    let wrong = json!({"username":"alice","password":"definitely-wrong-password"});
    let attacker = [("x-forwarded-for", "203.0.113.9")];
    for _ in 0..10 {
        let (status, _) = s.post("/auth/login", wrong.clone(), &attacker).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, body) = s.post("/auth/login", wrong.clone(), &attacker).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    // The owner, from another address, still signs in.
    let (status, _) = s
        .post(
            "/auth/login",
            json!({"username":"alice","password":"a-long-test-password"}),
            &[("x-forwarded-for", "198.51.100.7")],
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // Spoofed leading hops do not help: the proxy-appended last hop counts.
    let (status, _) = s
        .post(
            "/auth/login",
            wrong,
            &[("x-forwarded-for", "10.9.9.9, 203.0.113.9")],
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn every_response_carries_security_headers() {
    let s = server(|c| c.public_url = Some("https://files.example.com".into())).await;
    for path in ["/health", "/api/v1/instance", "/api/v1/nope"] {
        let r = s.http.get(format!("{}{path}", s.url)).send().await.unwrap();
        let h = r.headers();
        assert_eq!(h["x-content-type-options"], "nosniff", "{path}");
        assert_eq!(h["x-frame-options"], "DENY", "{path}");
        assert_eq!(h["referrer-policy"], "no-referrer", "{path}");
        assert!(h.contains_key("permissions-policy"), "{path}");
        assert!(
            h["strict-transport-security"]
                .to_str()
                .unwrap()
                .starts_with("max-age="),
            "{path}"
        );
    }
    let plain = server(|_| {}).await;
    let r = plain
        .http
        .get(format!("{}/health", plain.url))
        .send()
        .await
        .unwrap();
    assert!(!r.headers().contains_key("strict-transport-security"));
}

#[tokio::test]
async fn people_edit_their_display_name() {
    let s = server(|_| {}).await;
    supersync_server::admin::create_admin(&s.state, "alice", "a-long-test-password")
        .await
        .unwrap();
    let (_, session) = s
        .post(
            "/auth/login",
            json!({"username":"alice","password":"a-long-test-password"}),
            &[],
        )
        .await;
    let token = session["token"].as_str().unwrap();
    let r: Value = s
        .http
        .patch(format!("{}/api/v1/me", s.url))
        .bearer_auth(token)
        .json(&json!({"display_name":"  Alice Liddell "}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["display_name"], "Alice Liddell");
    assert_eq!(r["username"], "alice");
    let status = s
        .http
        .patch(format!("{}/api/v1/me", s.url))
        .bearer_auth(token)
        .json(&json!({"display_name":"   "}))
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn token_use_is_written_once_a_minute_or_on_a_new_address() {
    let s = server(|c| c.trust_proxy = true).await;
    supersync_server::admin::create_admin(&s.state, "alice", "a-long-test-password")
        .await
        .unwrap();
    let (_, body) = s
        .post(
            "/auth/login",
            json!({"username":"alice","password":"a-long-test-password"}),
            &[],
        )
        .await;
    let token = body["token"].as_str().unwrap().to_string();
    let me = |ip: &'static str| {
        let (s, token) = (&s, &token);
        async move {
            s.http
                .get(format!("{}/api/v1/me", s.url))
                .bearer_auth(token)
                .header("x-forwarded-for", ip)
                .send()
                .await
                .unwrap()
                .status()
        }
    };
    let used = || async {
        sqlx::query_as::<_, (Option<i64>, Option<String>)>(
            "SELECT last_used_at,last_ip FROM tokens WHERE hash=?",
        )
        .bind(supersync_server::hash(&token))
        .fetch_one(&s.state.db)
        .await
        .unwrap()
    };
    assert_eq!(me("198.51.100.7").await, StatusCode::OK);
    let (at, ip) = used().await;
    assert!(at.is_some());
    assert_eq!(ip.as_deref(), Some("198.51.100.7"));
    // Within the minute, the same address writes nothing; a new one is recorded at once.
    sqlx::query("UPDATE tokens SET last_used_at=1 WHERE hash=?")
        .bind(supersync_server::hash(&token))
        .execute(&s.state.db)
        .await
        .unwrap();
    assert_eq!(me("198.51.100.7").await, StatusCode::OK);
    assert_eq!(used().await.0, Some(1));
    assert_eq!(me("203.0.113.9").await, StatusCode::OK);
    let (at, ip) = used().await;
    assert!(at.unwrap() > 1);
    assert_eq!(ip.as_deref(), Some("203.0.113.9"));
}
