//! Webhook delivery end to end, against a local receiver. Private addresses are allowed only in
//! this test process (`SUPERSYNC_WEBHOOKS_ALLOW_PRIVATE`), as a self-hosted setup might.
mod common;
use axum::{Router, http::HeaderMap, routing::post};
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Received {
    calls: Vec<(HeaderMap, Vec<u8>)>,
    fail_next: bool,
}

#[tokio::test]
async fn hooks_sign_retry_and_log_deliveries() {
    // SAFETY: this test binary runs this single test, so nothing reads the environment meanwhile.
    unsafe { std::env::set_var("SUPERSYNC_WEBHOOKS_ALLOW_PRIVATE", "true") };
    let received = Arc::new(Mutex::new(Received {
        fail_next: true,
        ..Default::default()
    }));
    let sink = received.clone();
    let receiver = Router::new().route(
        "/hook",
        post(move |headers: HeaderMap, body: axum::body::Bytes| {
            let sink = sink.clone();
            async move {
                let mut r = sink.lock().unwrap();
                r.calls.push((headers, body.to_vec()));
                if std::mem::take(&mut r.fail_next) {
                    StatusCode::INTERNAL_SERVER_ERROR
                } else {
                    StatusCode::OK
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hook_url = format!("http://{}/hook", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, receiver).await.unwrap() });

    let s = server().await;
    let olga = s.account("olga").await;
    let eddie = s.account("eddie").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Hooks"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.join(&olga, &p, &eddie, "editor").await;
    let (status, _) = s
        .call(
            "POST",
            &format!("/projects/{p}/webhooks"),
            &eddie,
            json!({"url":hook_url}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "only owners manage webhooks");
    let (status, body) = s
        .call(
            "POST",
            &format!("/projects/{p}/webhooks"),
            &olga,
            json!({"url":"ftp://example.com/x"}),
        )
        .await;
    assert_eq!(body["code"], "invalid_webhook_url", "{status}");
    let hook = s
        .ok(
            "POST",
            &format!("/projects/{p}/webhooks"),
            &olga,
            json!({"url":hook_url,"events":["published"]}),
        )
        .await;
    let secret = hook["secret"].as_str().unwrap().to_string();
    let id = hook["id"].as_str().unwrap().to_string();

    s.ok(
        "POST",
        &format!("/projects/{p}/items"),
        &eddie,
        note("Release notes"),
    )
    .await;
    s.ok(
        "DELETE",
        &format!(
            "/projects/{p}/members/{}",
            s.ok("GET", "/me", &eddie, Value::Null).await["id"]
                .as_str()
                .unwrap()
        ),
        &olga,
        Value::Null,
    )
    .await;
    // First attempt fails (500); the hook waits, then a retry delivers the same event once.
    supersync_server::webhooks::dispatch_once(&s.state)
        .await
        .unwrap();
    let state = s
        .ok(
            "GET",
            &format!("/projects/{p}/webhooks"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(state[0]["failures"], 1);
    assert_eq!(state[0]["last_status"], 500);
    sqlx::query("UPDATE webhooks SET next_attempt=0")
        .execute(&s.state.db)
        .await
        .unwrap();
    supersync_server::webhooks::dispatch_once(&s.state)
        .await
        .unwrap();
    supersync_server::webhooks::dispatch_once(&s.state)
        .await
        .unwrap();

    let calls = std::mem::take(&mut received.lock().unwrap().calls);
    assert_eq!(
        calls.len(),
        2,
        "one failure, one success, and the member removal is filtered out"
    );
    let (headers, body) = &calls[1];
    assert_eq!(headers["x-supersync-event"], "published");
    let expected = {
        use hmac::{KeyInit, Mac};
        let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(body);
        format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
    };
    assert_eq!(headers["x-supersync-signature"].to_str().unwrap(), expected);
    let event: Value = serde_json::from_slice(body).unwrap();
    assert_eq!(event["action"], "published");
    assert_eq!(event["item"]["title"], "Release notes");
    assert_eq!(event["project"]["name"], "Hooks");
    assert_eq!(event["author"]["username"], "eddie");

    let log = s
        .ok(
            "GET",
            &format!("/webhooks/{id}/deliveries"),
            &olga,
            Value::Null,
        )
        .await;
    let statuses: Vec<Value> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["status"].clone())
        .collect();
    assert_eq!(statuses, [json!(200), json!(500)]);
    let ping = s
        .ok("POST", &format!("/webhooks/{id}/test"), &olga, Value::Null)
        .await;
    assert_eq!(ping["ok"], true);
    s.ok(
        "PATCH",
        &format!("/webhooks/{id}"),
        &olga,
        json!({"active":false}),
    )
    .await;
    s.ok("DELETE", &format!("/webhooks/{id}"), &olga, Value::Null)
        .await;
    assert!(
        s.ok(
            "GET",
            &format!("/projects/{p}/webhooks"),
            &olga,
            Value::Null
        )
        .await
        .as_array()
        .unwrap()
        .is_empty()
    );
}
