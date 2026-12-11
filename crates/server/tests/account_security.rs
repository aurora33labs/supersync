//! Account protections: public links that end with their creator's access, password checks
//! before sensitive changes, the per-account cap on two-step codes, single-use reset codes and
//! notifications that stop naming what the recipient can no longer see.
mod common;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};
use supersync_server::admin;

const PASSWORD: &str = "a-long-test-password";

async fn project(s: &Server, token: &str, name: &str) -> String {
    s.ok("POST", "/projects", token, json!({"name": name}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn item(s: &Server, token: &str, project: &str, title: &str) -> String {
    s.ok(
        "POST",
        &format!("/projects/{project}/items"),
        token,
        note(title),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn user_id(s: &Server, token: &str) -> String {
    s.ok("GET", "/me", token, Value::Null).await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn share(s: &Server, token: &str, item: &str) -> String {
    s.ok("POST", &format!("/items/{item}/shares"), token, json!({}))
        .await["token"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn public(s: &Server, token: &str) -> StatusCode {
    s.call("GET", &format!("/public/shares/{token}"), "", Value::Null)
        .await
        .0
}

#[tokio::test]
async fn public_links_end_when_their_creator_loses_write_access() {
    let s = server().await;
    let root = s.login("root").await;
    let olga = s.account("olga").await;
    let eddie = s.account("eddie").await;
    let dana = s.account("dana").await;
    let p = project(&s, &olga, "Launch").await;
    s.join(&olga, &p, &eddie, "editor").await;
    s.join(&olga, &p, &dana, "editor").await;
    let spec = item(&s, &olga, &p, "Spec").await;
    let by_eddie = share(&s, &eddie, &spec).await;
    let by_dana = share(&s, &dana, &spec).await;
    let by_olga = share(&s, &olga, &spec).await;
    assert_eq!(public(&s, &by_eddie).await, StatusCode::OK);

    // Made a reader: the link stops; given write access back, it works again.
    let member = |role: &str| json!({"username":"eddie","role":role});
    s.ok(
        "PUT",
        &format!("/projects/{p}/members"),
        &olga,
        member("reader"),
    )
    .await;
    assert_eq!(public(&s, &by_eddie).await, StatusCode::NOT_FOUND);
    s.ok(
        "PUT",
        &format!("/projects/{p}/members"),
        &olga,
        member("editor"),
    )
    .await;
    assert_eq!(public(&s, &by_eddie).await, StatusCode::OK);
    // Removed from the project.
    let eddie_id = user_id(&s, &eddie).await;
    s.ok(
        "DELETE",
        &format!("/projects/{p}/members/{eddie_id}"),
        &olga,
        Value::Null,
    )
    .await;
    let (status, body) = s
        .call(
            "GET",
            &format!("/public/shares/{by_eddie}"),
            "",
            Value::Null,
        )
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::NOT_FOUND, json!("share_gone"))
    );

    // Deactivated by an administrator, then reactivated.
    let dana_id = user_id(&s, &dana).await;
    let disabled = |on: bool| json!({ "disabled": on });
    s.ok(
        "PATCH",
        &format!("/admin/users/{dana_id}"),
        &root,
        disabled(true),
    )
    .await;
    assert_eq!(public(&s, &by_dana).await, StatusCode::NOT_FOUND);
    s.ok(
        "PATCH",
        &format!("/admin/users/{dana_id}"),
        &root,
        disabled(false),
    )
    .await;
    assert_eq!(public(&s, &by_dana).await, StatusCode::OK);
    // A closed account takes its links with it.
    let dana = s.login("dana").await;
    s.ok("DELETE", "/me", &dana, json!({"password": PASSWORD}))
        .await;
    assert_eq!(public(&s, &by_dana).await, StatusCode::NOT_FOUND);
    // The owner's link is untouched throughout.
    assert_eq!(public(&s, &by_olga).await, StatusCode::OK);

    // Moved to a project its creator can't edit: the link follows the item's current project.
    let q = project(&s, &olga, "Archive").await;
    let fresh = s.account("fresh").await;
    s.join(&olga, &p, &fresh, "editor").await;
    let by_fresh = share(&s, &fresh, &spec).await;
    assert_eq!(public(&s, &by_fresh).await, StatusCode::OK);
    s.ok(
        "POST",
        &format!("/items/{spec}/move"),
        &olga,
        json!({ "project": q }),
    )
    .await;
    assert_eq!(public(&s, &by_fresh).await, StatusCode::NOT_FOUND);
    assert_eq!(public(&s, &by_olga).await, StatusCode::OK);
}

#[tokio::test]
async fn two_step_setup_needs_the_password() {
    let s = server().await;
    let sam = s.account("sam").await;
    let (status, body) = s
        .call(
            "POST",
            "/me/totp/setup",
            &sam,
            json!({"password":"not-the-password"}),
        )
        .await;
    assert_eq!(body["code"], "wrong_password", "{status}");
    let (status, _) = s.call("POST", "/me/totp/setup", &sam, json!({})).await;
    assert!(status.is_client_error(), "{status}");
    let setup = s
        .ok(
            "POST",
            "/me/totp/setup",
            &sam,
            json!({"password": PASSWORD}),
        )
        .await;
    let secret = setup["secret"].as_str().unwrap();
    let (status, body) = s
        .call(
            "POST",
            "/me/totp/enable",
            &sam,
            json!({"password":"not-the-password","code":totp(secret, 0)}),
        )
        .await;
    assert_eq!(body["code"], "wrong_password", "{status}");
    assert_eq!(s.ok("GET", "/me", &sam, Value::Null).await["totp"], false);
    s.ok(
        "POST",
        "/me/totp/enable",
        &sam,
        json!({"password": PASSWORD, "code": totp(secret, 0)}),
    )
    .await;
    assert_eq!(s.ok("GET", "/me", &sam, Value::Null).await["totp"], true);
}

fn totp(secret_b32: &str, offset: i64) -> String {
    use hmac::{KeyInit, Mac};
    let secret = data_encoding::BASE32_NOPAD
        .decode(secret_b32.as_bytes())
        .unwrap();
    let step = (chrono::Utc::now().timestamp() / 30 + offset) as u64;
    let mut mac = hmac::Hmac::<sha1::Sha1>::new_from_slice(&secret).unwrap();
    mac.update(&step.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let o = (h[19] & 0xf) as usize;
    format!(
        "{:06}",
        u32::from_be_bytes([h[o] & 0x7f, h[o + 1], h[o + 2], h[o + 3]]) % 1_000_000
    )
}

#[tokio::test]
async fn wrong_codes_are_capped_per_account_across_challenges() {
    let s = server().await;
    let sam = s.account("sam").await;
    let setup = s
        .ok(
            "POST",
            "/me/totp/setup",
            &sam,
            json!({"password": PASSWORD}),
        )
        .await;
    let secret = setup["secret"].as_str().unwrap().to_string();
    s.ok(
        "POST",
        "/me/totp/enable",
        &sam,
        json!({"password": PASSWORD, "code": totp(&secret, 0)}),
    )
    .await;
    let challenge = || async {
        let (status, body) = s
            .call(
                "POST",
                "/auth/login",
                "",
                json!({"username":"sam","password":PASSWORD}),
            )
            .await;
        (status, body["challenge"].as_str().map(str::to_string))
    };
    let (_, kept) = challenge().await;
    // Each correct password opens a new challenge with five tries, but ten wrong codes in all
    // lock two-step sign-in for the account.
    for _ in 0..2 {
        let (_, fresh) = challenge().await;
        for _ in 0..5 {
            let (_, body) = s
                .call(
                    "POST",
                    "/auth/mfa",
                    "",
                    json!({"challenge": fresh, "code": "000000"}),
                )
                .await;
            assert_eq!(body["code"], "wrong_code");
        }
    }
    let (status, body) = s
        .call(
            "POST",
            "/auth/mfa",
            "",
            json!({"challenge": kept, "code": totp(&secret, 1)}),
        )
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::TOO_MANY_REQUESTS, json!("rate_limited")),
        "even a right code waits"
    );
    let (status, body) = challenge().await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(body.is_none(), "no new challenges either");
    // Other accounts are unaffected.
    s.account("olga").await;
    let (status, _) = s
        .call(
            "POST",
            "/auth/login",
            "",
            json!({"username":"olga","password":PASSWORD}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

async fn reset(s: &Server, code: String) -> StatusCode {
    let body = json!({"code": code, "password": "another-long-password"});
    s.call("POST", "/auth/reset", "", body).await.0
}
async fn first_notification(s: &Server, token: &str) -> Value {
    s.ok("GET", "/notifications", token, Value::Null).await["items"][0].clone()
}

#[tokio::test]
async fn only_the_newest_reset_code_works_and_a_password_change_ends_it() {
    let s = server().await;
    let sam = s.account("sam").await;
    let first = admin::reset_code(&s.state, "sam").await.unwrap();
    let second = admin::reset_code(&s.state, "sam").await.unwrap();
    assert_eq!(
        reset(&s, first).await,
        StatusCode::BAD_REQUEST,
        "asking again cancels the earlier code"
    );
    // Changing the password ends a code sent before.
    s.ok(
        "POST",
        "/me/password",
        &sam,
        json!({"current": PASSWORD, "new": "changed-long-password"}),
    )
    .await;
    assert_eq!(reset(&s, second).await, StatusCode::BAD_REQUEST);
    let third = admin::reset_code(&s.state, "sam").await.unwrap();
    assert_eq!(reset(&s, third).await, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn notifications_stop_naming_what_the_recipient_cannot_see() {
    let s = server().await;
    let olga = s.account("olga").await;
    let eddie = s.account("eddie").await;
    let rita = s.account("rita").await;
    let p = project(&s, &olga, "Launch").await;
    let q = project(&s, &olga, "Secret plans").await;
    s.join(&olga, &p, &eddie, "editor").await;
    s.join(&olga, &p, &rita, "editor").await;
    let by_eddie = item(&s, &eddie, &p, "Eddie's draft").await;
    let by_rita = item(&s, &rita, &p, "Rita's draft").await;
    for item in [&by_eddie, &by_rita] {
        s.ok(
            "POST",
            &format!("/items/{item}/comments"),
            &olga,
            json!({"body":"Nice"}),
        )
        .await;
    }
    let n = first_notification(&s, &eddie).await;
    assert_eq!(
        (n["item_title"].clone(), n["project_name"].clone()),
        (json!("Eddie's draft"), json!("Launch"))
    );
    // Removed from the project: the item is still there, but its current title isn't shown.
    let eddie_id = user_id(&s, &eddie).await;
    s.ok(
        "DELETE",
        &format!("/projects/{p}/members/{eddie_id}"),
        &olga,
        Value::Null,
    )
    .await;
    let n = first_notification(&s, &eddie).await;
    assert!(
        n["item_title"].is_null() && n["project_name"].is_null(),
        "{n}"
    );
    // Moved to a project the recipient isn't in: neither the title nor the new project's name.
    s.ok(
        "POST",
        &format!("/items/{by_rita}/move"),
        &olga,
        json!({ "project": q }),
    )
    .await;
    let n = first_notification(&s, &rita).await;
    assert_eq!(n["item_id"], by_rita.as_str());
    assert!(
        n["item_title"].is_null() && n["project_name"].is_null(),
        "{n}"
    );
}
