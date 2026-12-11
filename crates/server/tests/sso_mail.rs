//! Single sign-on against a stand-in OpenID provider, and email against a minimal SMTP server,
//! both running inside the test.
mod common;
use axum::{
    Json, Router,
    extract::State as AxumState,
    routing::{get, post},
};
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use supersync_server::{mail::Smtp, oidc::OidcConfig};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Clone, Default)]
struct Provider {
    issuer: Arc<Mutex<String>>,
    nonce: Arc<Mutex<String>>,
    subject: Arc<Mutex<String>>,
}
fn b64(v: &Value) -> String {
    data_encoding::BASE64URL_NOPAD.encode(v.to_string().as_bytes())
}
async fn provider() -> (String, Provider) {
    let p = Provider::default();
    let app = Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(|AxumState(p): AxumState<Provider>| async move {
                let issuer = p.issuer.lock().unwrap().clone();
                Json(json!({"issuer": issuer, "authorization_endpoint": format!("{issuer}/authorize"), "token_endpoint": format!("{issuer}/token")}))
            }),
        )
        .route(
            "/token",
            post(|AxumState(p): AxumState<Provider>| async move {
                let claims = json!({
                    "iss": p.issuer.lock().unwrap().clone(),
                    "aud": "supersync",
                    "exp": chrono::Utc::now().timestamp() + 300,
                    "nonce": p.nonce.lock().unwrap().clone(),
                    "sub": p.subject.lock().unwrap().clone(),
                    "email": "Nora@Example.com",
                    "email_verified": true,
                    "preferred_username": "nora",
                    "name": "Nora Ruiz",
                });
                Json(json!({"id_token": format!("{}.{}.sig", b64(&json!({"alg":"RS256"})), b64(&claims)), "access_token": "x", "token_type": "Bearer"}))
            }),
        )
        .with_state(p.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    *p.issuer.lock().unwrap() = url.clone();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, p)
}

/// Starts sign-in, plays the provider's part, and returns the callback's answer.
async fn sign_in(
    s: &Server,
    p: &Provider,
    subject: &str,
    start: &str,
    token: Option<&str>,
) -> reqwest::Response {
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let authorize = if let Some(token) = token {
        let r: Value = http
            .post(format!("{}/api/v1{start}", s.url))
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        r["url"].as_str().unwrap().to_string()
    } else {
        let r = http
            .get(format!("{}/api/v1{start}", s.url))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::FOUND);
        r.headers()["location"].to_str().unwrap().to_string()
    };
    let url = reqwest::Url::parse(&authorize).unwrap();
    let param = |k: &str| {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .unwrap()
            .1
            .to_string()
    };
    assert_eq!(param("code_challenge_method"), "S256");
    *p.nonce.lock().unwrap() = param("nonce");
    *p.subject.lock().unwrap() = subject.into();
    http.get(format!(
        "{}/api/v1/auth/oidc/callback?code=abc&state={}",
        s.url,
        param("state")
    ))
    .send()
    .await
    .unwrap()
}

#[tokio::test]
async fn single_sign_on_links_and_creates_accounts() {
    let (issuer, p) = provider().await;
    let s = server_with(|c| {
        c.public_url = Some("http://localhost:9".into());
        c.oidc = Some(OidcConfig {
            issuer,
            client_id: "supersync".into(),
            client_secret: "secret".into(),
            name: "Example ID".into(),
            auto_create: false,
            allowed_domains: vec![],
            scopes: "openid email profile".into(),
        });
    })
    .await;
    assert_eq!(
        s.ok("GET", "/instance", "", Value::Null).await["sso"],
        "Example ID"
    );
    // Unknown people are sent back with a reason when accounts aren't created automatically.
    let r = sign_in(&s, &p, "nora-1", "/auth/oidc/start", None).await;
    assert_eq!(r.headers()["location"], "/?sso_error=sso_unlinked");
    // Linking from Settings, then signing in with the provider.
    let sam = s.account("sam").await;
    let r = sign_in(&s, &p, "sam-1", "/me/identities", Some(&sam)).await;
    assert_eq!(r.headers()["location"], "/settings?tab=security&sso=linked");
    let r = sign_in(&s, &p, "sam-1", "/auth/oidc/start", None).await;
    assert_eq!(r.headers()["location"], "/");
    let cookie = r.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.starts_with("ss_session=ss_ses_") && cookie.contains("HttpOnly"));
    // A state can't be used twice.
    let ids = s.ok("GET", "/me/identities", &sam, Value::Null).await;
    assert_eq!(ids.as_array().unwrap().len(), 1);
    s.ok(
        "DELETE",
        &format!("/me/identities/{}", ids[0]["id"].as_str().unwrap()),
        &sam,
        Value::Null,
    )
    .await;
    let r = sign_in(&s, &p, "sam-1", "/auth/oidc/start", None).await;
    assert_eq!(r.headers()["location"], "/?sso_error=sso_unlinked");
}

