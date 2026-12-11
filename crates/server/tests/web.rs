use reqwest::{StatusCode, header};
use serde_json::{Value, json};
use supersync_server::{Config, admin};

struct Server {
    _dir: tempfile::TempDir,
    url: String,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn server() -> Server {
    server_at(None).await
}
async fn server_at(public_url: Option<&str>) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("web");
    std::fs::create_dir_all(web.join("assets")).unwrap();
    std::fs::write(
        web.join("index.html"),
        "<!doctype html>\n<html>\n  <head>\n    <meta property=\"og:title\" content=\"SuperSync\" />\n    <title>SuperSync</title>\n  </head>\n</html>\n",
    )
    .unwrap();
    std::fs::write(web.join("assets/app-1234.js"), "console.log(1)").unwrap();
    let mut config = Config::new(dir.path().join("data"));
    config.web_dir = Some(web);
    config.public_url = public_url.map(String::from);
    let state = supersync_server::open(config).await.unwrap();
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
        task,
    }
}
fn session_cookie(response: &reqwest::Response) -> String {
    let set = response
        .headers()
        .get(header::SET_COOKIE)
        .expect("Set-Cookie")
        .to_str()
        .unwrap();
    assert!(set.contains("HttpOnly"));
    assert!(set.contains("SameSite=Strict"));
    assert!(set.contains("Secure"));
    set.split(';').next().unwrap().to_string()
}

#[tokio::test]
async fn web_login_uses_http_only_cookie() {
    let s = server().await;
    let http = reqwest::Client::new();
    let login = http
        .post(format!("{}/api/v1/auth/login", s.url))
        .header("X-SuperSync-Web", "1")
        .json(&json!({"username":"alice","password":"a-long-test-password"}))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let cookie = session_cookie(&login);
    let body: Value = login.json().await.unwrap();
    assert_eq!(body["token"], "", "web logins must not expose the token");
    assert_eq!(body["username"], "alice");

    // Reads work with the cookie alone.
    let me = http
        .get(format!("{}/api/v1/me", s.url))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);

    // Writes with the cookie need the web header (CSRF guard).
    let forged = http
        .post(format!("{}/api/v1/projects", s.url))
        .header(header::COOKIE, &cookie)
        .json(&json!({"name":"Forged"}))
        .send()
        .await
        .unwrap();
    assert_eq!(forged.status(), StatusCode::FORBIDDEN);
    let created = http
        .post(format!("{}/api/v1/projects", s.url))
        .header(header::COOKIE, &cookie)
        .header("X-SuperSync-Web", "1")
        .json(&json!({"name":"Web"}))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);

    // Logout revokes the session and clears the cookie.
    let logout = http
        .post(format!("{}/api/v1/auth/logout", s.url))
        .header(header::COOKIE, &cookie)
        .header("X-SuperSync-Web", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::NO_CONTENT);
    assert!(
        logout.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let after = http
        .get(format!("{}/api/v1/me", s.url))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn bearer_login_is_unchanged() {
    let s = server().await;
    let http = reqwest::Client::new();
    let login = http
        .post(format!("{}/api/v1/auth/login", s.url))
        .json(&json!({"username":"alice","password":"a-long-test-password"}))
        .send()
        .await
        .unwrap();
    assert!(login.headers().get(header::SET_COOKIE).is_none());
    let token = login.json::<Value>().await.unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!token.is_empty());
    let created = http
        .post(format!("{}/api/v1/projects", s.url))
        .bearer_auth(&token)
        .json(&json!({"name":"Cli"}))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
}

