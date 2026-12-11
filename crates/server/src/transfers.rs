use super::*;
use super::{auth::Caller, content::item_project};
use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State as ExtractState},
    http::{HeaderMap, header},
    response::Response,
};
use sqlx::Row;
use supersync_core::*;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;

pub(crate) fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
pub fn blob_path(s: &State, project: &str, sha: &str) -> PathBuf {
    s.config.data_dir.join("blobs").join(project).join(sha)
}
pub(crate) fn partial_path(s: &State, upload: &str) -> PathBuf {
    s.config.data_dir.join("uploads").join(upload)
}
/// Streaming SHA-256 of a file on disk. Runs on the blocking pool: hashing a large file would
/// otherwise hold an async worker (and the request's timeout) for as long as it takes.
pub(crate) async fn hash_file(path: &std::path::Path) -> Result<String> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || -> std::io::Result<String> {
        use std::io::Read;
        let mut file = std::fs::File::open(path)?;
        let mut digest = Sha256::new();
        let mut buffer = vec![0; CHUNK_SIZE];
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            digest.update(&buffer[..n]);
        }
        Ok(hex::encode(digest.finalize()))
    })
    .await
    .map_err(|_| Error::bad("The file could not be verified"))?
    .map_err(Into::into)
}
/// Moves a verified partial file into the project's blob store, or drops it when the same
/// content is already stored. Callers hold `s.writes` so cleanup can't remove a blob in between.
pub(crate) async fn store_blob(s: &State, upload: &str, project: &str, sha: &str) -> Result<()> {
    let source = partial_path(s, upload);
    if !tokio::fs::try_exists(&source).await? {
        return Ok(());
    }
    let target = blob_path(s, project, sha);
    tokio::fs::create_dir_all(target.parent().unwrap()).await?;
    if tokio::fs::try_exists(&target).await? {
        tokio::fs::remove_file(&source).await?;
    } else {
        tokio::fs::rename(&source, &target).await?;
    }
    Ok(())
}
/// Unfinished uploads one person may have at once, in multiples of the largest file, so a
/// single account can't reserve the whole budget with uploads it never completes.
const PENDING_FILES: u64 = 4;
/// Checks the storage budget, free disk space and the caller's unfinished uploads before
/// accepting `size` more bytes. Callers hold `s.writes`, so two uploads can't both claim the
/// last free space.
/// A project's own storage limit, set by an administrator.
pub(crate) async fn check_quota(s: &State, project: &str, size: u64) -> Result<()> {
    let r = sqlx::query("SELECT quota,(SELECT COALESCE(sum(size),0) FROM uploads WHERE project_id=?) AS used FROM projects WHERE id=?")
        .bind(project)
        .bind(project)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    if let Some(quota) = r.get::<Option<i64>, _>("quota")
        && (r.get::<i64, _>("used") as u64).saturating_add(size) > quota as u64
    {
        return Err(Error(
            StatusCode::INSUFFICIENT_STORAGE,
            "project_full",
            "This project has reached its storage limit".into(),
        ));
    }
    Ok(())
}
/// Bytes reserved by every upload, finished or not: the sum of `uploads.size`, kept up to date
/// by triggers (migration 0014) so reading it is one row.
pub(crate) const RESERVED: &str = "SELECT bytes FROM storage_used";
pub(crate) async fn reserve(s: &State, user: &str, project: &str, size: u64) -> Result<()> {
    check_quota(s, project, size).await?;
    let pending: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(size),0) FROM uploads WHERE user_id=? AND complete=0",
    )
    .bind(user)
    .fetch_one(&s.db)
    .await?;
    if (pending as u64).saturating_add(size) > s.config.max_file_size.saturating_mul(PENDING_FILES)
    {
        return Err(Error(
            StatusCode::INSUFFICIENT_STORAGE,
            "too_many_pending",
            "Finish or cancel your unfinished uploads first".into(),
        ));
    }
    let used: i64 = sqlx::query_scalar(RESERVED).fetch_one(&s.db).await?;
    if (used as u64).saturating_add(size) > s.config.storage_budget
        || fs2::available_space(&s.config.data_dir)? < size.saturating_add(s.config.disk_reserve)
    {
        return Err(capacity_error());
    }
    Ok(())
}
pub(crate) fn capacity_error() -> Error {
    Error(
        StatusCode::INSUFFICIENT_STORAGE,
        "storage_full",
        "Not enough storage; free some space or raise the budget".into(),
    )
}
pub async fn create(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<UploadRequest>,
) -> Result<Json<UploadStatus>> {
    caller.role(&s, &project, true).await?;
    text(&input.name, 255, "Name")?;
    // The hash may come now (resume and dedupe tools) or with `finish` (hashed while uploading).
    if input.name.contains(['\0', '\r', '\n'])
        || !(input.sha256.is_empty() || valid_hash(&input.sha256))
        || input.size > s.config.max_file_size
        || input.media_type.len() > 128
    {
        return Err(Error::bad("Invalid file or larger than the limit").code("file_too_large"));
    }
    let _guard = s.writes.lock().await;
    reserve(&s, &caller.user, &project, input.size).await?;
    let upload = id();
    tokio::fs::File::create(partial_path(&s, &upload)).await?;
    sqlx::query("INSERT INTO uploads(id,project_id,user_id,name,size,sha256,media_type,last_active) VALUES (?,?,?,?,?,?,?,?)").bind(&upload).bind(project).bind(caller.user).bind(input.name).bind(input.size as i64).bind(input.sha256).bind(input.media_type).bind(Utc::now().timestamp()).execute(&s.db).await?;
    Ok(Json(UploadStatus {
        id: upload,
        offset: 0,
        size: input.size,
        complete: false,
    }))
}
async fn upload_row(s: &State, caller: &Caller, upload: &str) -> Result<sqlx::sqlite::SqliteRow> {
    let r = sqlx::query("SELECT * FROM uploads WHERE id=? AND user_id=?")
        .bind(upload)
        .bind(&caller.user)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    caller
        .role(s, &r.get::<String, _>("project_id"), true)
        .await?;
    Ok(r)
}
async fn offset(s: &State, r: &sqlx::sqlite::SqliteRow) -> Result<u64> {
    if r.get::<i64, _>("complete") != 0 {
        return Ok(r.get::<i64, _>("size") as u64);
    }
    Ok(
        tokio::fs::metadata(partial_path(s, &r.get::<String, _>("id")))
            .await?
            .len(),
    )
}
pub async fn status(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(upload): Path<String>,
) -> Result<Json<UploadStatus>> {
    let r = upload_row(&s, &caller, &upload).await?;
    Ok(Json(UploadStatus {
        id: upload,
        offset: offset(&s, &r).await?,
        size: r.get::<i64, _>("size") as u64,
        complete: r.get::<i64, _>("complete") != 0,
    }))
}
pub async fn chunk(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(upload): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<UploadStatus>> {
    let _lock = s.upload_locks.lock(&upload).await;
    let r = upload_row(&s, &caller, &upload).await?;
    if r.get::<i64, _>("complete") != 0 {
        return Err(Error::conflict("The upload already finished"));
    }
    let current = offset(&s, &r).await?;
    let expected = headers
        .get("upload-offset")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or_else(|| Error::bad("Missing Upload-Offset"))?;
    let size = r.get::<i64, _>("size") as u64;
    if expected != current {
        return Err(Error::conflict(format!("Current offset: {current}")));
    }
    if body.is_empty()
        || body.len() > CHUNK_SIZE
        || current.saturating_add(body.len() as u64) > size
    {
        return Err(Error::bad("Invalid chunk"));
    }
    if fs2::available_space(&s.config.data_dir)? < (body.len() as u64) + s.config.disk_reserve {
        return Err(capacity_error());
    }
    let mut file = tokio::fs::OpenOptions::new()
        .append(true)
        .open(partial_path(&s, &upload))
        .await?;
    file.write_all(&body).await?;
    file.sync_data().await?;
    let offset = current + body.len() as u64;
    sqlx::query("UPDATE uploads SET offset=?,last_active=? WHERE id=?")
        .bind(offset as i64)
        .bind(Utc::now().timestamp())
        .bind(&upload)
        .execute(&s.db)
        .await?;
    Ok(Json(UploadStatus {
        id: upload,
        offset,
        size,
        complete: false,
    }))
}
/// Abandons an upload that no publication uses yet, freeing its space at once.
pub async fn cancel(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(upload): Path<String>,
) -> Result<StatusCode> {
    let _lock = s.upload_locks.lock(&upload).await;
    let r = upload_row(&s, &caller, &upload).await?;
    let _guard = s.writes.lock().await;
    let attached: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments WHERE upload_id=?")
        .bind(&upload)
        .fetch_one(&s.db)
        .await?;
    if attached > 0 {
        return Err(Error::conflict("The file is already part of a publication"));
    }
    sqlx::query("DELETE FROM uploads WHERE id=?")
        .bind(&upload)
        .execute(&s.db)
        .await?;
    let partial = partial_path(&s, &upload);
    if tokio::fs::try_exists(&partial).await? {
        tokio::fs::remove_file(partial).await?;
    }
    let (project, sha): (String, String) = (r.get("project_id"), r.get("sha256"));
    if r.get::<i64, _>("complete") != 0
        && valid_hash(&sha)
        && !blob_in_use(&s, &project, &sha).await?
    {
        remove_blob(&s, &project, &sha).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Default, Deserialize)]
pub struct Finish {
    /// Required when the upload was created without a hash.
    pub sha256: Option<String>,
}
/// Verifies the received bytes against the hash and moves them into the blob store. Hashing runs
/// outside the instance-wide lock, so a large file doesn't hold up everyone else's writes.
pub async fn finish(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(upload): Path<String>,
    body: Bytes,
) -> Result<Json<UploadStatus>> {
    let input: Finish = if body.is_empty() {
        Finish::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| Error::bad("Invalid request body"))?
    };
    let _lock = s.upload_locks.lock(&upload).await;
    let r = upload_row(&s, &caller, &upload).await?;
    let size = r.get::<i64, _>("size") as u64;
    if r.get::<i64, _>("complete") != 0 {
        return Ok(Json(UploadStatus {
            id: upload,
            offset: size,
            size,
            complete: true,
        }));
    }
    let project: String = r.get("project_id");
    let stored: String = r.get("sha256");
    let mismatch = || Error::bad("The hash does not match; cancel and upload the file again");
    let sha = match (stored.is_empty(), input.sha256) {
        (false, Some(given)) if given != stored => return Err(mismatch()),
        (false, _) => stored,
        (true, Some(given)) if valid_hash(&given) => given,
        (true, _) => return Err(Error::bad("Send the file's sha256 to finish this upload")),
    };
    let path = partial_path(&s, &upload);
    // A crash after the rename but before the SQLite commit is recoverable on retry.
    let source = if tokio::fs::try_exists(&path).await? {
        path
    } else {
        blob_path(&s, &project, &sha)
    };
    if tokio::fs::metadata(&source).await?.len() != size {
        return Err(Error::conflict("Some chunks are still missing"));
    }
    if hash_file(&source).await? != sha {
        return Err(mismatch());
    }
    let _guard = s.writes.lock().await;
    store_blob(&s, &upload, &project, &sha).await?;
    sqlx::query("UPDATE uploads SET sha256=?,complete=1,offset=size,last_active=? WHERE id=?")
        .bind(&sha)
        .bind(Utc::now().timestamp())
        .bind(&upload)
        .execute(&s.db)
        .await?;
    Ok(Json(UploadStatus {
        id: upload,
        offset: size,
        size,
        complete: true,
    }))
}
pub(crate) async fn attachment(
    s: &State,
    caller: &Caller,
    item: &str,
    version: i64,
    file: &str,
) -> Result<(PathBuf, String, u64, String, String)> {
    let (project, _, _) = item_project(s, caller, item, false).await?;
    let r=sqlx::query("SELECT u.* FROM attachments a JOIN uploads u ON u.id=a.upload_id WHERE a.id=? AND a.item_id=? AND a.version=?").bind(file).bind(item).bind(version).fetch_optional(&s.db).await?.ok_or_else(Error::missing)?;
    Ok((
        blob_path(s, &project, &r.get::<String, _>("sha256")),
        r.get("name"),
        r.get::<i64, _>("size") as u64,
        r.get("sha256"),
        r.get("media_type"),
    ))
}
pub fn parse_range(value: &str, size: u64) -> Result<(u64, u64)> {
    let invalid = || {
        Error(
            StatusCode::RANGE_NOT_SATISFIABLE,
            "invalid_range",
            "Range not available".into(),
        )
    };
    let value = value.strip_prefix("bytes=").ok_or_else(invalid)?;
    if value.contains(',') || size == 0 {
        return Err(invalid());
    }
    let (a, b) = value.split_once('-').ok_or_else(invalid)?;
    let (start, end) = if a.is_empty() {
        let tail = b.parse::<u64>().map_err(|_| invalid())?;
        if tail == 0 {
            return Err(invalid());
        }
        (size.saturating_sub(tail), size - 1)
    } else {
        let start = a.parse::<u64>().map_err(|_| invalid())?;
        let end = if b.is_empty() {
            size - 1
        } else {
            b.parse::<u64>().map_err(|_| invalid())?.min(size - 1)
        };
        (start, end)
    };
    if start >= size || start > end {
        return Err(invalid());
    }
    Ok((start, end))
}
#[derive(Default, Deserialize)]
pub struct DownloadQuery {
    #[serde(default)]
    inline: Option<u8>,
}
/// Media types the browser may render in place (`?inline=1`): raster images, audio, video and PDF.
/// Anything else (HTML, SVG, scripts…) could run in our origin, so it is always a download.
pub fn inline_type(name: &str, media_type: &str) -> Option<&'static str> {
    const ALLOWED: &[&str] = &[
        "image/png",
        "image/jpeg",
        "image/gif",
        "image/webp",
        "image/avif",
        "image/bmp",
        "video/mp4",
        "video/webm",
        "video/ogg",
        "video/quicktime",
        "audio/mpeg",
        "audio/mp4",
        "audio/ogg",
        "audio/wav",
        "audio/x-wav",
        "audio/webm",
        "audio/flac",
        "audio/aac",
        "application/pdf",
    ];
    if let Some(t) = ALLOWED.iter().find(|t| t.eq_ignore_ascii_case(media_type)) {
        return Some(t);
    }
    // Uploads from the CLI often carry application/octet-stream; fall back to the extension.
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "pdf" => "application/pdf",
        _ => return None,
    })
}
pub async fn download(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path((item, version, file)): Path<(String, i64, String)>,
    Query(query): Query<DownloadQuery>,
    headers: HeaderMap,
) -> Result<Response> {
    let (path, name, size, sha, media_type) =
        attachment(&s, &caller, &item, version, &file).await?;
    serve(
        path,
        &name,
        size,
        &sha,
        &media_type,
        query.inline == Some(1),
        true,
        &headers,
    )
    .await
}
/// A `Content-Disposition` value. The quoted name is an ASCII fallback; when the real name has
/// other characters, `filename*` (RFC 5987) carries it percent-encoded as UTF-8.
pub(crate) fn content_disposition(kind: &str, name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " ._-()".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if ascii == name {
        return format!("{kind}; filename=\"{ascii}\"");
    }
    let mut encoded = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}