#[tokio::test]
async fn single_sign_on_creates_accounts_when_allowed() {
    let (issuer, p) = provider().await;
    let s = server_with(|c| {
        c.public_url = Some("http://localhost:9".into());
        c.oidc = Some(OidcConfig {
            issuer,
            client_id: "supersync".into(),
            client_secret: "secret".into(),
            name: "Example ID".into(),
            auto_create: true,
            allowed_domains: vec!["example.com".into()],
            scopes: "openid email profile".into(),
        });
    })
    .await;
    let r = sign_in(&s, &p, "nora-1", "/auth/oidc/start", None).await;
    assert_eq!(r.headers()["location"], "/");
    let token = r.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .trim_start_matches("ss_session=")
        .to_string();
    let me = s.ok("GET", "/me", &token, Value::Null).await;
    assert_eq!(
        (
            me["username"].clone(),
            me["display_name"].clone(),
            me["email"].clone()
        ),
        (json!("nora"), json!("Nora Ruiz"), json!("nora@example.com"))
    );
    // The only way in for this account is the provider, so it can't be unlinked.
    let ids = s.ok("GET", "/me/identities", &token, Value::Null).await;
    let (status, body) = s
        .call(
            "DELETE",
            &format!("/me/identities/{}", ids[0]["id"].as_str().unwrap()),
            &token,
            Value::Null,
        )
        .await;
    assert_eq!(body["code"], "needs_password", "{status}");
}

