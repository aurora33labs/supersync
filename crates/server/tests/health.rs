//! `GET /api/aurora/health`, the endpoint Aurora Status polls.
mod common;
use reqwest::StatusCode;
use serde_json::Value;
use std::time::{Duration, Instant};

const TOKEN: &str = "health-token-for-tests";

async fn get(s: &common::Server, token: Option<&str>) -> (StatusCode, String, Value) {
    let mut r = s.http.get(format!("{}/api/aurora/health", s.url));
    if let Some(token) = token {
        r = r.bearer_auth(token);
    }
    let r = r.send().await.unwrap();
    let status = r.status();
    let cache = r.headers()["cache-control"].to_str().unwrap().to_string();
    (status, cache, r.json().await.unwrap())
}

#[tokio::test]
async fn the_detail_needs_the_token() {
    let s = common::server_with(|c| c.health_token = Some(TOKEN.into())).await;

    let (status, cache, body) = get(&s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cache, "no-store");
    assert_eq!(body, serde_json::json!({"status":"ok"}));
    // A wrong token is answered like no token, never with a 401.
    let (status, _, body) = get(&s, Some("not-the-token")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::json!({"status":"ok"}));

    let (status, _, body) = get(&s, Some(TOKEN)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok", "{body}");
    let checks = body["checks"].as_array().unwrap();
    assert!(checks.len() <= 20);
    let keys: Vec<&str> = checks.iter().map(|c| c["key"].as_str().unwrap()).collect();
    for key in ["db", "disk", "storage", "cron", "backup", "email"] {
        assert!(keys.contains(&key), "{key} missing in {keys:?}");
    }
    for check in checks {
        assert!(check["label"].is_string());
        assert!(["ok", "degraded", "down"].contains(&check["status"].as_str().unwrap()));
        assert!(
            check["detail"]
                .as_str()
                .is_none_or(|d| d.chars().count() <= 120)
        );
    }
    assert!(checks[0]["latencyMs"].is_u64(), "{body}");
    assert!(
        body["version"]["deployedAt"]
            .as_str()
            .unwrap()
            .ends_with('Z')
    );
}

#[tokio::test]
async fn without_a_configured_token_there_is_never_detail() {
    let s = common::server().await;
    let (_, _, body) = get(&s, Some("")).await;
    assert_eq!(body, serde_json::json!({"status":"ok"}));
}

#[tokio::test]
async fn a_mail_server_that_does_not_answer_degrades() {
    let s = common::server_with(|c| {
        c.health_token = Some(TOKEN.into());
        c.smtp = Some(supersync_server::mail::Smtp {
            url: "smtp://127.0.0.1:1".into(),
            from: "SuperSync <files@example.com>".into(),
        });
    })
    .await;
    let (status, _, body) = get(&s, Some(TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "degraded", "{body}");
    let email = body["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == "email")
        .unwrap();
    assert_eq!(email["status"], "degraded");
    assert!(!email["detail"].as_str().unwrap().contains("127.0.0.1"));
}

#[tokio::test]
async fn without_the_database_it_is_down_and_quick() {
    let s = common::server_with(|c| c.health_token = Some(TOKEN.into())).await;
    s.state.db.close().await;
    let started = Instant::now();
    let (status, _, body) = get(&s, None).await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, serde_json::json!({"status":"down"}));
}