#[tokio::test]
async fn serves_web_ui_and_keeps_api_errors_json() {
    let s = server().await;
    let http = reqwest::Client::new();
    for path in ["/", "/projects/abc/items/def"] {
        let page = http.get(format!("{}{path}", s.url)).send().await.unwrap();
        assert_eq!(page.status(), StatusCode::OK, "{path}");
        assert!(
            page.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("default-src 'self'")
        );
        assert_eq!(page.headers()[header::CACHE_CONTROL], "no-cache");
        assert!(page.text().await.unwrap().contains("<title>SuperSync"));
    }
    let asset = http
        .get(format!("{}/assets/app-1234.js", s.url))
        .send()
        .await
        .unwrap();
    assert!(
        asset.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    let missing = http
        .get(format!("{}/api/v1/nope", s.url))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert_eq!(missing.json::<Value>().await.unwrap()["code"], "not_found");
    let health = http.get(format!("{}/health", s.url)).send().await.unwrap();
    assert_eq!(health.status(), StatusCode::OK);
}

async fn bearer_client(url: &str) -> (supersync_client::Client, String) {
    let session = supersync_client::Client::new(url, "")
        .unwrap()
        .login("alice".into(), "a-long-test-password".into())
        .await
        .unwrap();
    (
        supersync_client::Client::new(url, session.token.clone()).unwrap(),
        session.token,
    )
}
async fn publish_file(
    client: &supersync_client::Client,
    project: &str,
    dir: &std::path::Path,
    name: &str,
    data: &[u8],
) -> supersync_core::Published {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    let upload = client
        .upload(
            project,
            &path,
            &dir.join(format!("{name}.checkpoint")),
            &supersync_client::TransferControl::default(),
        )
        .await
        .unwrap();
    client
        .publish(
            project,
            &supersync_core::Publication {
                kind: "file".into(),
                title: name.into(),
                body: String::new(),
                tags: vec![],
                upload_ids: vec![upload],
                base_version: None,
                origin: None,
            },
            &hex::encode(name),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn catalog_covers_order_and_inline_files() {
    let s = server().await;
    let (client, token) = bearer_client(&s.url).await;
    let project: supersync_core::Project = client
        .call(
            reqwest::Method::POST,
            "/projects",
            Some(&json!({"name":"P"})),
        )
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let png = publish_file(&client, &project.id, dir.path(), "a.png", b"\x89PNG fake").await;
    let html = publish_file(
        &client,
        &project.id,
        dir.path(),
        "b.html",
        b"<script>alert(1)</script>",
    )
    .await;
    let svg = publish_file(
        &client,
        &project.id,
        dir.path(),
        "c.svg",
        b"<svg onload=alert(1)/>",
    )
    .await;

    // Newest first, with cover and file count; cursor continues below.
    let page: supersync_core::Page<supersync_core::ItemSummary> = client
        .call(
            reqwest::Method::GET,
            &format!("/projects/{}/items?order=desc&limit=2", project.id),
            None,
        )
        .await
        .unwrap();
    let ids: Vec<_> = page.items.iter().map(|i| i.id.clone()).collect();
    assert_eq!(ids, vec![svg.id.clone(), html.id.clone()]);
    let cover = page.items[0].cover.as_ref().unwrap();
    assert_eq!(cover.name, "c.svg");
    assert_eq!(page.items[0].files, 1);
    let rest: supersync_core::Page<supersync_core::ItemSummary> = client
        .call(
            reqwest::Method::GET,
            &format!(
                "/projects/{}/items?order=desc&cursor={}",
                project.id,
                page.next_cursor.unwrap()
            ),
            None,
        )
        .await
        .unwrap();
    assert_eq!(rest.items.len(), 1);
    assert_eq!(rest.items[0].id, png.id);

    let detail = |id: String| {
        let client = &client;
        async move {
            let r: supersync_core::Revision = client
                .call(reqwest::Method::GET, &format!("/items/{id}"), None)
                .await
                .unwrap();
            r.attachments[0].id.clone()
        }
    };
    let http = reqwest::Client::new();
    let token = &token;
    let get = |item: &str, file: String, range: Option<&str>| {
        let mut req = http
            .get(format!(
                "{}/api/v1/items/{item}/revisions/1/files/{file}?inline=1",
                s.url
            ))
            .bearer_auth(token);
        if let Some(r) = range {
            req = req.header(header::RANGE, r);
        }
        req.send()
    };
    // Allowed raster image: real type, inline, sandboxed, and ranges still work.
    let r = get(&png.id, detail(png.id.clone()).await, Some("bytes=0-3"))
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png");
    assert!(
        r.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("inline")
    );
    assert_eq!(r.headers()[header::CONTENT_SECURITY_POLICY], "sandbox");
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"\x89PNG");
    // HTML and SVG never render inline.
    for item in [&html.id, &svg.id] {
        let r = get(item, detail(item.clone()).await, None).await.unwrap();
        assert_eq!(
            r.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );
        assert!(
            r.headers()[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .starts_with("attachment")
        );
    }
}

#[tokio::test]
async fn public_link_pages_carry_preview_tags() {
    let s = server_at(Some("https://files.example.com")).await;
    let http = reqwest::Client::new();
    let token = http
        .post(format!("{}/api/v1/auth/login", s.url))
        .json(&json!({"username":"alice","password":"a-long-test-password"}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let call = |method: reqwest::Method, path: String, body: Value| {
        http.request(method, format!("{}/api/v1{path}", s.url))
            .bearer_auth(&token)
            .header("idempotency-key", uuid::Uuid::new_v4().to_string())
            .json(&body)
            .send()
    };
    let project: Value = call(
        reqwest::Method::POST,
        "/projects".into(),
        json!({"name":"Web"}),
    )
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let item: Value = call(
        reqwest::Method::POST,
        format!("/projects/{}/items", project["id"].as_str().unwrap()),
        json!({"kind":"note","title":"Launch <plan>","body":"Ship on \"Friday\".\n\nThen rest.","tags":[]}),
    )
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let item = item["id"].as_str().unwrap();
    let share = |body: Value| call(reqwest::Method::POST, format!("/items/{item}/shares"), body);
    let open: Value = share(json!({})).await.unwrap().json().await.unwrap();
    let page = http
        .get(format!("{}/s/{}", s.url, open["token"].as_str().unwrap()))
        .send()
        .await
        .unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    assert!(
        page.headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .is_some()
    );
    let html = page.text().await.unwrap();
    assert!(
        html.contains(r#"<meta property="og:title" content="Launch &lt;plan&gt;" />"#),
        "{html}"
    );
    assert!(
        html.contains(r#"content="Ship on &quot;Friday&quot;. Then rest.""#),
        "{html}"
    );
    assert!(
        !html.contains(r#"og:title" content="SuperSync""#),
        "generic tags go: {html}"
    );

    // A password-protected link gives nothing away; an unknown one is the plain app.
    let locked: Value = share(json!({"password":"a-long-share-password"}))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let html = http
        .get(format!("{}/s/{}", s.url, locked["token"].as_str().unwrap()))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        !html.contains("Launch") && html.contains("Shared from"),
        "{html}"
    );
    let html = http
        .get(format!("{}/s/unknown", s.url))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("<title>SuperSync</title>"));
}

#[tokio::test]
async fn downloads_revalidate_name_files_in_utf8_and_thumbnails_are_lossy() {
    let s = server().await;
    let (client, token) = bearer_client(&s.url).await;
    let project: supersync_core::Project = client
        .call(
            reqwest::Method::POST,
            "/projects",
            Some(&json!({"name":"P"})),
        )
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let png = |alpha: bool| {
        let mut out = std::io::Cursor::new(Vec::new());
        let img = image::RgbaImage::from_fn(300, 200, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8, {
                if alpha && x < 150 { 0 } else { 255 }
            }])
        });
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    };
    let photo = publish_file(
        &client,
        &project.id,
        dir.path(),
        "foto ñandú.png",
        &png(false),
    )
    .await;
    let cutout = publish_file(&client, &project.id, dir.path(), "recorte.png", &png(true)).await;
    let http = reqwest::Client::new();
    let file_of = |id: String| {
        let client = &client;
        async move {
            let r: supersync_core::Revision = client
                .call(reqwest::Method::GET, &format!("/items/{id}"), None)
                .await
                .unwrap();
            r.attachments[0].id.clone()
        }
    };
    let file = file_of(photo.id.clone()).await;
    let url = format!(
        "{}/api/v1/items/{}/revisions/1/files/{file}",
        s.url, photo.id
    );
    let r = http.get(&url).bearer_auth(&token).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(
        r.headers()[header::CONTENT_DISPOSITION],
        "attachment; filename=\"foto _and_.png\"; filename*=UTF-8''foto%20%C3%B1and%C3%BA.png"
    );
    assert_eq!(r.headers()[header::CACHE_CONTROL], "private, max-age=3600");
    let etag = r.headers()[header::ETAG].to_str().unwrap().to_string();
    // A matching ETag answers 304 without a body; a stale one gets the file.
    let r = http
        .get(&url)
        .bearer_auth(&token)
        .header(header::IF_NONE_MATCH, &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_MODIFIED);
    assert!(r.bytes().await.unwrap().is_empty());
    let r = http
        .get(&url)
        .bearer_auth(&token)
        .header(header::IF_NONE_MATCH, "\"other\"")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    // Revalidation still needs access.
    let r = http
        .get(&url)
        .header(header::IF_NONE_MATCH, &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

    // Photos get a small JPEG; images with transparency keep a lossless WebP.
    for (item, content_type) in [(&photo.id, "image/jpeg"), (&cutout.id, "image/webp")] {
        let file = file_of(item.clone()).await;
        let r = http
            .get(format!(
                "{}/api/v1/items/{item}/revisions/1/files/{file}/thumbnail",
                s.url
            ))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], content_type);
        let thumb = image::load_from_memory(&r.bytes().await.unwrap()).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (256, 171));
    }
}