/// Accepts mail like a real server and keeps each message body.
async fn smtp() -> (String, Arc<Mutex<Vec<String>>>) {
    let inbox = Arc::new(Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("smtp://{}", listener.local_addr().unwrap());
    let messages = inbox.clone();
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let messages = messages.clone();
            tokio::spawn(async move {
                let (read, mut write) = socket.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"220 test ESMTP\r\n").await.unwrap();
                let mut data: Option<String> = None;
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(body) = data.as_mut() {
                        if line == "." {
                            messages.lock().unwrap().push(std::mem::take(body));
                            data = None;
                            write.write_all(b"250 queued\r\n").await.unwrap();
                        } else {
                            body.push_str(&line);
                            body.push('\n');
                        }
                        continue;
                    }
                    let reply: &[u8] =
                        match line.split(' ').next().unwrap_or("").to_uppercase().as_str() {
                            "EHLO" => b"250-test\r\n250 8BITMIME\r\n",
                            "DATA" => {
                                data = Some(String::new());
                                b"354 go on\r\n"
                            }
                            "QUIT" => {
                                let _ = write.write_all(b"221 bye\r\n").await;
                                return;
                            }
                            _ => b"250 ok\r\n",
                        };
                    write.write_all(reply).await.unwrap();
                }
            });
        }
    });
    (url, inbox)
}
fn link_in(message: &str, page: &str) -> String {
    let text = message.replace("=\n", "").replace("=3D", "=");
    let at = text.find(&format!("/{page}#")).expect("link in the email");
    text[at + page.len() + 2..]
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn email_verification_forgot_password_and_digests() {
    let (url, inbox) = smtp().await;
    let s = server_with(|c| {
        c.public_url = Some("https://files.example.com".into());
        c.smtp = Some(Smtp {
            url,
            from: "SuperSync <files@example.com>".into(),
        });
    })
    .await;
    assert_eq!(
        s.ok("GET", "/instance", "", Value::Null).await["email"],
        true
    );
    let sam = s.account("sam").await;
    let (status, _) = s
        .call("POST", "/me/email", &sam, json!({"email":"not-an-address"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    s.ok(
        "POST",
        "/me/email",
        &sam,
        json!({"email":"sam@example.com"}),
    )
    .await;
    let mail = inbox.lock().unwrap().pop().unwrap();
    assert!(mail.contains("https://files.example.com/verify#"), "{mail}");
    let code = link_in(&mail, "verify");
    // Unverified addresses can't recover the account.
    s.ok(
        "POST",
        "/auth/forgot",
        "",
        json!({"login":"sam@example.com"}),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(inbox.lock().unwrap().is_empty());
    s.ok("POST", "/auth/verify-email", "", json!({"code":code}))
        .await;
    assert_eq!(
        s.ok("GET", "/me", &sam, Value::Null).await["email_verified"],
        true
    );
    // Forgot password: same answer either way; a link only for real, verified accounts.
    s.ok(
        "POST",
        "/auth/forgot",
        "",
        json!({"login":"nobody@example.com"}),
    )
    .await;
    s.ok(
        "POST",
        "/auth/forgot",
        "",
        json!({"login":"SAM@example.com"}),
    )
    .await;
    let mut mail = None;
    for _ in 0..50 {
        if let Some(m) = inbox.lock().unwrap().pop() {
            mail = Some(m);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let reset = link_in(&mail.expect("reset email"), "reset");
    s.ok(
        "POST",
        "/auth/reset",
        "",
        json!({"code":reset,"password":"a-new-long-password"}),
    )
    .await;
    assert!(
        s.call(
            "POST",
            "/auth/login",
            "",
            json!({"username":"sam","password":"a-new-long-password"})
        )
        .await
        .0
        .is_success()
    );

    // Notifications arrive as one digest per person.
    let sam = s.login_as("sam", "a-new-long-password").await;
    let olga = s.account("olga").await;
    let p = s
        .ok("POST", "/projects", &sam, json!({"name":"Mail"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.join(&sam, &p, &olga, "editor").await;
    let item = s
        .ok("POST", &format!("/projects/{p}/items"), &sam, note("Plan"))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.ok(
        "POST",
        &format!("/items/{item}/comments"),
        &olga,
        json!({"body":"Nice"}),
    )
    .await;
    supersync_server::mail::digest_once(&s.state).await.unwrap();
    // Long lines arrive quoted-printable, wrapped with "=" at the end.
    let digest = inbox
        .lock()
        .unwrap()
        .pop()
        .unwrap()
        .replace("=\n", "")
        .replace("=3D", "=");
    assert!(digest.contains("olga commented on"), "{digest}");
    assert!(digest.contains(&format!("https://files.example.com/p/{p}/i/{item}")));
    supersync_server::mail::digest_once(&s.state).await.unwrap();
    assert!(
        inbox.lock().unwrap().is_empty(),
        "each notification is emailed once"
    );
}

#[tokio::test]
async fn a_new_email_takes_over_only_once_verified() {
    let (url, inbox) = smtp().await;
    let s = server_with(|c| {
        c.public_url = Some("https://files.example.com".into());
        c.smtp = Some(Smtp {
            url,
            from: "SuperSync <files@example.com>".into(),
        });
    })
    .await;
    let sam = s.account("sam").await;
    s.ok(
        "POST",
        "/me/email",
        &sam,
        json!({"email":"old@example.com"}),
    )
    .await;
    let code = link_in(&inbox.lock().unwrap().pop().unwrap(), "verify");
    s.ok("POST", "/auth/verify-email", "", json!({"code":code}))
        .await;

    // The verified address stays until the new one is confirmed.
    s.ok(
        "POST",
        "/me/email",
        &sam,
        json!({"email":"new@example.com"}),
    )
    .await;
    let mail = inbox.lock().unwrap().pop().unwrap();
    assert!(mail.contains("new@example.com"), "{mail}");
    let me = s.ok("GET", "/me", &sam, Value::Null).await;
    assert_eq!(me["email"], "old@example.com");
    assert_eq!(me["email_verified"], true);
    assert_eq!(me["pending_email"], "new@example.com");

    // Cancelling drops the pending address and its link.
    s.ok("DELETE", "/me/email", &sam, Value::Null).await;
    let (status, _) = s
        .call(
            "POST",
            "/auth/verify-email",
            "",
            json!({"code":link_in(&mail, "verify")}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(s.ok("GET", "/me", &sam, Value::Null).await["pending_email"].is_null());

    s.ok(
        "POST",
        "/me/email",
        &sam,
        json!({"email":"new@example.com"}),
    )
    .await;
    let code = link_in(&inbox.lock().unwrap().pop().unwrap(), "verify");
    s.ok("POST", "/auth/verify-email", "", json!({"code":code}))
        .await;
    let me = s.ok("GET", "/me", &sam, Value::Null).await;
    assert_eq!(me["email"], "new@example.com");
    assert_eq!(me["email_verified"], true);
    assert!(me["pending_email"].is_null());
    // The old address is told about the change.
    let mut notice = None;
    for _ in 0..50 {
        if let Some(m) = inbox.lock().unwrap().pop() {
            notice = Some(m);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let notice = notice.expect("notice to the old address");
    assert!(
        notice.contains("old@example.com") && notice.contains("new@example.com"),
        "{notice}"
    );
}

#[tokio::test]
async fn a_digest_that_cannot_be_sent_is_kept_for_later() {
    // A port nothing listens on: the mail server is down.
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("smtp://{}", closed.local_addr().unwrap());
    drop(closed);
    let s = server_with(|c| {
        c.smtp = Some(Smtp {
            url,
            from: "SuperSync <files@example.com>".into(),
        })
    })
    .await;
    let user: String = sqlx::query_scalar(
        "UPDATE users SET email='root@example.com',email_verified=1,notify_email=1 WHERE username='root' RETURNING id",
    )
    .fetch_one(&s.state.db)
    .await
    .unwrap();
    let old = (chrono::Utc::now() - chrono::Duration::days(4)).to_rfc3339();
    for (id, created) in [("fresh", supersync_server::now()), ("stale", old)] {
        sqlx::query("INSERT INTO notifications(id,user_id,kind,detail,created_at) VALUES (?,?,'comment','Hi',?)")
            .bind(id)
            .bind(&user)
            .bind(created)
            .execute(&s.state.db)
            .await
            .unwrap();
    }
    supersync_server::mail::digest_once(&s.state).await.unwrap();
    let emailed: Vec<(String, i64)> =
        sqlx::query_as("SELECT id,emailed FROM notifications ORDER BY id")
            .fetch_all(&s.state.db)
            .await
            .unwrap();
    assert_eq!(
        emailed,
        [("fresh".into(), 0), ("stale".into(), 1)],
        "a recent notification waits for the next run; one days old is given up on"
    );
}
