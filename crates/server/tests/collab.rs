//! Search, public links, comments, notifications and the security log.
mod common;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

async fn project(s: &Server, token: &str, name: &str) -> String {
    s.ok("POST", "/projects", token, json!({"name": name}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn publish(
    s: &Server,
    token: &str,
    project: &str,
    title: &str,
    body: &str,
    tags: Value,
) -> String {
    let mut n = note(title);
    n["body"] = json!(body);
    n["tags"] = tags;
    s.ok("POST", &format!("/projects/{project}/items"), token, n)
        .await["id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn search_ranks_titles_and_respects_access() {
    let s = server().await;
    let olga = s.account("olga").await;
    let sam = s.account("sam").await;
    let p = project(&s, &olga, "Marketing").await;
    let q = project(&s, &sam, "Private").await;
    publish(
        &s,
        &olga,
        &p,
        "Hero banner",
        "The new landing page.",
        json!(["design"]),
    )
    .await;
    publish(
        &s,
        &olga,
        &p,
        "Meeting notes",
        "We discussed the hero section and the canción.",
        json!([]),
    )
    .await;
    publish(
        &s,
        &sam,
        &q,
        "Hero secrets",
        "Only Sam sees this.",
        json!([]),
    )
    .await;

    let found = s.ok("GET", "/search?q=hero", &olga, Value::Null).await;
    let items = found["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{found}");
    assert_eq!(items[0]["title"], "Hero banner", "title matches rank first");
    assert!(
        items[0]["title_marked"]
            .as_str()
            .unwrap()
            .contains("\u{1}Hero\u{2}")
    );
    assert!(
        items[1]["snippet"]
            .as_str()
            .unwrap()
            .contains("\u{1}hero\u{2}")
    );
    assert_eq!(items[0]["project_name"], "Marketing");
    // Prefixes and accents: "canc" finds "canción", "cancion" too.
    for q in ["canc", "cancion"] {
        let found = s
            .ok("GET", &format!("/search?q={q}"), &olga, Value::Null)
            .await;
        assert_eq!(found["items"][0]["title"], "Meeting notes", "{q}");
    }
    // Filters, and operators are just words.
    let tagged = s
        .ok("GET", "/search?q=hero&tag=design", &olga, Value::Null)
        .await;
    assert_eq!(tagged["items"].as_array().unwrap().len(), 1);
    let odd = s
        .ok("GET", "/search?q=hero%20OR%20NEAR(", &olga, Value::Null)
        .await;
    assert!(odd["items"].as_array().unwrap().is_empty());
    // The catalog search uses the same index, and new versions are indexed.
    let catalog = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?q=landing"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(catalog["items"].as_array().unwrap().len(), 1);
    // A project token only searches its project.
    let token = s.token(&olga, Some(&p), "read").await;
    let (status, _) = s
        .call(
            "GET",
            &format!("/search?q=hero&project={q}"),
            &token,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn search_follows_edits_restores_and_deletions() {
    let s = server().await;
    let olga = s.account("olga").await;
    let p = project(&s, &olga, "Archive").await;
    let item = publish(&s, &olga, &p, "Report", "alpha draft", json!([])).await;
    let other = publish(&s, &olga, &p, "Other", "alpha too", json!([])).await;
    let hits = |q: &'static str| {
        let (s, olga) = (&s, &olga);
        async move {
            let found = s
                .ok("GET", &format!("/search?q={q}"), olga, Value::Null)
                .await;
            let mut ids: Vec<String> = found["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x["id"].as_str().unwrap().to_string())
                .collect();
            ids.sort();
            ids
        }
    };
    let rows = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM search")
            .fetch_one(&s.state.db)
            .await
            .unwrap()
    };
    let mut both = vec![item.clone(), other.clone()];
    both.sort();
    assert_eq!(hits("alpha").await, both);

    // A new version replaces the row instead of adding one.
    let mut changed = note("Report");
    changed["body"] = json!("bravo final");
    changed["base_version"] = json!(1);
    s.ok("POST", &format!("/items/{item}/revisions"), &olga, changed)
        .await;
    assert_eq!(hits("alpha").await, vec![other.clone()]);
    assert_eq!(hits("bravo").await, vec![item.clone()]);
    assert_eq!(rows().await, 2);
    s.ok(
        "POST",
        &format!("/items/{item}/restore"),
        &olga,
        json!({"version":1,"base_version":2}),
    )
    .await;
    assert_eq!(hits("alpha").await, both);
    assert!(hits("bravo").await.is_empty());
    let catalog = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?q=alpha"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(catalog["items"].as_array().unwrap().len(), 2);

    // Trashed items aren't found; deleted ones leave nothing behind.
    s.ok("DELETE", &format!("/items/{item}"), &olga, Value::Null)
        .await;
    assert_eq!(hits("alpha").await, vec![other.clone()]);
    s.ok("POST", &format!("/items/{item}/purge"), &olga, Value::Null)
        .await;
    assert_eq!(rows().await, 1);
    s.ok("DELETE", &format!("/projects/{p}"), &olga, Value::Null)
        .await;
    assert_eq!(rows().await, 0);
}

#[tokio::test]
async fn public_links_show_one_publication_until_revoked() {
    let s = server().await;
    let olga = s.account("olga").await;
    let p = project(&s, &olga, "Launch").await;
    let item = publish(&s, &olga, &p, "Press kit", "Version one", json!([])).await;
    let agent = s.token(&olga, Some(&p), "write").await;
    let (status, _) = s
        .call("POST", &format!("/items/{item}/shares"), &agent, json!({}))
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "agents don't publish to the open web"
    );

    let latest = s
        .ok("POST", &format!("/items/{item}/shares"), &olga, json!({}))
        .await;
    let fixed = s
        .ok(
            "POST",
            &format!("/items/{item}/shares"),
            &olga,
            json!({"version":1,"days":7}),
        )
        .await;
    let locked = s
        .ok(
            "POST",
            &format!("/items/{item}/shares"),
            &olga,
            json!({"password":"open sesame please"}),
        )
        .await;
    let public = |token: &Value| format!("/public/shares/{}", token["token"].as_str().unwrap());

    let view = s.ok("GET", &public(&latest), "", Value::Null).await;
    assert_eq!(view["title"], "Press kit");
    // A new version shows on "latest" links but not on fixed ones.
    let mut v2 = note("Press kit");
    v2["body"] = json!("Version two");
    v2["base_version"] = json!(1);
    s.ok("POST", &format!("/items/{item}/revisions"), &olga, v2)
        .await;
    assert_eq!(
        s.ok("GET", &public(&latest), "", Value::Null).await["body"],
        "Version two"
    );
    assert_eq!(
        s.ok("GET", &public(&fixed), "", Value::Null).await["body"],
        "Version one"
    );

    // Passwords unlock a key that later requests carry.
    let (status, body) = s.call("GET", &public(&locked), "", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "share_password");
    let (status, _) = s
        .call(
            "POST",
            &format!("{}/unlock", public(&locked)),
            "",
            json!({"password":"wrong"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let key = s
        .ok(
            "POST",
            &format!("{}/unlock", public(&locked)),
            "",
            json!({"password":"open sesame please"}),
        )
        .await;
    let view = s
        .ok(
            "GET",
            &format!(
                "{}?access={}",
                public(&locked),
                key["access"].as_str().unwrap()
            ),
            "",
            Value::Null,
        )
        .await;
    assert_eq!(view["body"], "Version two");

    // Owners see the links with their view counts, and revoking ends them.
    let list = s
        .ok("GET", &format!("/items/{item}/shares"), &olga, Value::Null)
        .await;
    assert_eq!(list.as_array().unwrap().len(), 3);
    s.ok(
        "DELETE",
        &format!("/shares/{}", latest["id"].as_str().unwrap()),
        &olga,
        Value::Null,
    )
    .await;
    let (status, body) = s.call("GET", &public(&latest), "", Value::Null).await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::NOT_FOUND, json!("share_gone"))
    );
    // Trashing the publication ends the others too.
    s.ok("DELETE", &format!("/items/{item}"), &olga, Value::Null)
        .await;
    let (status, _) = s.call("GET", &public(&fixed), "", Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let log = s.ok("GET", "/me/audit", &olga, Value::Null).await;
    assert!(
        log.as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "share_created")
    );
}

#[tokio::test]
async fn comments_mentions_and_notifications() {
    let s = server().await;
    let olga = s.account("olga").await;
    let eddie = s.account("eddie").await;
    let rita = s.account("rita").await;
    let p = project(&s, &olga, "Docs").await;
    s.join(&olga, &p, &eddie, "editor").await;
    s.join(&olga, &p, &rita, "reader").await;
    let item = publish(&s, &olga, &p, "Spec", "Draft", json!([])).await;

    // Readers can comment; read-only tokens can't.
    let read_token = s.token(&rita, Some(&p), "read").await;
    let (status, _) = s
        .call(
            "POST",
            &format!("/items/{item}/comments"),
            &read_token,
            json!({"body":"hi"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let c = s
        .ok(
            "POST",
            &format!("/items/{item}/comments"),
            &rita,
            json!({"body":"Looks good, @eddie can you check?"}),
        )
        .await;
    assert_eq!(c["author"], "rita");
    // Olga published it and hears about comments; Eddie was mentioned.
    let olga_n = s.ok("GET", "/notifications", &olga, Value::Null).await;
    assert_eq!(olga_n["unread"], 1);
    assert_eq!(olga_n["items"][0]["kind"], "comment");
    assert_eq!(olga_n["items"][0]["item_title"], "Spec");
    let eddie_n = s.ok("GET", "/notifications", &eddie, Value::Null).await;
    assert_eq!(eddie_n["items"][0]["kind"], "mention");
    let rita_n = s.ok("GET", "/notifications", &rita, Value::Null).await;
    assert_eq!(
        rita_n["unread"], 0,
        "nobody is told about their own comment"
    );

    // A new version by someone else tells the creator.
    let mut v2 = note("Spec");
    v2["base_version"] = json!(1);
    s.ok("POST", &format!("/items/{item}/revisions"), &eddie, v2)
        .await;
    let olga_n = s
        .ok("GET", "/notifications?unread=true", &olga, Value::Null)
        .await;
    assert_eq!(olga_n["unread"], 2);
    assert_eq!(olga_n["items"][0]["kind"], "revised");
    s.ok("POST", "/notifications/read", &olga, json!({})).await;
    assert_eq!(
        s.ok("GET", "/notifications", &olga, Value::Null).await["unread"],
        0
    );

    // Only authors edit; authors and owners delete.
    let id = c["id"].as_str().unwrap();
    let (status, _) = s
        .call(
            "PATCH",
            &format!("/comments/{id}"),
            &eddie,
            json!({"body":"x"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let edited = s
        .ok(
            "PATCH",
            &format!("/comments/{id}"),
            &rita,
            json!({"body":"Looks great"}),
        )
        .await;
    assert!(edited["edited_at"].is_string());
    let (status, _) = s
        .call("DELETE", &format!("/comments/{id}"), &eddie, Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    s.ok("DELETE", &format!("/comments/{id}"), &olga, Value::Null)
        .await;
    let list = s
        .ok(
            "GET",
            &format!("/items/{item}/comments"),
            &rita,
            Value::Null,
        )
        .await;
    assert!(list.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn security_log_records_sign_ins_and_admin_changes() {
    let s = server().await;
    let root = s.login("root").await;
    let sam = s.account("sam").await;
    let (status, _) = s
        .call(
            "POST",
            "/auth/login",
            "",
            json!({"username":"sam","password":"wrong-password-1"}),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let sam_id = s.ok("GET", "/me", &sam, Value::Null).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.ok(
        "PATCH",
        &format!("/admin/users/{sam_id}"),
        &root,
        json!({"admin":true}),
    )
    .await;
    let log = s
        .ok(
            "GET",
            &format!("/admin/audit?user={sam_id}"),
            &root,
            Value::Null,
        )
        .await;
    let actions: Vec<&str> = log["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert!(actions.contains(&"login_failed"), "{actions:?}");
    assert!(actions.contains(&"user_updated"), "{actions:?}");
    let (status, _) = s.call("GET", "/admin/audit", &sam, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "sam is an admin now");
    let mine = s.ok("GET", "/me/audit", &sam, Value::Null).await;
    assert!(
        mine.as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "login_failed")
    );
}

/// Upload `bytes` as `name` through the chunked API and return the upload id.
async fn upload(s: &Server, token: &str, project: &str, name: &str, bytes: Vec<u8>) -> String {
    let sha = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(&bytes))
    };
    let created = s
        .ok("POST", &format!("/projects/{project}/uploads"), token, json!({"name":name,"size":bytes.len(),"sha256":sha,"media_type":"application/octet-stream"}))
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
    s.ok("POST", &format!("/uploads/{id}/finish"), token, Value::Null)
        .await;
    id
}

#[tokio::test]
async fn zip_move_and_retag() {
    let s = server().await;
    let root = s.login("root").await;
    let a = project(&s, &root, "Alpha").await;
    let b = project(&s, &root, "Beta").await;
    let one = upload(&s, &root, &a, "photo.png", vec![1; 1000]).await;
    let two = upload(&s, &root, &a, "photo.png", vec![2; 20]).await;
    let mut n = note("Assets/2026");
    n["body"] = json!("Read me");
    n["upload_ids"] = json!([one, two]);
    let item = s
        .ok("POST", &format!("/projects/{a}/items"), &root, n)
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let other = publish(&s, &root, &a, "Notes", "Plain text", json!(["x"])).await;

    let fetch = |path: String| {
        let s = &s;
        let root = root.clone();
        async move {
            let r = s
                .http
                .get(format!("{}/api/v1{path}", s.url))
                .bearer_auth(root)
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::OK);
            assert_eq!(r.headers()["content-type"], "application/zip");
            let length: usize = r.headers()["content-length"]
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            let bytes = r.bytes().await.unwrap().to_vec();
            assert_eq!(bytes.len(), length, "Content-Length matches the stream");
            zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap()
        }
    };
    let mut archive = fetch(format!("/items/{item}/revisions/1/zip")).await;
    let mut names: Vec<String> = archive
        .file_names()
        .map(|n| n.unwrap().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["README.md", "photo (2).png", "photo.png"]);
    let mut photo = archive.by_name("photo.png").unwrap();
    let mut data = vec![];
    std::io::Read::read_to_end(&mut photo, &mut data).unwrap();
    assert_eq!(data, vec![1; 1000]);
    drop(photo);
    let archive = fetch(format!("/projects/{a}/zip?items={item},{other}")).await;
    let mut names: Vec<String> = archive
        .file_names()
        .map(|n| n.unwrap().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Assets_2026/README.md",
            "Assets_2026/photo (2).png",
            "Assets_2026/photo.png",
            "Notes/README.md"
        ]
    );

    // Bulk tags make a new version only where something changes.
    let changed = s
        .ok(
            "POST",
            &format!("/projects/{a}/tags"),
            &root,
            json!({"items":[item, other],"add":["final"],"remove":["x"]}),
        )
        .await;
    assert_eq!(changed["changed"], 2);
    let again = s
        .ok(
            "POST",
            &format!("/projects/{a}/tags"),
            &root,
            json!({"items":[item, other],"add":["final"]}),
        )
        .await;
    assert_eq!(again["changed"], 0);
    let rev = s
        .ok("GET", &format!("/items/{item}"), &root, Value::Null)
        .await;
    assert_eq!(
        (rev["version"].clone(), rev["tags"].clone()),
        (json!(2), json!(["final"]))
    );
    assert_eq!(rev["attachments"].as_array().unwrap().len(), 2);

    // Moving keeps versions and files, and the item leaves the old project.
    s.ok(
        "POST",
        &format!("/items/{item}/move"),
        &root,
        json!({"project":b}),
    )
    .await;
    let left = s
        .ok("GET", &format!("/projects/{a}/items"), &root, Value::Null)
        .await;
    assert_eq!(left["items"].as_array().unwrap().len(), 1);
    let moved = s
        .ok(
            "GET",
            &format!("/items/{item}/revisions/1"),
            &root,
            Value::Null,
        )
        .await;
    assert_eq!(moved["project_id"], b);
    let file = moved["attachments"][0]["id"].as_str().unwrap();
    let r = s
        .http
        .get(format!(
            "{}/api/v1/items/{item}/revisions/1/files/{file}",
            s.url
        ))
        .bearer_auth(&root)
        .send()
        .await
        .unwrap();
    assert_eq!(r.bytes().await.unwrap().len(), 1000);
    let found = s
        .ok(
            "GET",
            &format!("/search?q=assets&project={b}"),
            &root,
            Value::Null,
        )
        .await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1);

    // A project limit stops uploads that would pass it.
    let usage = s
        .ok("GET", &format!("/projects/{b}/usage"), &root, Value::Null)
        .await;
    assert_eq!(usage["used_bytes"], 1020);
    s.ok(
        "PATCH",
        &format!("/admin/projects/{b}"),
        &root,
        json!({"quota_bytes":1500}),
    )
    .await;
    let (status, body) = s
        .call("POST", &format!("/projects/{b}/uploads"), &root, json!({"name":"big.bin","size":600,"sha256":"","media_type":"application/octet-stream"}))
        .await;
    assert_eq!(
        (status, body["code"].clone()),
        (StatusCode::INSUFFICIENT_STORAGE, json!("project_full"))
    );
    let projects = s.ok("GET", "/admin/projects", &root, Value::Null).await;
    assert!(
        projects
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["quota_bytes"] == 1500)
    );
}

fn code(secret_b32: &str, offset: i64) -> String {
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
async fn two_step_sign_in() {
    let s = server().await;
    let sam = s.account("sam").await;
    let setup = s
        .ok(
            "POST",
            "/me/totp/setup",
            &sam,
            json!({"password":"a-long-test-password"}),
        )
        .await;
    let secret = setup["secret"].as_str().unwrap().to_string();
    assert!(
        setup["qr_svg"].as_str().unwrap().starts_with("<?xml")
            || setup["qr_svg"].as_str().unwrap().contains("<svg")
    );
    assert!(
        setup["uri"]
            .as_str()
            .unwrap()
            .starts_with("otpauth://totp/SuperSync:sam?secret=")
    );
    let (status, _) = s
        .call(
            "POST",
            "/me/totp/enable",
            &sam,
            json!({"password":"a-long-test-password","code":"000000"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Kept so the replay below sends the same code even if a 30-second step passes meanwhile.
    let used = code(&secret, 0);
    let enabled = s
        .ok(
            "POST",
            "/me/totp/enable",
            &sam,
            json!({"password":"a-long-test-password","code": used}),
        )
        .await;
    let recovery: Vec<String> = serde_json::from_value(enabled["recovery_codes"].clone()).unwrap();
    assert_eq!(recovery.len(), 10);
    assert_eq!(s.ok("GET", "/me", &sam, Value::Null).await["totp"], true);

    // The password alone now only opens a challenge.
    let login = |s: &Server| {
        let http = s.http.clone();
        let url = format!("{}/api/v1/auth/login", s.url);
        async move {
            let r = http
                .post(url)
                .json(&json!({"username":"sam","password":"a-long-test-password"}))
                .send()
                .await
                .unwrap();
            r.json::<Value>().await.unwrap()
        }
    };
    let first = login(&s).await;
    assert_eq!(first["mfa_required"], true);
    assert!(first["token"].is_null());
    let challenge = first["challenge"].as_str().unwrap();
    // The code used to enable can't be replayed; the next one works.
    let (status, body) = s
        .call(
            "POST",
            "/auth/mfa",
            "",
            json!({"challenge":challenge,"code":used}),
        )
        .await;
    assert_eq!(body["code"], "wrong_code", "{status}");
    let session = s
        .ok(
            "POST",
            "/auth/mfa",
            "",
            json!({"challenge":challenge,"code":code(&secret, 1)}),
        )
        .await;
    assert!(session["token"].as_str().unwrap().starts_with("ss_ses_"));
    let (status, _) = s
        .call(
            "POST",
            "/auth/mfa",
            "",
            json!({"challenge":challenge,"code":code(&secret, 1)}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a challenge is single-use");

    // Recovery codes work once, in any case and spacing.
    let second = login(&s).await;
    let challenge = second["challenge"].as_str().unwrap();
    let typed = recovery[0].to_uppercase().replace('-', " ");
    s.ok(
        "POST",
        "/auth/mfa",
        "",
        json!({"challenge":challenge,"code":typed}),
    )
    .await;
    let third = login(&s).await;
    let (status, _) = s
        .call(
            "POST",
            "/auth/mfa",
            "",
            json!({"challenge":third["challenge"],"code":recovery[0]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Five wrong answers end a challenge.
    let fourth = login(&s).await;
    for _ in 0..5 {
        s.call(
            "POST",
            "/auth/mfa",
            "",
            json!({"challenge":fourth["challenge"],"code":"111111"}),
        )
        .await;
    }
    let (status, body) = s
        .call(
            "POST",
            "/auth/mfa",
            "",
            json!({"challenge":fourth["challenge"],"code":recovery[1]}),
        )
        .await;
    assert_eq!(body["code"], "mfa_expired", "{status}");

    // Turning it off needs the password and a code.
    let token = session["token"].as_str().unwrap();
    let (status, _) = s
        .call(
            "POST",
            "/me/totp/disable",
            token,
            json!({"password":"a-long-test-password","code":"123456"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    s.ok(
        "POST",
        "/me/totp/disable",
        token,
        json!({"password":"a-long-test-password","code":recovery[2]}),
    )
    .await;
    assert!(login(&s).await["token"].is_string());
}

#[tokio::test]
async fn projects_get_a_colour_an_icon_and_a_cover() {
    let s = server().await;
    let olga = s.account("olga").await;
    let sam = s.account("sam").await;
    let p = project(&s, &olga, "Launch").await;
    s.join(&olga, &p, &sam, "editor").await;

    let changed = s
        .ok(
            "PATCH",
            &format!("/projects/{p}"),
            &olga,
            json!({"color":"#3366FF","icon":"orbit"}),
        )
        .await;
    assert_eq!(changed["name"], "Launch", "absent fields stay");
    assert_eq!(changed["color"], "#3366ff");
    assert_eq!(changed["icon"], "orbit");
    assert_eq!(changed["cover"], 0);
    for bad in [json!({"color":"blue"}), json!({"icon":"unicorn"})] {
        let (status, _) = s.call("PATCH", &format!("/projects/{p}"), &olga, bad).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (status, _) = s
        .call(
            "PATCH",
            &format!("/projects/{p}"),
            &sam,
            json!({"icon":"wave"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "only the owner");

    let cover = |token: &str, body: Vec<u8>| {
        s.http
            .put(format!("{}/api/v1/projects/{p}/cover", s.url))
            .bearer_auth(token.to_string())
            .body(body)
            .send()
    };
    let img = image::RgbImage::from_fn(1600, 900, |x, _| image::Rgb([(x % 255) as u8, 90, 200]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    assert_eq!(
        cover(&sam, png.get_ref().clone()).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        cover(&olga, b"not an image".to_vec())
            .await
            .unwrap()
            .status(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
    let r = cover(&olga, png.into_inner()).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.json::<Value>().await.unwrap()["cover"], 1);

    // Members see it; it is resized and stays out of the project's storage.
    let r = s
        .http
        .get(format!("{}/api/v1/projects/{p}/cover", s.url))
        .bearer_auth(&sam)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()["content-type"], "image/webp");
    let webp = image::load_from_memory(&r.bytes().await.unwrap()).unwrap();
    assert!(webp.width() <= 640 && webp.height() <= 640);
    let usage = s
        .ok("GET", &format!("/projects/{p}/usage"), &olga, Value::Null)
        .await;
    assert_eq!(usage["used_bytes"], 0, "{usage}");
    let listed = s.ok("GET", "/projects", &sam, Value::Null).await;
    assert_eq!(listed[0]["cover"], 1);
    assert_eq!(listed[0]["icon"], "orbit");

    let cleared = s
        .ok(
            "PATCH",
            &format!("/projects/{p}"),
            &olga,
            json!({"color":"","icon":""}),
        )
        .await;
    assert!(cleared.get("color").is_none() && cleared.get("icon").is_none());
    let removed = s
        .ok(
            "DELETE",
            &format!("/projects/{p}/cover"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(removed["cover"], 0);
    let (status, _) = s
        .call("GET", &format!("/projects/{p}/cover"), &olga, Value::Null)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn find_people_by_name_and_rename_accounts() {
    let s = server().await;
    let olga = s.account("olga").await;
    let samuel = s.account("samuel").await;
    s.account("sam_k").await;
    let root = s.login("root").await;
    s.ok(
        "PATCH",
        "/me",
        &samuel,
        json!({"display_name":"Samuel Ortega"}),
    )
    .await;

    // Everyone on the server can be found by username or name; emails never show.
    let found = s.ok("GET", "/users?q=sam", &olga, Value::Null).await;
    let names: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["sam_k", "samuel"], "{found}");
    assert!(found[0].get("email").is_none());
    let by_name = s.ok("GET", "/users?q=ortega", &olga, Value::Null).await;
    assert_eq!(by_name[0]["username"], "samuel");
    let literal = s.ok("GET", "/users?q=_", &olga, Value::Null).await;
    assert_eq!(
        literal.as_array().unwrap().len(),
        1,
        "_ is not a wildcard: {literal}"
    );
    let agent = s.token(&olga, None, "read").await;
    let (status, _) = s.call("GET", "/users?q=sam", &agent, Value::Null).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "people only");

    // Owners add anyone, without sharing a project first.
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Launch"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.ok(
        "PUT",
        &format!("/projects/{p}/members"),
        &olga,
        json!({"username":"samuel","role":"editor"}),
    )
    .await;

    // Renaming yourself keeps memberships; taken names are refused, ignoring case.
    let (status, body) = s
        .call("PATCH", "/me", &samuel, json!({"username":"OLGA"}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, _) = s
        .call("PATCH", "/me", &samuel, json!({"username":"a b"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let me = s
        .ok("PATCH", "/me", &samuel, json!({"username":"sortega"}))
        .await;
    assert_eq!(me["username"], "sortega");
    let members = s
        .ok("GET", &format!("/projects/{p}/members"), &olga, Value::Null)
        .await;
    assert!(members.to_string().contains("sortega"), "{members}");
    s.login("sortega").await;

    // An administrator edits someone else's name, username and email.
    let users = s.ok("GET", "/admin/users", &root, Value::Null).await;
    let id = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "sam_k")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.ok(
        "PATCH",
        &format!("/admin/users/{id}"),
        &root,
        json!({"display_name":"Sam K.","username":"samk","email":"samk@example.com"}),
    )
    .await;
    let users = s.ok("GET", "/admin/users", &root, Value::Null).await;
    let sam = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == id)
        .unwrap();
    assert_eq!(sam["username"], "samk");
    assert_eq!(sam["display_name"], "Sam K.");
    assert_eq!(sam["email"], "samk@example.com");
    assert_eq!(sam["email_verified"], false);
    let log = s.ok("GET", "/admin/audit", &root, Value::Null).await;
    assert!(log.to_string().contains("username_changed"), "{log}");
}
