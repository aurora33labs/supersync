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
    async fn session(&self) -> String {
        let (_, body) = self
            .call(
                "POST",
                "/auth/login",
                "",
                json!({"username":"alice","password":"a-long-test-password"}),
            )
            .await;
        body["token"].as_str().unwrap().to_string()
    }
    async fn token(&self, session: &str, project: Option<&str>, scope: &str) -> String {
        let (status, body) = self
            .call(
                "POST",
                "/tokens",
                session,
                json!({"project_id":project,"scope":scope,"label":"Claude"}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["token"].as_str().unwrap().to_string()
    }
    async fn rpc(&self, token: &str, method: &str, params: Value) -> (StatusCode, Value) {
        let r = self
            .http
            .post(format!("{}/mcp", self.url))
            .bearer_auth(token)
            .header("accept", "application/json, text/event-stream")
            .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
            .send()
            .await
            .unwrap();
        let status = r.status();
        (status, r.json().await.unwrap_or(Value::Null))
    }
    /// Calls a tool and returns (is_error, parsed JSON or raw text).
    async fn tool(&self, token: &str, name: &str, args: Value) -> (bool, Value) {
        let (status, body) = self
            .rpc(token, "tools/call", json!({"name":name,"arguments":args}))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let result = &body["result"];
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        (
            result["isError"].as_bool().unwrap_or(false),
            serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.into())),
        )
    }
    async fn drop_put(&self, command: &str, bytes: &'static [u8]) -> (StatusCode, Value) {
        let r = self
            .http
            .put(format!("{}/api/v1/drop", self.url))
            .header("x-supersync-ticket", ticket(command))
            .body(bytes)
            .send()
            .await
            .unwrap();
        let status = r.status();
        (status, r.json().await.unwrap_or(Value::Null))
    }
}
/// The ticket inside a command: the last quoted argument of an upload script, or the header
/// value of a download command.
fn ticket(command: &str) -> String {
    if command.starts_with("sh -c ") {
        return command.rsplit('\'').nth(1).unwrap().to_string();
    }
    command
        .split("x-supersync-ticket: ")
        .nth(1)
        .unwrap()
        .split('\'')
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn mcp_requires_a_bearer_token() {
    let s = server().await;
    let r = s
        .http
        .post(format!("{}/mcp", s.url))
        .header("accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    let (status, _) = s.rpc("not-a-token", "tools/list", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mcp_tools_publish_and_transfer_files() {
    let s = server().await;
    let session = s.session().await;
    let (_, a) = s
        .call("POST", "/projects", &session, json!({"name":"Alpha"}))
        .await;
    let (_, b) = s
        .call("POST", "/projects", &session, json!({"name":"Beta"}))
        .await;
    let (a, b) = (a["id"].as_str().unwrap(), b["id"].as_str().unwrap());
    let all = s.token(&session, None, "write").await;

    let (status, init) = s
        .rpc(
            &all,
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{init}");
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("prepare_upload")
    );
    let (_, tools) = s.rpc(&all, "tools/list", json!({})).await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for name in [
        "list_projects",
        "search_items",
        "prepare_upload",
        "download_link",
        "update_item",
        "set_status",
    ] {
        assert!(names.contains(&name), "{names:?}");
    }

    // A token without a project sees every project of its user.
    let (_, projects) = s.tool(&all, "list_projects", json!({})).await;
    assert_eq!(projects.as_array().unwrap().len(), 2);
    let (_, me) = s.tool(&all, "whoami", json!({})).await;
    assert_eq!(me["username"], "alice");
    assert_eq!(me["project_id"], Value::Null);

    let (err, note) = s
        .tool(
            &all,
            "create_note",
            json!({"project_id":b,"title":"Plan","body":"# Hola","tags":["ia"]}),
        )
        .await;
    assert!(!err, "{note}");
    let (err, msg) = s
        .tool(
            &all,
            "update_item",
            json!({"item_id":note["id"],"base_version":7,"body":"x"}),
        )
        .await;
    assert!(
        err && msg.as_str().unwrap().contains("current version is 1"),
        "{msg}"
    );
    let (err, v2) = s
        .tool(
            &all,
            "update_item",
            json!({"item_id":note["id"],"base_version":1,"body":"# Hola 2"}),
        )
        .await;
    assert!(!err && v2["version"] == 2, "{v2}");
    let (_, found) = s
        .tool(
            &all,
            "search_items",
            json!({"project_id":b,"query":"Hola 2"}),
        )
        .await;
    assert_eq!(found["items"][0]["id"], note["id"]);

    // Upload through a ticket; the ticket works once.
    let (err, prep) = s
        .tool(
            &all,
            "prepare_upload",
            json!({"project_id":a,"path":"./out/it's.txt","tags":["mcp"]}),
        )
        .await;
    assert!(!err, "{prep}");
    let command = prep["command"].as_str().unwrap();
    assert!(command.starts_with("sh -c '"), "{command}");
    assert!(
        command.contains(&format!(" sh './out/it'\\''s.txt' '{}' '", s.url)),
        "{command}"
    );
    let (status, up) = s.drop_put(command, b"first version").await;
    assert_eq!(status, StatusCode::OK, "{up}");
    assert_eq!(up["version"], 1);
    let (status, _) = s.drop_put(command, b"again").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A second upload with item_id replaces the same-named file in a new version.
    let item = up["item_id"].as_str().unwrap();
    let (err, msg) = s
        .tool(
            &all,
            "prepare_upload",
            json!({"project_id":a,"path":"it's.txt","item_id":item,"base_version":3}),
        )
        .await;
    assert!(err, "{msg}");
    let (_, prep) = s
        .tool(
            &all,
            "prepare_upload",
            json!({"project_id":a,"path":"it's.txt","item_id":item,"base_version":1}),
        )
        .await;
    let (status, up) = s
        .drop_put(prep["command"].as_str().unwrap(), b"second version")
        .await;
    assert_eq!(status, StatusCode::OK, "{up}");
    assert_eq!(up["version"], 2);
    let (_, rev) = s.tool(&all, "read_item", json!({"item_id":item})).await;
    assert_eq!(rev["attachments"].as_array().unwrap().len(), 1);
    assert_eq!(rev["origin"], "MCP");
    assert_eq!(rev["tags"], json!(["mcp"]));
    let file = rev["attachments"][0]["id"].as_str().unwrap();
    let (_, content) = s
        .tool(
            &all,
            "read_text_file",
            json!({"item_id":item,"version":2,"file_id":file}),
        )
        .await;
    assert_eq!(content["content"], "second version");

    let (_, old) = s
        .tool(&all, "read_item", json!({"item_id":item,"version":1}))
        .await;
    let old_file = old["attachments"][0]["id"].as_str().unwrap();
    assert_ne!(old_file, file);
    let (_, link_old) = s
        .tool(
            &all,
            "download_link",
            json!({"item_id":item,"version":1,"file_id":old_file}),
        )
        .await;
    let get = |command: &str| {
        s.http
            .get(format!("{}/api/v1/drop", s.url))
            .header("x-supersync-ticket", ticket(command))
            .send()
    };
    assert!(
        link_old["command"]
            .as_str()
            .unwrap()
            .starts_with("curl -fsS --no-clobber -o 'it'\\''s.txt'")
    );
    let r = get(link_old["command"].as_str().unwrap()).await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"first version");
    let r = get(link_old["command"].as_str().unwrap()).await.unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    // Narrower tokens keep their limits through MCP.
    let reader = s.token(&session, Some(a), "read").await;
    let (err, msg) = s
        .tool(
            &reader,
            "prepare_upload",
            json!({"project_id":a,"path":"x.txt"}),
        )
        .await;
    assert!(err, "{msg}");
    let (err, _) = s
        .tool(&reader, "search_items", json!({"project_id":b}))
        .await;
    assert!(err);
    let (_, projects) = s.tool(&reader, "list_projects", json!({})).await;
    assert_eq!(projects.as_array().unwrap().len(), 1);

    // Revoking a token voids the tickets it issued.
    let (_, prep) = s
        .tool(
            &all,
            "prepare_upload",
            json!({"project_id":a,"path":"late.txt"}),
        )
        .await;
    let (_, tokens) = s.call("GET", "/tokens", &session, Value::Null).await;
    let id = tokens
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["scope"] == "write")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.call("DELETE", &format!("/tokens/{id}"), &session, Value::Null)
        .await;
    let (status, _) = s.drop_put(prep["command"].as_str().unwrap(), b"late").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = s.rpc(&all, "tools/list", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

async fn upload_ticket(s: &Server, token: &str, project: &str, path: &str) -> String {
    let (err, prep) = s
        .tool(
            token,
            "prepare_upload",
            json!({"project_id":project,"path":path}),
        )
        .await;
    assert!(!err, "{prep}");
    ticket(prep["command"].as_str().unwrap())
}
async fn block(
    s: &Server,
    code: &str,
    offset: u64,
    total: u64,
    bytes: &'static [u8],
) -> (StatusCode, Value) {
    let r = s
        .http
        .put(format!("{}/api/v1/drop", s.url))
        .header("x-supersync-ticket", code)
        .header("upload-offset", offset.to_string())
        .header("upload-length", total.to_string())
        .body(bytes)
        .send()
        .await
        .unwrap();
    let status = r.status();
    (status, r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn chunked_drops_resume_and_finish_once() {
    let s = server().await;
    let session = s.session().await;
    let (_, project) = s
        .call("POST", "/projects", &session, json!({"name":"Blocks"}))
        .await;
    let p = project["id"].as_str().unwrap();
    let token = s.token(&session, Some(p), "write").await;
    let code = upload_ticket(&s, &token, p, "log.txt").await;
    let status = |code: String| {
        let http = s.http.clone();
        let url = format!("{}/api/v1/drop/status", s.url);
        async move {
            let r = http
                .get(url)
                .header("x-supersync-ticket", code)
                .send()
                .await
                .unwrap();
            (r.status(), r.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    assert_eq!(status(code.clone()).await.1["offset"], 0);
    // Blocks must start where the server is.
    let (st, body) = block(&s, &code, 5, 11, b"world").await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    let (st, body) = block(&s, &code, 0, 11, b"hello").await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["offset"], 5);
    assert_eq!(status(code.clone()).await.1["offset"], 5);
    // A repeated block is refused with the offset to continue from.
    let (st, body) = block(&s, &code, 0, 11, b"hello").await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "offset_mismatch");
    let (st, body) = block(&s, &code, 5, 12, b" world").await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{body}");
    let (st, done) = block(&s, &code, 5, 11, b" world").await;
    assert_eq!(st, StatusCode::OK, "{done}");
    assert_eq!(done["version"], 1);
    // The ticket ends with the last block.
    let (st, _) = block(&s, &code, 11, 11, b"!").await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(status(code).await.0, StatusCode::NOT_FOUND);
    let item = done["item_id"].as_str().unwrap();
    let (_, rev) = s.tool(&token, "read_item", json!({"item_id":item})).await;
    let file = rev["attachments"][0]["id"].as_str().unwrap();
    let (_, content) = s
        .tool(
            &token,
            "read_text_file",
            json!({"item_id":item,"version":1,"file_id":file}),
        )
        .await;
    assert_eq!(content["content"], "hello world");
}

/// Runs the real command an agent gets, with sh and curl, on a file larger than one block.
#[tokio::test]
async fn upload_command_sends_large_files_in_blocks() {
    let has = |tool: &str| {
        std::process::Command::new("sh")
            .args(["-c", &format!("command -v {tool}")])
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !has("curl") {
        eprintln!("curl not found; skipping");
        return;
    }
    let s = server().await;
    let session = s.session().await;
    let (_, project) = s
        .call("POST", "/projects", &session, json!({"name":"Big"}))
        .await;
    let p = project["id"].as_str().unwrap();
    let token = s.token(&session, Some(p), "write").await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big file.bin");
    let data: Vec<u8> = (0..9 * 1024 * 1024 + 123)
        .map(|i| (i % 251) as u8)
        .collect();
    std::fs::write(&path, &data).unwrap();
    let (err, prep) = s
        .tool(
            &token,
            "prepare_upload",
            json!({"project_id":p,"path":path.to_str().unwrap()}),
        )
        .await;
    assert!(!err, "{prep}");
    let command = prep["command"].as_str().unwrap().to_string();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("sh")
            .args(["-c", &command])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let last: Value = serde_json::from_str(stdout.trim().lines().last().unwrap()).unwrap();
    assert_eq!(last["size"], data.len());
    let expected = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(&data))
    };
    assert_eq!(last["sha256"], expected);
}
