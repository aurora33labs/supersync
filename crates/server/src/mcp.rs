//! Remote MCP endpoint (`/mcp`) for agents, plus the one-shot tickets (`/api/v1/drop`)
//! that move file bytes outside the model's context.
use super::auth::Caller;
use super::transfers::{capacity_error, inline_type, partial_path};
use super::*;
use axum::{
    body::Body,
    extract::{FromRequestParts, Path, Query, Request, State as ExtractState},
    http::{HeaderMap, header, request::Parts},
    middleware::Next,
};
use futures_util::StreamExt;
use rmcp::{
    ErrorData,
    handler::server::{router::tool::ToolRouter, tool::Extension, wrapper::Parameters},
    model::*,
    tool, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
    },
};
use schemars::JsonSchema;
use sqlx::Row;
use supersync_core::CHUNK_SIZE;
use supersync_core::Publication;
use tokio::io::AsyncWriteExt;

const TICKET_HEADER: &str = "x-supersync-ticket";
const TICKET_SECONDS: i64 = 3600;
const TEXT_LIMIT: u64 = 256 * 1024;
const INSTRUCTIONS: &str = "SuperSync stores files, notes and results per project, with versions.\n\
1. Call list_projects to get the project_id (names are not ids).\n\
2. Before publishing, use search_items to check whether it already exists; if it does, publish a new version instead of a duplicate.\n\
3. Local files: call prepare_upload with the path and run the returned command in a POSIX shell (sh, bash, zsh, Git Bash). \
It sends the file in 8 MiB blocks with curl; if it stops, run the same command again and it carries on. \
Never paste the content of a binary file into a tool. With item_id and base_version the upload creates a new version \
and replaces the file with the same name.\n\
4. Text: create_note publishes Markdown directly; update_item changes title, text or tags with version control \
(if it says the version changed, read it again with read_item and merge).\n\
5. Workflow: every project has a workflow (list_projects shows its statuses, each with a category: todo, active, done \
or closed). search_items with stage=\"open\" lists what is still to do (todo + active), with status=\"<name>\" one status. \
set_status moves publications to a status by name (it does not create a version) and can leave a comment, e.g. the link \
where it was scheduled or published. Use the project's own status names; never encode statuses as tags.\n\
6. Reading: read_item returns the text and the file list; view_file shows you an image or text file directly; \
download_link returns a curl command to download any file. public_file_link makes a public link to a note or its files \
with a preview (page URL, Markdown with the images, a thumbnail), for people without an account or services that fetch \
media by URL (social schedulers such as Buffer). list_comments and add_comment read and write the discussion of a \
publication; paste a public link in a comment when someone should see the result.\n\
Tickets from prepare_upload and download_link work once, for one hour (uploads stay valid while blocks keep arriving).";

fn tool_error(message: impl Into<String>) -> ErrorData {
    ErrorData::invalid_params(message.into(), None)
}
fn reply<T: Serialize>(value: Result<T>) -> std::result::Result<CallToolResult, ErrorData> {
    Ok(
        match value.and_then(|v| Ok(serde_json::to_string_pretty(&v)?)) {
            Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            // API errors go back to the model as tool output it can act on.
            Err(Error(_, _, message)) => CallToolResult::error(vec![ContentBlock::text(message)]),
        },
    )
}
fn caller(parts: &Parts) -> std::result::Result<Caller, ErrorData> {
    parts
        .extensions
        .get::<Caller>()
        .cloned()
        .ok_or_else(|| tool_error("Not authenticated"))
}
/// Base URL the agent can reach: the configured public URL, else what the request reports
/// (forwarded headers only from a trusted proxy).
pub(crate) fn public_url(s: &State, parts: &Parts) -> String {
    if let Some(url) = &s.config.public_url {
        return url.clone();
    }
    let get = |name: &str| parts.headers.get(name).and_then(|h| h.to_str().ok());
    let trusted = super::guard::proxy_trusted(parts, s);
    let forwarded = |name: &str| if trusted { get(name) } else { None };
    let host = forwarded("x-forwarded-host")
        .or_else(|| get("host"))
        .unwrap_or("127.0.0.1:8787");
    let local =
        host.starts_with("127.") || host.starts_with("localhost") || host.starts_with("[::1]");
    let proto = forwarded("x-forwarded-proto").unwrap_or(if local { "http" } else { "https" });
    format!("{proto}://{host}")
}
/// A stored name as a plain file name in the current directory, never a path.
fn local_name(name: &str) -> String {
    match name.rsplit(['/', '\\']).next().map(str::trim) {
        Some(n) if !n.is_empty() && n != "." && n != ".." => n.to_string(),
        _ => "file".into(),
    }
}
/// Single-quoted for POSIX shells.
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Shell command that uploads `path` in blocks: it asks the server how much already arrived,
/// so running it again after an interruption carries on instead of starting over. The path,
/// URL and ticket travel as quoted arguments, never inside the script.
fn upload_command(path: &str, server: &str, code: &str) -> String {
    const SCRIPT: &str = r#"f=$1; u=$2/api/v1/drop; h="x-supersync-ticket: $3"; n=$(wc -c < "$f" | tr -d ' ') || exit 1; [ "$n" -gt 0 ] || { echo "empty file" >&2; exit 1; }; o=$(curl -fsS -H "$h" "$u/status" | sed -n 's/.*"offset":\([0-9]*\).*/\1/p'); o=${o:-0}; while [ "$o" -lt "$n" ]; do c=$((n - o)); [ "$c" -gt 8388608 ] && c=8388608; tail -c +$((o + 1)) "$f" | head -c "$c" | curl -fsS -X PUT --data-binary @- -H "$h" -H "Upload-Offset: $o" -H "Upload-Length: $n" "$u" || exit 1; echo; o=$((o + c)); done"#;
    format!(
        "sh -c {} sh {} {} {}",
        quote(SCRIPT),
        quote(path),
        quote(server),
        quote(code)
    )
}

