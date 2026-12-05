//! Connecting an MCP client the way the Claude apps do: discovery, registration, consent,
//! PKCE code exchange, refresh rotation and revocation; then the tools made for chat clients.
mod common;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const REDIRECT: &str = "https://claude.ai/api/mcp/auth_callback";

fn pkce() -> (String, String) {
    use sha2::Digest;
    let verifier = "a-verifier-that-is-long-enough-for-pkce-0123456789abcdef".to_string();
    let challenge =
        data_encoding::BASE64URL_NOPAD.encode(&sha2::Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}
async fn form(s: &Server, path: &str, fields: &[(&str, &str)]) -> (StatusCode, Value) {
    let r = s
        .http
        .post(format!("{}{path}", s.url))
        .form(fields)
        .send()
        .await
        .unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}
async fn mcp(s: &Server, token: &str, name: &str, args: Value) -> (StatusCode, Value) {
    let r = s
        .http
        .post(format!("{}/mcp", s.url))
        .bearer_auth(token)
        .header("accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
        .send()
        .await
        .unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn claude_style_connection_end_to_end() {
    let s = server_with(|c| c.public_url = Some("https://files.example.com".into())).await;
    // Unauthenticated /mcp points at the metadata.
    let r = s
        .http
        .post(format!("{}/mcp", s.url))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        r.headers()["www-authenticate"],
        "Bearer resource_metadata=\"https://files.example.com/.well-known/oauth-protected-resource\""
    );
    let resource: Value = s
        .http
        .get(format!("{}/.well-known/oauth-protected-resource", s.url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resource["resource"], "https://files.example.com/mcp");
    let meta: Value = s
        .http
        .get(format!("{}/.well-known/oauth-authorization-server", s.url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        meta["authorization_endpoint"],
        "https://files.example.com/oauth/authorize"
    );
    assert_eq!(meta["code_challenge_methods_supported"], json!(["S256"]));

    // Registration: only safe return addresses.
    let bad = s
        .http
        .post(format!("{}/api/v1/oauth/register", s.url))
        .json(&json!({"redirect_uris":["http://evil.example.com/cb"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    let reg: Value = s
        .http
        .post(format!("{}/api/v1/oauth/register", s.url))
        .json(&json!({"client_name":"Claude","redirect_uris":[REDIRECT]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let client = reg["client_id"].as_str().unwrap().to_string();

    // Consent by a signed-in person, for one project, with public links allowed.
    let olga = s.account("olga").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Content"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let info = s
        .ok(
            "GET",
            &format!("/oauth/client?client_id={client}&redirect_uri={REDIRECT}"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(
        (info["name"].clone(), info["redirect_host"].clone()),
        (json!("Claude"), json!("claude.ai"))
    );
    let (verifier, challenge) = pkce();
    let approve = |extra: Value| {
        let mut body = json!({"client_id":client,"redirect_uri":REDIRECT,"state":"xyz","code_challenge":challenge,"code_challenge_method":"S256","scope":"write","project_id":p,"can_share":true});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        body
    };
    let (status, _) = s
        .call(
            "POST",
            "/oauth/approve",
            &olga,
            approve(json!({"redirect_uri":"https://evil.example.com/cb"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let denied = s
        .ok(
            "POST",
            "/oauth/approve",
            &olga,
            approve(json!({"deny":true})),
        )
        .await;
    assert!(
        denied["redirect"]
            .as_str()
            .unwrap()
            .contains("error=access_denied")
    );
    let approved = s
        .ok("POST", "/oauth/approve", &olga, approve(json!({})))
        .await;
    let url = reqwest::Url::parse(approved["redirect"].as_str().unwrap()).unwrap();
    let param = |k: &str| {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.to_string())
    };
    assert_eq!(param("state").as_deref(), Some("xyz"));
    assert_eq!(param("iss").as_deref(), Some("https://files.example.com"));
    let code = param("code").unwrap();

    // The code needs the right verifier, and works once.
    let (status, body) = form(
        &s,
        "/api/v1/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("client_id", &client),
            (
                "code_verifier",
                "wrong-verifier-wrong-verifier-wrong-verifier-0000",
            ),
        ],
    )
    .await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::BAD_REQUEST, json!("invalid_grant"))
    );
    let approved = s
        .ok("POST", "/oauth/approve", &olga, approve(json!({})))
        .await;
    let code = reqwest::Url::parse(approved["redirect"].as_str().unwrap())
        .unwrap()
        .query_pairs()
        .find(|(n, _)| n == "code")
        .unwrap()
        .1
        .to_string();
    let (status, tokens) = form(
        &s,
        "/api/v1/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("client_id", &client),
            ("code_verifier", &verifier),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["scope"], "write share");
    let (status, _) = form(
        &s,
        "/api/v1/oauth/token",
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("client_id", &client),
            ("code_verifier", &verifier),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let access = tokens["access_token"].as_str().unwrap().to_string();

    // The access token works on /mcp, limited to the chosen project.
    let (status, listed) = mcp(&s, &access, "list_projects", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        listed["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Content")
    );
    let other = s
        .ok("POST", "/projects", &olga, json!({"name":"Private"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, refused) = mcp(&s, &access, "search_items", json!({"project_id": other})).await;
    assert_eq!(refused["result"]["isError"], true);

    // Refresh tokens rotate: the old one stops working.
    let refresh = tokens["refresh_token"].as_str().unwrap().to_string();
    let (status, next) = form(
        &s,
        "/api/v1/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh),
            ("client_id", &client),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = form(
        &s,
        "/api/v1/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh),
            ("client_id", &client),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The person sees the app and can disconnect it; its tokens stop at once.
    let grants = s.ok("GET", "/oauth/grants", &olga, Value::Null).await;
    assert_eq!(grants[0]["name"], "Claude");
    let tokens_list = s.ok("GET", "/tokens", &olga, Value::Null).await;
    assert!(
        tokens_list
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["label"] != "Claude"),
        "app tokens stay out of the token list"
    );
    s.ok(
        "DELETE",
        &format!("/oauth/grants/{}", grants[0]["id"].as_str().unwrap()),
        &olga,
        Value::Null,
    )
    .await;
    let (status, _) = mcp(
        &s,
        next["access_token"].as_str().unwrap(),
        "list_projects",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = form(
        &s,
        "/api/v1/oauth/token",
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", next["refresh_token"].as_str().unwrap()),
            ("client_id", &client),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// A tiny PNG made with the image crate, so the test needs no fixture file.
fn png() -> Vec<u8> {
    let img = image::RgbImage::from_fn(2000, 1000, |x, _| image::Rgb([(x % 255) as u8, 80, 160]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn chat_clients_view_files_and_get_public_urls() {
    let s = server_with(|c| c.public_url = Some("https://files.example.com".into())).await;
    let olga = s.account("olga").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Social"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let bytes = png();
    let created = s
        .ok(
            "POST",
            &format!("/projects/{p}/uploads"),
            &olga,
            json!({"name":"banner.png","size":bytes.len(),"sha256":"","media_type":"image/png"}),
        )
        .await;
    let upload = created["id"].as_str().unwrap().to_string();
    s.http
        .patch(format!("{}/api/v1/uploads/{upload}", s.url))
        .bearer_auth(&olga)
        .header("upload-offset", "0")
        .body(bytes.clone())
        .send()
        .await
        .unwrap();
    let sha = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(&bytes))
    };
    s.ok(
        "POST",
        &format!("/uploads/{upload}/finish"),
        &olga,
        json!({"sha256": sha}),
    )
    .await;
    let mut n = note("Launch post");
    n["upload_ids"] = json!([upload]);
    let item = s
        .ok("POST", &format!("/projects/{p}/items"), &olga, n)
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let file = s
        .ok("GET", &format!("/items/{item}"), &olga, Value::Null)
        .await["attachments"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // A plain agent token can look at the image…
    let agent = s.token(&olga, Some(&p), "write").await;
    let (_, seen) = mcp(
        &s,
        &agent,
        "view_file",
        json!({"item_id":item,"version":1,"file_id":file}),
    )
    .await;
    let content = &seen["result"]["content"];
    assert_eq!(content[0]["text"], "banner.png (2000×1000 px)");
    assert_eq!(content[1]["type"], "image");
    assert_eq!(content[1]["mimeType"], "image/jpeg");
    let jpeg = data_encoding::BASE64
        .decode(content[1]["data"].as_str().unwrap().as_bytes())
        .unwrap();
    let shown = image::load_from_memory(&jpeg).unwrap();
    assert_eq!((shown.width(), shown.height()), (1568, 784));
    // …but not make public links unless someone allowed it.
    let (_, refused) = mcp(&s, &agent, "public_file_link", json!({"item_id":item})).await;
    assert_eq!(refused["result"]["isError"], true);
    sqlx::query("UPDATE tokens SET can_share=1 WHERE label='agent'")
        .execute(&s.state.db)
        .await
        .unwrap();
    let (_, link) = mcp(
        &s,
        &agent,
        "public_file_link",
        json!({"item_id":item,"days":7}),
    )
    .await;
    // A preview for the chat: the details, a link to the page and a small thumbnail.
    let blocks = link["result"]["content"].clone();
    assert_eq!(blocks[1]["type"], "resource_link", "{blocks}");
    assert!(
        blocks[1]["uri"]
            .as_str()
            .unwrap()
            .starts_with("https://files.example.com/s/")
    );
    assert_eq!(blocks[2]["type"], "image");
    let thumb = data_encoding::BASE64
        .decode(blocks[2]["data"].as_str().unwrap().as_bytes())
        .unwrap();
    let thumb = image::load_from_memory(&thumb).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (512, 256));
    let link: Value = serde_json::from_str(blocks[0]["text"].as_str().unwrap()).unwrap();
    assert!(
        link["markdown"]
            .as_str()
            .unwrap()
            .contains("![banner.png](https://files.example.com/api/v1/public/shares/"),
        "{link}"
    );
    let url = link["files"][0]["url"].as_str().unwrap();
    assert!(
        url.starts_with("https://files.example.com/api/v1/public/shares/")
            && url.ends_with("?inline=1"),
        "{url}"
    );
    // The URL works without any credentials, as an image.
    let local = url.replace("https://files.example.com", &s.url);
    let r = reqwest::get(local).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.bytes().await.unwrap().len(), bytes.len());

    // Notes without files get a page too, which can follow the newest version.
    let note_id = s
        .ok(
            "POST",
            &format!("/projects/{p}/items"),
            &olga,
            note("Release notes"),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, page) = mcp(
        &s,
        &agent,
        "public_file_link",
        json!({"item_id":note_id,"latest":true}),
    )
    .await;
    let blocks = &page["result"]["content"];
    assert_eq!(page["result"]["isError"], false, "{page}");
    assert_eq!(
        blocks.as_array().unwrap().len(),
        2,
        "no thumbnail without an image"
    );
    let page: Value = serde_json::from_str(blocks[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(page["follows_latest"], true);
    assert_eq!(page["files"], json!([]));
    assert!(
        page["markdown"]
            .as_str()
            .unwrap()
            .starts_with("[Release notes](https://files.example.com/s/")
    );
}