/// Streams a stored file, honouring `Range` and `If-None-Match`. Only raster images, audio, video
/// and PDF may be shown inline (sandboxed); everything else is a download. Files are addressed by
/// content, so a copy may be kept for an hour (`cacheable`); the access check still runs on every
/// revalidation, and a revoked person loses access when their copy goes stale. Links protected
/// by a password are never cached.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn serve(
    path: PathBuf,
    name: &str,
    size: u64,
    sha: &str,
    media_type: &str,
    inline: bool,
    cacheable: bool,
    headers: &HeaderMap,
) -> Result<Response> {
    let inline = inline.then(|| inline_type(name, media_type)).flatten();
    let etag = format!("\"{sha}\"");
    let cache_control = if cacheable {
        "private, max-age=3600"
    } else {
        "private, no-store"
    };
    if cacheable
        && headers
            .get(header::IF_NONE_MATCH)
            .and_then(|h| h.to_str().ok())
            .is_some_and(|h| h.split(',').any(|t| t.trim() == etag))
    {
        return Ok(Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, etag)
            .header(header::CACHE_CONTROL, cache_control)
            .body(Body::empty())
            .unwrap());
    }
    let mut source = tokio::fs::File::open(path).await?;
    let range = if headers
        .get(header::IF_RANGE)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h != etag)
    {
        None
    } else {
        headers.get(header::RANGE).and_then(|h| h.to_str().ok())
    };
    let (start, length, status, end) = if let Some(range) = range {
        match parse_range(range, size) {
            Ok((start, end)) => (start, end - start + 1, StatusCode::PARTIAL_CONTENT, end),
            Err(e) => {
                let mut r = e.into_response();
                r.headers_mut().insert(
                    header::CONTENT_RANGE,
                    HeaderValue::from_str(&format!("bytes */{size}")).unwrap(),
                );
                return Ok(r);
            }
        }
    } else {
        (0, size, StatusCode::OK, size.saturating_sub(1))
    };
    source.seek(std::io::SeekFrom::Start(start)).await?;
    let body = Body::from_stream(ReaderStream::new(source.take(length)));
    let (content_type, disposition) = match inline {
        Some(t) => (t, "inline"),
        None => ("application/octet-stream", "attachment"),
    };
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, length)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, cache_control)
        // Even allowed types render sandboxed: no scripts, no same-origin access.
        .header(header::CONTENT_SECURITY_POLICY, "sandbox")
        .header(
            header::CONTENT_DISPOSITION,
            content_disposition(disposition, name),
        );
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    Ok(builder.body(body).unwrap())
}
/// Cached thumbnails by content hash: JPEG for photos, lossless WebP for images with
/// transparency (and for those cached before JPEG, which are still served as they are).
const THUMB_FORMATS: [(&str, &str); 2] = [("jpg", "image/jpeg"), ("webp", "image/webp")];
fn thumb_path(s: &State, sha: &str, ext: &str) -> PathBuf {
    s.config
        .data_dir
        .join("thumbs")
        .join(format!("{sha}.{ext}"))
}
async fn cached_thumbnail(s: &State, sha: &str) -> Option<(Vec<u8>, &'static str)> {
    for (ext, content_type) in THUMB_FORMATS {
        if let Ok(bytes) = tokio::fs::read(thumb_path(s, sha, ext)).await {
            return Some((bytes, content_type));
        }
    }
    None
}
/// How many thumbnails (and MCP image views) may decode at once: about half the cores.
pub(crate) fn thumbnail_permits() -> usize {
    static PERMITS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *PERMITS.get_or_init(|| {
        (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(2, 4)
    })
}
/// Photos above this many pixels decode into tens of megabytes, so they take every permit and
/// never run beside another decode.
const BIG_IMAGE_PIXELS: u64 = 16_000_000;
/// Whether another upload still needs a stored file.
pub(crate) async fn blob_in_use(s: &State, project: &str, sha: &str) -> Result<bool> {
    Ok(
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM uploads WHERE project_id=?1 AND sha256=?2)",
        )
        .bind(project)
        .bind(sha)
        .fetch_one(&s.db)
        .await?,
    )
}
/// Deletes a stored file and its cached thumbnail.
pub(crate) async fn remove_blob(s: &State, project: &str, sha: &str) -> Result<()> {
    if !valid_hash(sha) {
        return Ok(());
    }
    let thumbs = THUMB_FORMATS.map(|(ext, _)| thumb_path(s, sha, ext));
    for path in [blob_path(s, project, sha)].into_iter().chain(thumbs) {
        if tokio::fs::try_exists(&path).await? {
            tokio::fs::remove_file(path).await?;
        }
    }
    Ok(())
}
/// A 256px preview of an image attachment (JPEG, or WebP when it has transparency). Files never
/// change once stored, so each thumbnail is made once, cached on disk by content hash and
/// revalidated with its ETag.
pub async fn thumbnail(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path((item, version, file)): Path<(String, i64, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    let (path, _, _, sha, _) = attachment(&s, &caller, &item, version, &file).await?;
    serve_thumbnail(&s, path, &sha, &headers).await
}
pub(crate) async fn serve_thumbnail(
    s: &State,
    path: PathBuf,
    sha: &str,
    headers: &HeaderMap,
) -> Result<Response> {
    let etag = format!("\"t-{sha}\"");
    let cached = |builder: axum::http::response::Builder| {
        builder
            .header(header::ETAG, &etag)
            .header(header::CACHE_CONTROL, "private, max-age=604800")
    };
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h.split(',').any(|t| t.trim() == etag))
    {
        return Ok(cached(Response::builder().status(StatusCode::NOT_MODIFIED))
            .body(Body::empty())
            .unwrap());
    }
    let (bytes, content_type) = match cached_thumbnail(s, sha).await {
        Some(found) => found,
        None => render_thumbnail(s, path, sha).await?,
    };
    Ok(cached(Response::builder())
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, bytes.len())
        .body(Body::from(bytes))
        .unwrap())
}
/// Image limits shared by thumbnails. Memory is the constraint (the container has 512 MB): about
/// 160 MB of decoding covers a 48 MP photo, and only one such photo decodes at a time.
fn thumbnail_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(160 * 1024 * 1024);
    limits
}
async fn render_thumbnail(s: &State, path: PathBuf, sha: &str) -> Result<(Vec<u8>, &'static str)> {
    let no_preview = || {
        Error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "no_preview",
            "No preview for this file".into(),
        )
    };
    // The header says how much memory decoding needs, before any of it is spent.
    let probe = path.clone();
    let pixels = tokio::task::spawn_blocking(move || -> anyhow::Result<u64> {
        let (width, height) = image::ImageReader::open(probe)?
            .with_guessed_format()?
            .into_dimensions()?;
        Ok(width as u64 * height as u64)
    })
    .await
    .map_err(|_| Error::bad("The preview could not be generated"))?
    .map_err(|_| no_preview())?;
    let weight = if pixels > BIG_IMAGE_PIXELS {
        thumbnail_permits()
    } else {
        1
    };
    let permit = s
        .thumbnails
        .clone()
        .acquire_many_owned(weight as u32)
        .await
        .map_err(|_| Error::bad("The server is shutting down"))?;
    // Whoever held the permit before may have made this very thumbnail while we waited.
    if let Some(found) = cached_thumbnail(s, sha).await {
        return Ok(found);
    }
    let (bytes, ext, content_type) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
        reader.limits(thumbnail_limits());
        let img = reader.decode()?.thumbnail(256, 256);
        let mut result = Vec::new();
        // Many PNGs carry an alpha channel that is fully opaque; only real transparency needs
        // the lossless format.
        let rgba = img.color().has_alpha().then(|| img.to_rgba8());
        if let Some(img) = rgba.filter(|i| i.pixels().any(|p| p[3] < 255)) {
            image::codecs::webp::WebPEncoder::new_lossless(&mut result).encode(
                &img,
                img.width(),
                img.height(),
                image::ExtendedColorType::Rgba8,
            )?;
            Ok::<_, anyhow::Error>((result, "webp", "image/webp"))
        } else {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut result, 80)
                .encode_image(&img.to_rgb8())?;
            Ok((result, "jpg", "image/jpeg"))
        }
    })
    .await
    .map_err(|_| Error::bad("The preview could not be generated"))?
    .map_err(|_| no_preview())?;
    let target = thumb_path(s, sha, ext);
    tokio::fs::create_dir_all(target.parent().unwrap()).await?;
    let temp = target.with_extension(format!("{}.tmp", id()));
    tokio::fs::write(&temp, &bytes).await?;
    tokio::fs::rename(&temp, &target).await?;
    Ok((bytes, content_type))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=3-", 10).unwrap(), (3, 9));
        assert_eq!(parse_range("bytes=-3", 10).unwrap(), (7, 9));
        assert!(parse_range("bytes=10-", 10).is_err());
        assert!(parse_range("bytes=1-2,4-5", 10).is_err());
        assert!(parse_range("bytes=0-", 0).is_err());
    }
}