#[derive(Serialize, Deserialize)]
struct UploadTicket {
    project: String,
    name: String,
    kind: String,
    title: Option<String>,
    body: Option<String>,
    tags: Option<Vec<String>>,
    item: Option<String>,
    base_version: Option<i64>,
}
#[derive(Serialize, Deserialize)]
struct DownloadTicket {
    item: String,
    version: i64,
    file: String,
}
async fn issue(
    s: &State,
    caller: &Caller,
    kind: &str,
    payload: impl Serialize,
) -> Result<(String, i64)> {
    let code = secret();
    let expires = Utc::now().timestamp() + TICKET_SECONDS;
    sqlx::query("INSERT INTO tickets(hash,token_hash,kind,payload,expires_at) VALUES (?,?,?,?,?)")
        .bind(hash(&code))
        .bind(&caller.token_hash)
        .bind(kind)
        .bind(serde_json::to_string(&payload)?)
        .bind(expires)
        .execute(&s.db)
        .await?;
    Ok((code, expires))
}
fn invalid_ticket() -> Error {
    Error(
        StatusCode::NOT_FOUND,
        "invalid_ticket",
        "Invalid, used or expired ticket; request a new one".into(),
    )
}
/// Consumes a ticket and returns the token that issued it; revoking that token voids its tickets.
fn ticket_code(headers: &HeaderMap) -> Result<&str> {
    headers
        .get(TICKET_HEADER)
        .and_then(|h| h.to_str().ok())
        .filter(|c| c.len() <= 128)
        .ok_or_else(invalid_ticket)
}
async fn take<T: serde::de::DeserializeOwned>(
    s: &State,
    headers: &HeaderMap,
    kind: &str,
) -> Result<(Caller, T)> {
    let code = ticket_code(headers)?;
    let r = sqlx::query(
        "DELETE FROM tickets WHERE hash=? AND kind=? AND expires_at>? RETURNING token_hash,payload",
    )
    .bind(hash(code))
    .bind(kind)
    .bind(Utc::now().timestamp())
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(invalid_ticket)?;
    let caller = Caller::by_hash(s, r.get("token_hash")).await?;
    Ok((
        caller,
        serde_json::from_str(&r.get::<String, _>("payload"))?,
    ))
}

/// Bytes stop arriving for this long and the transfer is dropped, so slow clients can't hold it open.
const IDLE_SECONDS: u64 = 60;
fn length_required() -> Error {
    Error(
        StatusCode::LENGTH_REQUIRED,
        "length_required",
        "Missing Content-Length; upload with curl -T".into(),
    )
}
fn header_u64(headers: &HeaderMap, name: &str) -> Option<u64> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
}

