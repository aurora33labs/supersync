use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
pub use reqwest::Method;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use supersync_core::*;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

#[derive(Clone)]
pub struct Client {
    base: String,
    token: String,
    http: reqwest::Client,
}
#[derive(Clone, Default)]
pub struct TransferControl {
    pub paused: Arc<AtomicBool>,
    pub progress: Option<Arc<dyn Fn(u64, u64) + Send + Sync>>,
}
impl TransferControl {
    pub fn check(&self) -> Result<()> {
        if self.paused.load(Ordering::Relaxed) {
            bail!("Transfer paused; resume it manually");
        }
        Ok(())
    }
    fn report(&self, offset: u64, total: u64) {
        if let Some(callback) = &self.progress {
            callback(offset, total);
        }
    }
}
#[derive(Debug)]
pub struct RemoteError {
    pub status: u16,
    pub error: ApiError,
}
impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({}): {}",
            self.error.code, self.status, self.error.message
        )
    }
}
impl std::error::Error for RemoteError {}
#[derive(Serialize, Deserialize)]
struct UploadCheckpoint {
    server: String,
    project: String,
    id: String,
    sha256: String,
    size: u64,
}
impl Client {
    pub fn new(base: &str, token: impl Into<String>) -> Result<Self> {
        let url = url::Url::parse(base)?;
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !matches!(url.path(), "" | "/")
        {
            bail!("Use the server root URL without credentials or parameters");
        }
        if url.scheme() != "https" && !(url.scheme() == "http" && private_link(&url)) {
            bail!(
                "HTTPS is required; plain HTTP is only allowed on loopback or a Tailscale address"
            );
        }
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            base: base.trim_end_matches('/').into(),
            token: token.into(),
            http,
        })
    }
    pub fn server(&self) -> &str {
        &self.base
    }
    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}/api/v1{}", self.base, path))
            .bearer_auth(&self.token)
    }
    async fn checked(response: reqwest::Response) -> Result<reqwest::Response> {
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status().as_u16();
        let error = response.json::<ApiError>().await.unwrap_or(ApiError {
            code: "http_error".into(),
            message: format!("The server answered HTTP {status}"),
        });
        Err(RemoteError { status, error }.into())
    }
    pub async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        input: Option<&serde_json::Value>,
    ) -> Result<T> {
        let mut request = self.request(method, path);
        if let Some(input) = input {
            request = request.json(input);
        }
        let response = Self::checked(request.send().await?).await?;
        Ok(response.json().await?)
    }
    pub async fn empty(
        &self,
        method: Method,
        path: &str,
        input: Option<&serde_json::Value>,
    ) -> Result<()> {
        let mut request = self.request(method, path);
        if let Some(input) = input {
            request = request.json(input);
        }
        Self::checked(request.send().await?).await?;
        Ok(())
    }
    /// Signs in; fails with a clear message when the account needs a two-step code
    /// (use `login_step` and `login_code` for those).
    pub async fn login(&self, username: String, password: String) -> Result<Session> {
        match self.login_step(username, password).await? {
            LoginStep::Session(session) => Ok(session),
            LoginStep::Code(_) => {
                anyhow::bail!("This account uses two-step sign-in; a code is required")
            }
        }
    }
    /// First step of signing in: a session, or a challenge to answer with a two-step code.
    pub async fn login_step(&self, username: String, password: String) -> Result<LoginStep> {
        let value: serde_json::Value = self
            .call(
                Method::POST,
                "/auth/login",
                Some(&serde_json::to_value(Login { username, password })?),
            )
            .await?;
        if value["mfa_required"] == serde_json::Value::Bool(true) {
            let challenge = value["challenge"].as_str().context("Missing challenge")?;
            return Ok(LoginStep::Code(challenge.to_string()));
        }
        Ok(LoginStep::Session(serde_json::from_value(value)?))
    }
    /// Second step: the 6-digit code from the authenticator app, or a recovery code.
    pub async fn login_code(&self, challenge: String, code: String) -> Result<Session> {
        self.call(
            Method::POST,
            "/auth/mfa",
            Some(&serde_json::json!({"challenge": challenge, "code": code})),
        )
        .await
    }
    pub async fn projects(&self) -> Result<Vec<Project>> {
        self.call(Method::GET, "/projects", None).await
    }
    pub async fn items(&self, project: &str, cursor: Option<i64>) -> Result<Page<ItemSummary>> {
        self.call(
            Method::GET,
            &format!("/projects/{project}/items?cursor={}", cursor.unwrap_or(0)),
            None,
        )
        .await
    }
    pub async fn revision(&self, item: &str, version: Option<i64>) -> Result<Revision> {
        let path = version
            .map(|v| format!("/items/{item}/revisions/{v}"))
            .unwrap_or(format!("/items/{item}"));
        self.call(Method::GET, &path, None).await
    }
    pub async fn publish(
        &self,
        project: &str,
        input: &Publication,
        key: &str,
    ) -> Result<Published> {
        let response = Self::checked(
            self.request(Method::POST, &format!("/projects/{project}/items"))
                .header("Idempotency-Key", key)
                .json(input)
                .send()
                .await?,
        )
        .await?;
        Ok(response.json().await?)
    }
    pub async fn revise(&self, item: &str, input: &Publication) -> Result<Published> {
        let key = hex::encode(Sha256::digest(format!(
            "{item}:{}",
            serde_json::to_string(input)?
        )));
        let response = Self::checked(
            self.request(Method::POST, &format!("/items/{item}/revisions"))
                .header("Idempotency-Key", key)
                .json(input)
                .send()
                .await?,
        )
        .await?;
        Ok(response.json().await?)
    }
    pub async fn upload_status(&self, id: &str) -> Result<UploadStatus> {
        self.call(Method::GET, &format!("/uploads/{id}"), None)
            .await
    }
    pub async fn upload(
        &self,
        project: &str,
        path: &Path,
        checkpoint: &Path,
        control: &TransferControl,
    ) -> Result<String> {
        control.check()?;
        let (size, sha) = file_hash(path).await?;
        control.check()?;
        let existing = tokio::fs::read(checkpoint)
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice::<UploadCheckpoint>(&bytes).ok())
            .filter(|c| {
                c.server == self.base && c.project == project && c.sha256 == sha && c.size == size
            });
        let existing_status = if let Some(c) = existing {
            match self.upload_status(&c.id).await {
                Ok(status) => Some(status),
                Err(e)
                    if e.downcast_ref::<RemoteError>()
                        .is_some_and(|e| e.status == 404) =>
                {
                    None
                }
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        let mut status = if let Some(status) = existing_status {
            status
        } else {
            let name = path
                .file_name()
                .context("Invalid file name")?
                .to_string_lossy()
                .into_owned();
            let media_type = match path
                .extension()
                .and_then(|p| p.to_str())
                .map(|p| p.to_lowercase())
                .as_deref()
            {
                Some("png") => "image/png",
                Some("jpg" | "jpeg") => "image/jpeg",
                Some("webp") => "image/webp",
                _ => "application/octet-stream",
            };
            let status: UploadStatus = self
                .call(
                    Method::POST,
                    &format!("/projects/{project}/uploads"),
                    Some(&serde_json::to_value(UploadRequest {
                        name,
                        size,
                        sha256: sha.clone(),
                        media_type: media_type.into(),
                    })?),
                )
                .await?;
            write_json(
                checkpoint,
                &UploadCheckpoint {
                    server: self.base.clone(),
                    project: project.into(),
                    id: status.id.clone(),
                    sha256: sha.clone(),
                    size,
                },
            )
            .await?;
            status
        };
        if status.complete {
            return Ok(status.id);
        }
        let mut file = tokio::fs::File::open(path).await?;
        file.seek(std::io::SeekFrom::Start(status.offset)).await?;
        let mut buffer = vec![0; CHUNK_SIZE];
        control.report(status.offset, size);
        while status.offset < size {
            control.check()?;
            // A single read may return less than a full chunk; fill it so each PATCH sends CHUNK_SIZE.
            let want = (size - status.offset).min(CHUNK_SIZE as u64) as usize;
            let mut n = 0;
            while n < want {
                let read = file.read(&mut buffer[n..want]).await?;
                if read == 0 {
                    break;
                }
                n += read;
            }
            if n == 0 {
                bail!("The file changed during the upload");
            }
            let response = self
                .request(Method::PATCH, &format!("/uploads/{}", status.id))
                .header("Upload-Offset", status.offset)
                .header("Content-Type", "application/octet-stream")
                .body(buffer[..n].to_vec())
                .send()
                .await?;
            status = Self::checked(response).await?.json().await?;
            control.report(status.offset, size);
        }
        control.check()?;
        let finished: UploadStatus = self
            .call(
                Method::POST,
                &format!("/uploads/{}/finish", status.id),
                None,
            )
            .await?;
        Ok(finished.id)
    }
    pub async fn download(
        &self,
        item: &str,
        version: i64,
        attachment: &Attachment,
        out: &Path,
        control: &TransferControl,
    ) -> Result<()> {
        control.check()?;
        if tokio::fs::try_exists(out).await? {
            let (size, hash) = file_hash(out).await?;
            if size == attachment.size as u64 && hash == attachment.sha256 {
                return Ok(());
            }
            bail!("The destination exists; choose another name");
        }
        if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(parent).await?;
        }
        let partial = partial_path(out);
        let metadata = partial.with_extension("supersync-part.json");
        let identity = format!("{}:{item}:{version}:{}", self.base, attachment.sha256);
        if tokio::fs::try_exists(&partial).await? {
            let stored = tokio::fs::read_to_string(&metadata)
                .await
                .unwrap_or_default();
            if stored != identity {
                bail!("The partial file belongs to another download; choose another destination");
            }
        } else {
            tokio::fs::write(&metadata, &identity).await?;
            tokio::fs::File::create(&partial).await?;
        }
        let offset = tokio::fs::metadata(&partial).await?.len();
        let total = attachment.size as u64;
        if offset > total {
            bail!("Invalid partial file");
        }
        if offset < total {
            let response = Self::checked(
                self.request(
                    Method::GET,
                    &format!("/items/{item}/revisions/{version}/files/{}", attachment.id),
                )
                .header("Range", format!("bytes={offset}-"))
                .header("If-Range", format!("\"{}\"", attachment.sha256))
                .send()
                .await?,
            )
            .await?;
            if response.status() != StatusCode::PARTIAL_CONTENT {
                bail!("The server did not honour the resume request");
            }
            let expected = format!("bytes {offset}-{}/*", total - 1);
            let range = response
                .headers()
                .get("Content-Range")
                .and_then(|v| v.to_str().ok())
                .context("Falta Content-Range")?;
            if range != expected.replace('*', &total.to_string()) {
                bail!("The server returned a different range");
            }
            let mut file = tokio::fs::OpenOptions::new()
                .append(true)
                .open(&partial)
                .await?;
            let mut stream = response.bytes_stream();
            let mut received = offset;
            control.report(received, total);
            while let Some(chunk) = stream.next().await {
                control.check()?;
                let chunk = chunk?;
                if received + chunk.len() as u64 > total {
                    bail!("The download is larger than expected");
                }
                file.write_all(&chunk).await?;
                received += chunk.len() as u64;
                control.report(received, total);
            }
            file.sync_all().await?;
        }
        let (size, sha) = file_hash(&partial).await?;
        if size != total || sha != attachment.sha256 {
            bail!(
                "The download failed the integrity check; the partial file is kept for diagnosis"
            );
        }
        control.check()?;
        // Hard-link publication is atomic and never overwrites an existing destination.
        tokio::fs::hard_link(&partial, out)
            .await
            .context("Could not finish without overwriting the destination")?;
        tokio::fs::remove_file(partial).await?;
        let _ = tokio::fs::remove_file(metadata).await;
        Ok(())
    }
    pub async fn thumbnail(&self, item: &str, version: i64, file: &str) -> Result<Vec<u8>> {
        let response = Self::checked(
            self.request(
                Method::GET,
                &format!("/items/{item}/revisions/{version}/files/{file}/thumbnail"),
            )
            .send()
            .await?,
        )
        .await?;
        Ok(response.bytes().await?.to_vec())
    }
}
/// Plain HTTP is allowed only where the network itself is private and encrypted: this computer,
/// or a Tailscale address (100.64.0.0/10 or a `*.ts.net` name), whose traffic WireGuard encrypts.
fn private_link(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d == "localhost" || d.ends_with(".ts.net"),
        Some(url::Host::Ipv4(ip)) => {
            ip.is_loopback() || (ip.octets()[0] == 100 && (ip.octets()[1] & 0xC0) == 64)
        }
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}
pub enum LoginStep {
    Session(Session),
    /// Two-step sign-in is on: answer this challenge with `login_code`.
    Code(String),
}
pub async fn file_hash(path: &Path) -> Result<(u64, String)> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0; CHUNK_SIZE];
    loop {
        let n = file.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        size += n as u64;
    }
    Ok((size, hex::encode(hasher.finalize())))
}
pub async fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        tokio::fs::create_dir_all(parent).await?;
    }
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    tokio::fs::write(&temp, serde_json::to_vec_pretty(value)?).await?;
    tokio::fs::rename(temp, path).await?;
    Ok(())
}
pub fn partial_path(out: &Path) -> PathBuf {
    let mut name = out.as_os_str().to_os_string();
    name.push(".supersync.part");
    PathBuf::from(name)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_https() {
        assert!(Client::new("https://example.com", "").is_ok());
        assert!(Client::new("http://127.0.0.1:8787", "").is_ok());
        assert!(Client::new("http://example.com", "").is_err());
        assert!(Client::new("http://100.117.196.31:8788", "").is_ok());
        assert!(Client::new("http://box.tail4f4118.ts.net:8788", "").is_ok());
        assert!(Client::new("http://100.128.0.1", "").is_err());
        assert!(Client::new("https://user:secret@example.com", "").is_err());
    }
}