/// `PUT /api/v1/drop`: stores the body of an upload ticket and publishes it. A plain request
/// carries the whole file; with `Upload-Offset` and `Upload-Length` the file arrives in blocks of
/// up to 8 MiB (proxies often cap request bodies), and the ticket stays valid until the last one.
pub async fn drop_upload(
    ExtractState(s): ExtractState<State>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>> {
    match header_u64(&headers, "upload-offset") {
        Some(offset) => drop_block(s, &headers, offset, body).await,
        None => drop_whole(s, &headers, body).await,
    }
}
async fn drop_whole(s: State, headers: &HeaderMap, body: Body) -> Result<Json<serde_json::Value>> {
    let size = header_u64(headers, header::CONTENT_LENGTH.as_str()).ok_or_else(length_required)?;
    let (caller, t): (Caller, UploadTicket) = take(&s, headers, "upload").await?;
    caller.role(&s, &t.project, true).await?;
    if size == 0 || size > s.config.max_file_size {
        return Err(Error::bad("The file is empty or larger than the limit"));
    }
    let upload = new_drop_upload(&s, &caller, &t, size).await?;
    let result = receive(&s, &upload, 0, size, size, body).await;
    if let Err(e) = result {
        discard(&s, &upload).await?;
        return Err(e);
    }
    complete_drop(&s, caller, t, upload, size).await
}
/// One block of a chunked drop. Blocks must arrive in order; a repeated or missing one gets 409
/// with the offset the server has, so the client can carry on from there.
async fn drop_block(
    s: State,
    headers: &HeaderMap,
    offset: u64,
    body: Body,
) -> Result<Json<serde_json::Value>> {
    let total = header_u64(headers, "upload-length")
        .ok_or_else(|| Error::bad("Missing Upload-Length (the size of the whole file)"))?;
    let length =
        header_u64(headers, header::CONTENT_LENGTH.as_str()).ok_or_else(length_required)?;
    let code = ticket_code(headers)?;
    let _lock = s.upload_locks.lock(&format!("ticket:{}", hash(code))).await;
    let (caller, t, upload) = peek(&s, code).await?;
    caller.role(&s, &t.project, true).await?;
    if total == 0 || total > s.config.max_file_size {
        return Err(Error::bad("The file is empty or larger than the limit"));
    }
    if length == 0 || length > CHUNK_SIZE as u64 {
        return Err(Error::bad("Blocks must be between 1 byte and 8 MiB"));
    }
    let upload = match upload {
        Some(upload) => upload,
        None if offset == 0 => {
            let upload = new_drop_upload(&s, &caller, &t, total).await?;
            sqlx::query("UPDATE tickets SET upload_id=? WHERE hash=?")
                .bind(&upload)
                .bind(hash(code))
                .execute(&s.db)
                .await?;
            upload
        }
        None => return Err(offset_conflict(0)),
    };
    let size: i64 = sqlx::query_scalar("SELECT size FROM uploads WHERE id=?")
        .bind(&upload)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(invalid_ticket)?;
    if size as u64 != total {
        return Err(Error::bad("Upload-Length changed between blocks"));
    }
    let current = tokio::fs::metadata(partial_path(&s, &upload)).await?.len();
    if offset != current {
        return Err(offset_conflict(current));
    }
    if current + length > total {
        return Err(Error::bad("The block goes past Upload-Length"));
    }
    receive(&s, &upload, current, length, total, body).await?;
    let done = current + length;
    // Each block keeps the ticket alive for another hour, so slow links can finish big files.
    sqlx::query("UPDATE tickets SET expires_at=max(expires_at,?) WHERE hash=?")
        .bind(Utc::now().timestamp() + TICKET_SECONDS)
        .bind(hash(code))
        .execute(&s.db)
        .await?;
    sqlx::query("UPDATE uploads SET offset=?,last_active=? WHERE id=?")
        .bind(done as i64)
        .bind(Utc::now().timestamp())
        .bind(&upload)
        .execute(&s.db)
        .await?;
    if done < total {
        return Ok(Json(serde_json::json!({"offset": done, "size": total})));
    }
    let (caller, t): (Caller, UploadTicket) = take(&s, headers, "upload").await?;
    complete_drop(&s, caller, t, upload, total).await
}
/// `GET /api/v1/drop/status`: how much of a chunked drop the server already has, so an
/// interrupted command can be run again and carry on.
pub async fn drop_status(
    ExtractState(s): ExtractState<State>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>> {
    let code = ticket_code(&headers)?;
    let (_, _, upload) = peek(&s, code).await?;
    let offset = match upload {
        Some(upload) => tokio::fs::metadata(partial_path(&s, &upload))
            .await
            .map(|m| m.len())
            .unwrap_or(0),
        None => 0,
    };
    Ok(Json(serde_json::json!({ "offset": offset })))
}
fn offset_conflict(current: u64) -> Error {
    Error(
        StatusCode::CONFLICT,
        "offset_mismatch",
        format!("The server has {current} bytes; send the block that starts there"),
    )
}
/// Reads an upload ticket without consuming it; chunked drops use it until the last block.
async fn peek(s: &State, code: &str) -> Result<(Caller, UploadTicket, Option<String>)> {
    let r = sqlx::query(
        "SELECT token_hash,payload,upload_id FROM tickets WHERE hash=? AND kind='upload' AND expires_at>?",
    )
    .bind(hash(code))
    .bind(Utc::now().timestamp())
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(invalid_ticket)?;
    let caller = Caller::by_hash(s, r.get("token_hash")).await?;
    Ok((
        caller,
        serde_json::from_str(&r.get::<String, _>("payload"))?,
        r.get("upload_id"),
    ))
}
async fn new_drop_upload(
    s: &State,
    caller: &Caller,
    t: &UploadTicket,
    size: u64,
) -> Result<String> {
    let upload = id();
    let _guard = s.writes.lock().await;
    transfers::reserve(s, &caller.user, &t.project, size).await?;
    tokio::fs::File::create(partial_path(s, &upload)).await?;
    let media_type = inline_type(&t.name, "").unwrap_or("application/octet-stream");
    sqlx::query("INSERT INTO uploads(id,project_id,user_id,name,size,sha256,media_type,last_active) VALUES (?,?,?,?,?,'',?,?)")
        .bind(&upload).bind(&t.project).bind(&caller.user).bind(&t.name).bind(size as i64).bind(media_type).bind(Utc::now().timestamp())
        .execute(&s.db).await?;
    Ok(upload)
}
async fn discard(s: &State, upload: &str) -> Result<()> {
    let _ = tokio::fs::remove_file(partial_path(s, upload)).await;
    sqlx::query("DELETE FROM uploads WHERE id=?")
        .bind(upload)
        .execute(&s.db)
        .await?;
    Ok(())
}
/// Hashes the received file, stores it and publishes it as the ticket says.
async fn complete_drop(
    s: &State,
    caller: Caller,
    t: UploadTicket,
    upload: String,
    size: u64,
) -> Result<Json<serde_json::Value>> {
    let sha = transfers::hash_file(&partial_path(s, &upload)).await?;
    {
        let _guard = s.writes.lock().await;
        transfers::store_blob(s, &upload, &t.project, &sha).await?;
        sqlx::query("UPDATE uploads SET sha256=?,complete=1,offset=size,last_active=? WHERE id=?")
            .bind(&sha)
            .bind(Utc::now().timestamp())
            .bind(&upload)
            .execute(&s.db)
            .await?;
    }
    let mut key = HeaderMap::new();
    key.insert("idempotency-key", HeaderValue::from_str(&upload).unwrap());
    let Json(published) = match &t.item {
        None => {
            let input = Publication {
                kind: t.kind,
                title: t.title.unwrap_or_else(|| t.name.clone()),
                body: t.body.unwrap_or_default(),
                tags: t.tags.unwrap_or_default(),
                upload_ids: vec![upload],
                base_version: None,
                origin: Some("MCP".into()),
            };
            content::publish(
                ExtractState(s.clone()),
                caller,
                Path(t.project),
                key,
                Json(input),
            )
            .await?
        }
        Some(item) => {
            let (_, head, _) = content::item_project(s, &caller, item, true).await?;
            let current = content::read_revision(s, item, head).await?;
            // The new file replaces the one with the same name; other files stay.
            let mut upload_ids: Vec<String> = current
                .attachments
                .into_iter()
                .filter(|a| a.name != t.name)
                .map(|a| a.upload_id)
                .collect();
            upload_ids.push(upload);
            let input = Publication {
                kind: current.kind,
                title: t.title.unwrap_or(current.title),
                body: t.body.unwrap_or(current.body),
                tags: t.tags.unwrap_or(current.tags),
                upload_ids,
                base_version: t.base_version,
                origin: Some("MCP".into()),
            };
            content::revise(
                ExtractState(s.clone()),
                caller,
                Path(item.clone()),
                key,
                Json(input),
            )
            .await?
        }
    };
    Ok(Json(
        serde_json::json!({"item_id":published.id,"version":published.version,"sha256":sha,"size":size}),
    ))
}
/// Appends exactly `length` bytes of `body` to the upload's partial file, which holds `offset`.
async fn receive(
    s: &State,
    upload: &str,
    offset: u64,
    length: u64,
    total: u64,
    body: Body,
) -> Result<()> {
    if fs2::available_space(&s.config.data_dir)? < length.saturating_add(s.config.disk_reserve) {
        return Err(capacity_error());
    }
    let path = partial_path(s, upload);
    let mut file = tokio::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .await?;
    let mut received = 0u64;
    let mut stream = body.into_data_stream();
    let interrupted = || Error::bad("The upload was interrupted; run the command again");
    loop {
        let next = tokio::time::timeout(Duration::from_secs(IDLE_SECONDS), stream.next())
            .await
            .map_err(|_| interrupted())?;
        let Some(chunk) = next else { break };
        let chunk = chunk.map_err(|_| interrupted())?;
        received += chunk.len() as u64;
        if received > length {
            break;
        }
        file.write_all(&chunk).await?;
    }
    if received != length {
        // Keep only whole blocks, so a retry starts from a clean offset.
        file.set_len(offset).await?;
        return Err(if received > length {
            Error::bad("The body is larger than Content-Length")
        } else if length == total {
            Error::bad("The upload is incomplete; request another ticket")
        } else {
            interrupted()
        });
    }
    file.sync_data().await?;
    Ok(())
}
/// `GET /api/v1/drop`: the file named by a download ticket.
pub async fn drop_download(
    ExtractState(s): ExtractState<State>,
    headers: HeaderMap,
) -> Result<Response> {
    let (caller, t): (Caller, DownloadTicket) = take(&s, &headers, "download").await?;
    transfers::download(
        ExtractState(s),
        caller,
        Path((t.item, t.version, t.file)),
        Query(Default::default()),
        HeaderMap::new(),
    )
    .await
}

/// Largest side and decoding memory for an image shown to the model. Both sit near the
/// thumbnail limits: the container has little memory, and the model downsizes anyway.
const VIEW_MAX_SIDE: u32 = 8192;
const VIEW_MAX_ALLOC: u64 = 128 * 1024 * 1024;
/// An image re-encoded as JPEG no larger than `max` pixels a side, with its original size.
async fn jpeg(s: &State, path: std::path::PathBuf, max: u32) -> Result<(Vec<u8>, u32, u32)> {
    let permit = s
        .mcp_images
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| Error::bad("The server is shutting down"))?;
    let too_large = || {
        Error::bad(format!(
            "The image is too large to show here (over {VIEW_MAX_SIDE} px a side or too many pixels). Use public_file_link or download_link instead"
        ))
    };
    let unreadable = || Error::bad("The image could not be read");
    tokio::task::spawn_blocking(move || -> anyhow::Result<(Vec<u8>, u32, u32)> {
        let _permit = permit;
        let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(VIEW_MAX_SIDE);
        limits.max_image_height = Some(VIEW_MAX_SIDE);
        limits.max_alloc = Some(VIEW_MAX_ALLOC);
        reader.limits(limits);
        let mut img = reader.decode()?;
        let (width, height) = (img.width(), img.height());
        if width.max(height) > max {
            img = img.resize(max, max, image::imageops::FilterType::Triangle);
        }
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
            .encode_image(&img.to_rgb8())?;
        Ok((out, width, height))
    })
    .await
    .map_err(|_| unreadable())?
    .map_err(|e| match e.downcast_ref::<image::ImageError>() {
        Some(image::ImageError::Limits(_)) => too_large(),
        _ => unreadable(),
    })
}
/// An attachment as content the model can see: images re-encoded small enough, or text.
async fn view(s: &State, c: &Caller, p: &FileArgs) -> Result<Vec<ContentBlock>> {
    let (path, name, size, _, media_type) =
        transfers::attachment(s, c, &p.item_id, p.version, &p.file_id).await?;
    let image = matches!(
        inline_type(&name, &media_type),
        Some("image/png" | "image/jpeg" | "image/webp")
    );
    if image && size <= 64 * 1024 * 1024 {
        let (jpeg, width, height) = jpeg(s, path, 1568).await?;
        return Ok(vec![
            ContentBlock::text(format!("{name} ({width}×{height} px)")),
            ContentBlock::image(data_encoding::BASE64.encode(&jpeg), "image/jpeg"),
        ]);
    }
    if size <= TEXT_LIMIT
        && let Ok(text) = String::from_utf8(tokio::fs::read(&path).await?)
    {
        return Ok(vec![ContentBlock::text(format!("{name}:\n\n{text}"))]);
    }
    Err(Error::bad(format!(
        "{name} ({media_type}) can't be shown here. Use public_file_link to hand it to another service, or download_link in a terminal"
    )))
}

/// Requires a bearer token (never the browser cookie) before rmcp sees the request.
pub async fn authenticate(
    ExtractState(s): ExtractState<State>,
    request: Request,
    next: Next,
) -> Response {
    let (mut parts, body) = request.into_parts();
    let bearer = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h.starts_with("Bearer "));
    // Clients that can't paste a token learn from this header where to get one (OAuth).
    let refuse = |parts: &Parts, e: Error| {
        let mut response = e.into_response();
        if let Ok(value) = HeaderValue::from_str(&super::oauth::challenge(&s, parts)) {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
        response
    };
    if !bearer {
        return refuse(&parts, Error::unauthorized());
    }
    match Caller::from_request_parts(&mut parts, &s).await {
        Ok(caller) => {
            parts.extensions.insert(caller);
            next.run(Request::from_parts(parts, body)).await
        }
        Err(e) if e.0 == StatusCode::UNAUTHORIZED => refuse(&parts, e),
        Err(e) => e.into_response(),
    }
}
pub fn service(s: State) -> StreamableHttpService<Connector, NeverSessionManager> {
    StreamableHttpService::new(
        move || Ok(Connector::new(s.clone())),
        Default::default(),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_sse_keep_alive(None)
            // Every request carries a bearer token, so DNS rebinding cannot reach anything.
            .disable_allowed_hosts(),
    )
}

#[derive(Deserialize, JsonSchema)]
struct ProjectArgs {
    project_id: String,
}
#[derive(Deserialize, JsonSchema)]
struct SearchArgs {
    project_id: String,
    #[schemars(description = "Text to search in titles, content and tags")]
    query: Option<String>,
    #[schemars(description = "file, note, paste o artifact")]
    kind: Option<String>,
    #[schemars(description = "Author username")]
    author: Option<String>,
    #[schemars(description = "true to list the trash")]
    trash: Option<bool>,
    #[schemars(description = "Only items with this exact tag")]
    tag: Option<String>,
    #[schemars(
        description = "Workflow status names, comma-separated (see list_projects), e.g. \"Approved\""
    )]
    status: Option<String>,
    #[schemars(
        description = "open = still to do (todo + active statuses); or todo, active, done, closed, comma-separated"
    )]
    stage: Option<String>,
    #[schemars(description = "next_cursor from the previous page")]
    cursor: Option<i64>,
    #[schemars(description = "Between 1 and 100; default 20")]
    limit: Option<i64>,
}
#[derive(Deserialize, JsonSchema)]
struct ItemArgs {
    item_id: String,
    #[schemars(description = "Specific version; defaults to the current one")]
    version: Option<i64>,
}
#[derive(Deserialize, JsonSchema)]
struct ItemOnly {
    item_id: String,
}
#[derive(Deserialize, JsonSchema)]
struct LinkArgs {
    item_id: String,
    #[schemars(description = "Version; defaults to the current one")]
    version: Option<i64>,
    #[schemars(description = "One attachment id; without it, every file of the version")]
    file_id: Option<String>,
    #[schemars(description = "Days the links work, 1–365; default 30")]
    days: Option<i64>,
    #[schemars(description = "true: the page always shows the newest version instead of this one")]
    latest: Option<bool>,
}
#[derive(Deserialize, JsonSchema)]
struct CommentArgs {
    item_id: String,
    #[schemars(description = "Markdown; mention people with @username")]
    body: String,
}
#[derive(Deserialize, JsonSchema)]
struct StatusArgs {
    #[schemars(
        description = "Publications to move, from the same or different projects (up to 50)"
    )]
    item_ids: Vec<String>,
    #[schemars(
        description = "Status name as list_projects shows it (case and accents don't matter)"
    )]
    status: String,
    #[schemars(
        description = "Optional Markdown comment left on each publication that changed, e.g. the scheduled post link"
    )]
    comment: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct ActivityArgs {
    project_id: String,
    cursor: Option<i64>,
}
#[derive(Deserialize, JsonSchema)]
struct FileArgs {
    item_id: String,
    version: i64,
    #[schemars(description = "Attachment id, from read_item")]
    file_id: String,
}
#[derive(Deserialize, JsonSchema)]
struct DownloadArgs {
    item_id: String,
    version: i64,
    #[schemars(description = "Attachment id, from read_item")]
    file_id: String,
    #[schemars(
        description = "Local destination path; defaults to the original name in the current directory"
    )]
    output: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct NoteArgs {
    project_id: String,
    title: String,
    #[schemars(description = "Markdown")]
    body: String,
    tags: Option<Vec<String>>,
    #[schemars(description = "Stable key to retry without duplicating")]
    idempotency_key: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct UpdateArgs {
    item_id: String,
    #[schemars(description = "Version you read; if it changed, nothing is overwritten")]
    base_version: i64,
    title: Option<String>,
    #[schemars(description = "Text or description in Markdown")]
    body: Option<String>,
    tags: Option<Vec<String>>,
}
#[derive(Deserialize, JsonSchema)]
struct UploadArgs {
    project_id: String,
    #[schemars(description = "Local file path; only used to build the command")]
    path: String,
    #[schemars(description = "Defaults to the file name")]
    title: Option<String>,
    #[schemars(description = "Description in Markdown")]
    description: Option<String>,
    tags: Option<Vec<String>>,
    #[schemars(description = "file (default), or artifact for AI-generated results")]
    kind: Option<String>,
    #[schemars(description = "To publish a new version of an existing item")]
    item_id: Option<String>,
    #[schemars(description = "Current version of the item; required with item_id")]
    base_version: Option<i64>,
}

#[derive(Clone)]
pub struct Connector {
    s: State,
    tool_router: ToolRouter<Self>,
}
type ToolResult = std::result::Result<CallToolResult, ErrorData>;
#[tool_router]
impl Connector {
    fn new(s: State) -> Self {
        Self {
            s,
            tool_router: Self::tool_router(),
        }
    }
    fn state(&self) -> ExtractState<State> {
        ExtractState(self.s.clone())
    }
    #[tool(
        description = "User and scope of the connected token (one project or all, read or write)"
    )]
    async fn whoami(&self, Extension(parts): Extension<Parts>) -> ToolResult {
        let c = caller(&parts)?;
        reply(Ok(serde_json::json!({
            "username": c.username,
            "project_id": c.project,
            "scope": c.scope,
            "server": public_url(&self.s, &parts),
        })))
    }
    #[tool(
        description = "Lists the projects you can access with their id, your role and their workflow statuses (name, category, how many publications)"
    )]
    async fn list_projects(&self, Extension(parts): Extension<Parts>) -> ToolResult {
        let c = caller(&parts)?;
        reply(
            async {
                let Json(projects) = content::projects(self.state(), c).await?;
                let mut out = Vec::new();
                for p in projects {
                    let workflow = super::workflow::statuses(&self.s.db, &p.id).await?;
                    out.push(serde_json::json!({
                        "id": p.id,
                        "name": p.name,
                        "role": p.role,
                        "created_at": p.created_at,
                        "workflow": workflow.iter().map(|s| serde_json::json!({"name": s.name, "category": s.category, "count": s.count})).collect::<Vec<_>>(),
                    }));
                }
                Ok(out)
            }
            .await,
        )
    }
    #[tool(
        description = "Moves publications to a workflow status (e.g. Scheduled, Published) without creating a version; optionally comments on each"
    )]
    async fn set_status(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<StatusArgs>,
    ) -> ToolResult {
        let c = caller(&parts)?;
        if p.item_ids.len() > 50 {
            return reply::<()>(Err(Error::bad("Up to 50 publications at a time")));
        }
        let mut results = Vec::new();
        for item in p.item_ids {
            let result = super::workflow::set(
                self.state(),
                c.clone(),
                Path(item.clone()),
                Json(super::workflow::SetStatus {
                    status: p.status.clone(),
                }),
            )
            .await;
            results.push(match result {
                Ok(Json(v)) => {
                    let changed = v["changed"].as_bool().unwrap_or(false);
                    let mut comment = None;
                    if let (true, Some(body)) = (changed, p.comment.as_ref().filter(|b| !b.trim().is_empty())) {
                        comment = Some(
                            super::comments::add(
                                self.state(),
                                c.clone(),
                                Path(item.clone()),
                                Json(super::comments::CommentInput { body: body.clone() }),
                            )
                            .await
                            .map(|_| "added".to_string())
                            .unwrap_or_else(|Error(_, _, m)| m),
                        );
                    }
                    serde_json::json!({"item_id": item, "status": v["status"]["name"], "changed": changed, "comment": comment})
                }
                Err(Error(_, _, message)) => serde_json::json!({"item_id": item, "error": message}),
            });
        }
        reply(Ok(results))
    }
    #[tool(
        description = "Lists the publications of a project, newest first; with query, a full-text search of titles, text, tags and file names. Does not download files"
    )]
    async fn search_items(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<SearchArgs>,
    ) -> ToolResult {
        let filters = content::Filters {
            cursor: p.cursor,
            limit: Some(p.limit.unwrap_or(20)),
            q: p.query.filter(|q| !q.trim().is_empty()),
            kind: p.kind,
            author: p.author,
            trash: p.trash,
            order: Some("desc".into()),
            tag: p.tag,
            status: p.status,
            stage: p.stage,
            ..Default::default()
        };
        reply(
            content::items(
                self.state(),
                caller(&parts)?,
                Path(p.project_id),
                Query(filters),
            )
            .await
            .map(|Json(v)| v),
        )
    }
    #[tool(
        description = "Reads a publication: title, text, tags, version and file list (id, name, size)"
    )]
    async fn read_item(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<ItemArgs>,
    ) -> ToolResult {
        let c = caller(&parts)?;
        reply(
            match p.version {
                Some(v) => content::revision(self.state(), c, Path((p.item_id, v))).await,
                None => content::item(self.state(), c, Path(p.item_id)).await,
            }
            .map(|Json(v)| v),
        )
    }
    #[tool(
        description = "Reads the content of an attached text file up to 256 KiB. For other files use download_link"
    )]
    async fn read_text_file(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<FileArgs>,
    ) -> ToolResult {
        let c = caller(&parts)?;
        reply(
            async {
                let (path, name, size, ..) =
                    transfers::attachment(&self.s, &c, &p.item_id, p.version, &p.file_id).await?;
                if size > TEXT_LIMIT {
                    return Err(Error::bad(
                        "The file is larger than 256 KiB; use download_link",
                    ));
                }
                let text = String::from_utf8(tokio::fs::read(path).await?)
                    .map_err(|_| Error::bad("No es texto UTF-8; usa download_link"))?;
                Ok(serde_json::json!({"name":name,"content":text}))
            }
            .await,
        )
    }
    #[tool(description = "Version history of a publication")]
    async fn list_versions(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<ItemOnly>,
    ) -> ToolResult {
        reply(
            content::history(
                self.state(),
                caller(&parts)?,
                Path(p.item_id),
                Query(Default::default()),
            )
            .await
            .map(|Json(v)| v),
        )
    }
    #[tool(
        description = "Activity of a project (publications, versions, trash, members), oldest first"
    )]
    async fn list_activity(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<ActivityArgs>,
    ) -> ToolResult {
        let filters = content::Filters {
            cursor: p.cursor,
            ..Default::default()
        };
        reply(
            content::events(
                self.state(),
                caller(&parts)?,
                Path(p.project_id),
                Query(filters),
            )
            .await
            .map(|Json(v)| v),
        )
    }
    #[tool(
        description = "Shows you an attached image (resized to at most 1568 px) or text file directly, without a terminal. Use it to look at content before describing or posting it"
    )]
    async fn view_file(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<FileArgs>,
    ) -> ToolResult {
        let c = caller(&parts)?;
        Ok(match view(&self.s, &c, &p).await {
            Ok(blocks) => CallToolResult::success(blocks),
            Err(Error(_, _, message)) => CallToolResult::error(vec![ContentBlock::text(message)]),
        })
    }
    #[tool(
        description = "Creates a public read-only link to a publication (note or files) and shows a preview: the page URL, \
direct URLs of its files for services that fetch media by URL (Buffer, social schedulers, CMSs), and a thumbnail of the first \
image. Paste the page link (or the Markdown it returns) where people should see it. Anyone with a URL can open it until it \
expires. Needs a token allowed to create public links"
    )]
    async fn public_file_link(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<LinkArgs>,
    ) -> ToolResult {
        let c = caller(&parts)?;
        let mut req_parts = parts.clone();
        let ip = super::guard::ClientIp::from_request_parts(&mut req_parts, &self.s)
            .await
            .unwrap_or_else(|e| match e {});
        let base = public_url(&self.s, &parts);
        let made = async {
            let (_, head, _) = content::item_project(&self.s, &c, &p.item_id, true).await?;
            let latest = p.latest.unwrap_or(false);
            let version = if latest {
                head
            } else {
                p.version.unwrap_or(head)
            };
            let rev = content::read_revision(&self.s, &p.item_id, version).await?;
            let files: Vec<_> = rev
                .attachments
                .iter()
                .filter(|a| p.file_id.as_deref().is_none_or(|f| f == a.id))
                .collect();
            if p.file_id.is_some() && files.is_empty() {
                return Err(Error::bad("That publication has no such file"));
            }
            let Json(link) = super::shares::create(
                self.state(),
                ip,
                c.clone(),
                Path(p.item_id.clone()),
                Json(super::shares::NewShare {
                    version: (!latest).then_some(version),
                    days: Some(p.days.unwrap_or(30)),
                    password: None,
                }),
            )
            .await?;
            let token = link["token"].as_str().unwrap_or_default().to_string();
            let page = format!("{base}/s/{token}");
            let url = |id: &str| format!("{base}/api/v1/public/shares/{token}/files/{id}?inline=1");
            // Markdown for chat clients and documents that render it: the page, then images inline.
            let mut markdown = format!("[{}]({page})", rev.title.replace(['[', ']'], ""));
            for a in &files {
                if a.media_type.starts_with("image/") {
                    markdown.push_str(&format!(
                        "\n\n![{}]({})",
                        a.name.replace(['[', ']'], ""),
                        url(&a.id)
                    ));
                }
            }
            let preview = match files.iter().find(|a| {
                matches!(
                    a.media_type.as_str(),
                    "image/png" | "image/jpeg" | "image/webp"
                ) && a.size <= 64 * 1024 * 1024
            }) {
                Some(a) => {
                    let (path, ..) =
                        super::transfers::attachment(&self.s, &c, &p.item_id, version, &a.id)
                            .await?;
                    jpeg(&self.s, path, 512).await.ok().map(|(bytes, ..)| bytes)
                }
                None => None,
            };
            let json = serde_json::json!({
                "page": page,
                "expires_at": link["expires_at"],
                "follows_latest": latest,
                "markdown": markdown,
                "files": files.iter().map(|a| serde_json::json!({
                    "name": a.name,
                    "media_type": a.media_type,
                    "size": a.size,
                    "url": url(&a.id),
                })).collect::<Vec<_>>(),
            });
            let mut blocks = vec![
                ContentBlock::text(serde_json::to_string_pretty(&json)?),
                ContentBlock::resource_link(
                    rmcp::model::Resource::new(page.clone(), rev.title.clone())
                        .with_title(rev.title.clone())
                        .with_description("Public SuperSync page")
                        .with_mime_type("text/html"),
                ),
            ];
            if let Some(bytes) = preview {
                blocks.push(ContentBlock::image(
                    data_encoding::BASE64.encode(&bytes),
                    "image/jpeg",
                ));
            }
            Ok(blocks)
        }
        .await;
        Ok(match made {
            Ok(blocks) => CallToolResult::success(blocks),
            Err(Error(_, _, message)) => CallToolResult::error(vec![ContentBlock::text(message)]),
        })
    }
    #[tool(description = "Comments on a publication, oldest first")]
    async fn list_comments(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<ItemOnly>,
    ) -> ToolResult {
        reply(
            super::comments::list(self.state(), caller(&parts)?, Path(p.item_id))
                .await
                .map(|Json(v)| v),
        )
    }
    #[tool(
        description = "Comments on a publication (review notes, answers to people). @username mentions notify members"
    )]
    async fn add_comment(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<CommentArgs>,
    ) -> ToolResult {
        reply(
            super::comments::add(
                self.state(),
                caller(&parts)?,
                Path(p.item_id),
                Json(super::comments::CommentInput { body: p.body }),
            )
            .await
            .map(|Json(v)| v),
        )
    }
    #[tool(description = "Members of a project and their roles")]
    async fn list_members(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<ProjectArgs>,
    ) -> ToolResult {
        reply(
            content::members(self.state(), caller(&parts)?, Path(p.project_id))
                .await
                .map(|Json(v)| v),
        )
    }
    #[tool(
        description = "Suggestions to free space in a project: publications that could go to the trash (discarded long ago, exact duplicates, large and untouched) and trashed ones that could be deleted for good. Read-only: only suggest them to the person; use trash_item only if they ask, and never delete for good"
    )]
    async fn cleanup_suggestions(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<ProjectArgs>,
    ) -> ToolResult {
        reply(
            super::cleanup::list(self.state(), caller(&parts)?, Path(p.project_id))
                .await
                .map(|Json(v)| v),
        )
    }
    #[tool(description = "Publishes a text or Markdown note in a project")]
    async fn create_note(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<NoteArgs>,
    ) -> ToolResult {
        let mut headers = HeaderMap::new();
        let key = p.idempotency_key.unwrap_or_else(id);
        headers.insert(
            "idempotency-key",
            HeaderValue::from_str(&key).map_err(|_| tool_error("Invalid idempotency_key"))?,
        );
        let input = Publication {
            kind: "note".into(),
            title: p.title,
            body: p.body,
            tags: p.tags.unwrap_or_default(),
            upload_ids: vec![],
            base_version: None,
            origin: Some("MCP".into()),
        };
        reply(
            content::publish(
                self.state(),
                caller(&parts)?,
                Path(p.project_id),
                headers,
                Json(input),
            )
            .await
            .map(|Json(v)| v),
        )
    }
    #[tool(
        description = "Creates a new version changing the title, text or tags; keeps the files. Does not overwrite if someone published another version first"
    )]
    async fn update_item(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<UpdateArgs>,
    ) -> ToolResult {
        let c = caller(&parts)?;
        reply(
            async {
                let (_, head, _) = content::item_project(&self.s, &c, &p.item_id, true).await?;
                if head != p.base_version {
                    return Err(Error::conflict(format!(
                        "The current version is {head}; read it again with read_item and merge the changes"
                    )));
                }
                let current = content::read_revision(&self.s, &p.item_id, head).await?;
                let input = Publication {
                    kind: current.kind,
                    title: p.title.unwrap_or(current.title),
                    body: p.body.unwrap_or(current.body),
                    tags: p.tags.unwrap_or(current.tags),
                    upload_ids: current.attachments.into_iter().map(|a| a.upload_id).collect(),
                    base_version: Some(head),
                    origin: Some("MCP".into()),
                };
                let mut headers = HeaderMap::new();
                let key = hash(format!("mcp:{}:{head}:{}", p.item_id, serde_json::to_string(&input)?));
                headers.insert("idempotency-key", HeaderValue::from_str(&key).unwrap());
                content::revise(ExtractState(self.s.clone()), c, Path(p.item_id), headers, Json(input))
                    .await
                    .map(|Json(v)| v)
            }
            .await,
        )
    }
    #[tool(
        description = "Prepares the upload of a local file of any size. Returns a single-use shell command (curl in 8 MiB blocks, resumable) that you must run in the terminal; the file never goes through the chat. With item_id and base_version it publishes a new version"
    )]
    async fn prepare_upload(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<UploadArgs>,
    ) -> ToolResult {
        let c = caller(&parts)?;
        reply(
            async {
                let name = std::path::Path::new(&p.path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| Error::bad("path must end in a file name"))?
                    .to_string();
                text(&name, 255, "Nombre")?;
                let kind = p.kind.unwrap_or_else(|| "file".into());
                if !["file", "artifact"].contains(&kind.as_str()) {
                    return Err(Error::bad("kind debe ser file o artifact"));
                }
                c.role(&self.s, &p.project_id, true).await?;
                if let Some(item) = &p.item_id {
                    let (project, head, trashed) = content::item_project(&self.s, &c, item, true).await?;
                    if project != p.project_id {
                        return Err(Error::bad("item_id belongs to another project"));
                    }
                    if trashed {
                        return Err(Error::conflict("The item is in the trash; restore it first"));
                    }
                    if p.base_version != Some(head) {
                        return Err(Error::conflict(format!(
                            "The current version is {head}; pass it as base_version"
                        )));
                    }
                }
                // Fail now on bad titles or tags rather than after the bytes arrive.
                content::validate(&Publication {
                    kind: kind.clone(),
                    title: p.title.clone().unwrap_or_else(|| name.clone()),
                    body: p.description.clone().unwrap_or_default(),
                    tags: p.tags.clone().unwrap_or_default(),
                    upload_ids: vec![String::new()],
                    base_version: None,
                    origin: None,
                })?;
                let ticket = UploadTicket {
                    project: p.project_id,
                    name,
                    kind,
                    title: p.title,
                    body: p.description,
                    tags: p.tags,
                    item: p.item_id,
                    base_version: p.base_version,
                };
                let (code, expires) = issue(&self.s, &c, "upload", &ticket).await?;
                Ok(serde_json::json!({
                    "command": upload_command(&p.path, &public_url(&self.s, &parts), &code),
                    "expires_at": expires,
                    "next": "Run the command from the current directory in a POSIX shell. It prints a line per 8 MiB block; \
                             the last line has item_id and version. If it stops, run it again to carry on",
                }))
            }
            .await,
        )
    }
    #[tool(
        description = "Returns a single-use curl command (1 hour) to download an attachment; never overwrites an existing local file"
    )]
    async fn download_link(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<DownloadArgs>,
    ) -> ToolResult {
        let c = caller(&parts)?;
        reply(
            async {
                let (_, name, size, sha, _) =
                    transfers::attachment(&self.s, &c, &p.item_id, p.version, &p.file_id).await?;
                let ticket = DownloadTicket {
                    item: p.item_id,
                    version: p.version,
                    file: p.file_id,
                };
                let (code, expires) = issue(&self.s, &c, "download", &ticket).await?;
                Ok(serde_json::json!({
                    "command": format!(
                        "curl -fsS --no-clobber -o {} -H '{TICKET_HEADER}: {code}' {}/api/v1/drop",
                        quote(p.output.as_deref().unwrap_or(&local_name(&name))),
                        public_url(&self.s, &parts)
                    ),
                    "size": size,
                    "sha256": sha,
                    "expires_at": expires,
                }))
            }
            .await,
        )
    }
    #[tool(description = "Moves a publication to the trash (it can be restored)")]
    async fn trash_item(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<ItemOnly>,
    ) -> ToolResult {
        reply(
            content::trash(self.state(), caller(&parts)?, Path(p.item_id))
                .await
                .map(|_| "Moved to the trash"),
        )
    }
    #[tool(description = "Restores a publication from the trash")]
    async fn restore_item(
        &self,
        Extension(parts): Extension<Parts>,
        Parameters(p): Parameters<ItemOnly>,
    ) -> ToolResult {
        reply(
            content::untrash(self.state(), caller(&parts)?, Path(p.item_id))
                .await
                .map(|_| "Restored"),
        )
    }
}
// The macro expands to bare `Result`/`Error`, which this crate's prelude shadows.
mod handler {
    use super::{Connector, INSTRUCTIONS};
    use rmcp::{ServerHandler, model::*, tool_handler};
    #[tool_handler(router = self.tool_router)]
    impl ServerHandler for Connector {
        fn get_info(&self) -> ServerConfig {
            ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
                .with_server_info(Implementation::new("supersync", env!("CARGO_PKG_VERSION")))
                .with_instructions(INSTRUCTIONS)
        }
    }
}
