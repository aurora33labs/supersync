pub mod admin;
mod audit;
mod auth;
pub mod backup;
mod bulk;
pub mod cleanup;
mod comments;
mod content;
pub mod guard;
pub mod health;
pub mod instance;
pub mod mail;
mod mcp;
mod mfa;
mod oauth;
pub mod oidc;
mod search;
mod shares;
mod transfers;
pub mod webhooks;
pub mod workflow;
mod zipstream;

use axum::{
    Json, Router,
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};
use supersync_core::ApiError;
use tokio::sync::{Mutex, Semaphore};

#[derive(Clone, Debug)]
pub struct Config {
    pub data_dir: PathBuf,
    pub max_file_size: u64,
    pub storage_budget: u64,
    /// Built web UI served at `/`; `None` serves only the API.
    pub web_dir: Option<PathBuf>,
    /// Mark the session cookie `Secure`; off only for plain-HTTP loopback development.
    pub secure_cookies: bool,
    /// Canonical external URL (`https://files.example.com`), without a trailing slash.
    /// Used for links handed to agents and emails; falls back to request headers.
    pub public_url: Option<String>,
    /// Trust `X-Forwarded-*` headers from a reverse proxy (client IP, host, scheme).
    pub trust_proxy: bool,
    /// Addresses of the proxies allowed to set those headers; empty trusts any peer.
    pub trusted_proxies: Vec<guard::Cidr>,
    /// Header carrying the client IP behind a trusted proxy (e.g. `CF-Connecting-IP`);
    /// `None` uses the last `X-Forwarded-For` hop.
    pub client_ip_header: Option<String>,
    /// Free disk space every upload must leave untouched.
    pub disk_reserve: u64,
    /// Bearer token for `GET /metrics`; `None` disables the endpoint.
    pub metrics_token: Option<String>,
    /// Bearer token that adds the checks to `GET /api/aurora/health`; `None` never shows them.
    pub health_token: Option<String>,
    /// Outgoing email; `None` turns email features off.
    pub smtp: Option<mail::Smtp>,
    /// Single sign-on through an OpenID Connect provider.
    pub oidc: Option<oidc::OidcConfig>,
    /// Language for names the server picks itself (default workflow statuses): `en` or `es`.
    pub default_locale: String,
}
impl Config {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            max_file_size: supersync_core::DEFAULT_MAX_FILE_SIZE,
            storage_budget: 10 * 1024 * 1024 * 1024,
            web_dir: None,
            secure_cookies: true,
            public_url: None,
            trust_proxy: false,
            trusted_proxies: Vec::new(),
            client_ip_header: None,
            disk_reserve: 256 * 1024 * 1024,
            metrics_token: None,
            health_token: None,
            smtp: None,
            oidc: None,
            default_locale: "en".into(),
        }
    }
}
pub struct App {
    pub db: SqlitePool,
    pub config: Config,
    pub writes: Mutex<()>,
    /// Decodes for thumbnails; photos above ~16 MP take every permit. See `transfers`.
    pub thumbnails: Arc<Semaphore>,
    /// MCP image views decode separately, so an assistant can't starve the web previews.
    pub mcp_images: Arc<Semaphore>,
    pub password_jobs: Arc<Semaphore>,
    pub limits: guard::Limiter,
    /// Serialises work on one upload (chunks, finish) without blocking the whole instance.
    pub upload_locks: KeyedLocks,
    /// Hash of the first-run setup code while the server has no accounts.
    pub setup: Mutex<Option<String>>,
    /// Responses by status class (1xx–5xx), for `/metrics`.
    pub responses: [std::sync::atomic::AtomicU64; 5],
    pub started: std::time::Instant,
    /// The OpenID provider's discovery document, fetched on first use.
    pub oidc_discovery: tokio::sync::OnceCell<serde_json::Value>,
    /// Unix time the hourly maintenance last finished; 0 until it first does.
    pub maintenance_at: std::sync::atomic::AtomicI64,
    /// Last SMTP probe for `/api/aurora/health`, reused for a minute.
    pub smtp_probe: std::sync::Mutex<Option<(std::time::Instant, health::Check)>>,
    /// When and from where each token's use was last written, so most requests skip the write.
    pub token_uses: std::sync::Mutex<HashMap<String, (std::time::Instant, String)>>,
}
pub type State = Arc<App>;

/// One async mutex per key, created on demand and dropped when nobody holds it.
#[derive(Default)]
pub struct KeyedLocks(std::sync::Mutex<HashMap<String, std::sync::Weak<Mutex<()>>>>);
impl KeyedLocks {
    pub async fn lock(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let mutex = {
            let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
            map.retain(|_, m| m.strong_count() > 0);
            match map.get(key).and_then(std::sync::Weak::upgrade) {
                Some(m) => m,
                None => {
                    let m = Arc::new(Mutex::new(()));
                    map.insert(key.to_string(), Arc::downgrade(&m));
                    m
                }
            }
        };
        mutex.lock_owned().await
    }
}
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
pub struct Error(pub StatusCode, pub &'static str, pub String);
impl Error {
    /// Give the error a specific machine-readable code so clients can translate it.
    pub fn code(mut self, code: &'static str) -> Self {
        self.1 = code;
        self
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, "invalid_request", message.into())
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, "conflict", message.into())
    }
    pub fn forbidden() -> Self {
        Self(
            StatusCode::FORBIDDEN,
            "forbidden",
            "You do not have permission for this action".into(),
        )
    }
    pub fn unauthorized() -> Self {
        Self(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Your session is invalid or expired".into(),
        )
    }
    pub fn missing() -> Self {
        Self(StatusCode::NOT_FOUND, "not_found", "Not found".into())
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(ApiError {
                code: self.1.into(),
                message: self.2,
            }),
        )
            .into_response()
    }
}
macro_rules! internal_error { ($($kind:ty),*) => { $(impl From<$kind> for Error { fn from(e: $kind) -> Self { tracing::error!(error = %e, "request failed"); Self(StatusCode::INTERNAL_SERVER_ERROR,"internal_error","The operation could not be completed".into()) } })* }; }
internal_error!(sqlx::Error, std::io::Error, serde_json::Error);
pub fn now() -> String {
    Utc::now().to_rfc3339()
}
pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub fn secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}
pub fn hash(data: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(data.as_ref()))
}
pub fn text(value: &str, max: usize, field: &str) -> Result<()> {
    if value.trim().is_empty() || value.len() > max {
        return Err(Error::bad(format!("{field}: invalid length")).code("invalid_length"));
    }
    Ok(())
}

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Opens the data directory for the server: creates it if needed and brings the schema up to
/// date, keeping a copy of the database from before any pending migration.
pub async fn open(config: Config) -> anyhow::Result<State> {
    tokio::fs::create_dir_all(config.data_dir.join("blobs")).await?;
    tokio::fs::create_dir_all(config.data_dir.join("uploads")).await?;
    tokio::fs::create_dir_all(config.data_dir.join("thumbs")).await?;
    let db = connect(&config, true).await?;
    let pending = pending_migrations(&db).await?;
    if let Some(applied) = pending.applied
        && !pending.missing.is_empty()
    {
        backup_before_migrating(&db, &config.data_dir, applied).await?;
    }
    MIGRATOR.run(&db).await?;
    let filled = workflow::backfill(&db, &config.default_locale)
        .await
        .map_err(|e| anyhow::anyhow!("workflow backfill: {}", e.2))?;
    if filled > 0 {
        tracing::info!(
            projects = filled,
            "gave projects without a workflow the default one"
        );
    }
    Ok(state(db, config))
}
/// Opens an existing data directory for maintenance commands (snapshot, invite, reset, gc)
/// without touching the schema. A backup sidecar may run another image than the server, so a
/// schema that does not match this binary is an error instead of a migration.
pub async fn open_existing(config: Config) -> anyhow::Result<State> {
    let file = config.data_dir.join("supersync.sqlite");
    if !tokio::fs::try_exists(&file).await? {
        anyhow::bail!(
            "No database at {}; start the server once to create it",
            file.display()
        );
    }
    let db = connect(&config, false).await?;
    let pending = pending_migrations(&db).await?;
    if !pending.missing.is_empty() || !pending.unknown.is_empty() {
        anyhow::bail!(
            "The database schema (migration {}) does not match this supersync-server {} (migration {}); run the same version as the server",
            pending.applied.unwrap_or(0),
            env!("CARGO_PKG_VERSION"),
            MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0)
        );
    }
    Ok(state(db, config))
}
async fn connect(config: &Config, create: bool) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(config.data_dir.join("supersync.sqlite"))
        .create_if_missing(create)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        // Safe with WAL: a power cut may lose the last commits, never corrupt the database.
        .synchronous(sqlx::sqlite::SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(10));
    Ok(SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await?)
}
struct Pending {
    /// Latest applied migration; `None` for a new database.
    applied: Option<i64>,
    /// In this binary but not applied yet.
    missing: Vec<i64>,
    /// Applied by a newer binary.
    unknown: Vec<i64>,
}
async fn pending_migrations(db: &SqlitePool) -> anyhow::Result<Pending> {
    let table: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='_sqlx_migrations')",
    )
    .fetch_one(db)
    .await?;
    let applied: Vec<i64> = if table {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success=1")
            .fetch_all(db)
            .await?
    } else {
        vec![]
    };
    let known: Vec<i64> = MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .map(|m| m.version)
        .collect();
    Ok(Pending {
        applied: table.then(|| applied.iter().copied().max().unwrap_or(0)),
        missing: known
            .iter()
            .filter(|v| !applied.contains(v))
            .copied()
            .collect(),
        unknown: applied
            .iter()
            .filter(|v| !known.contains(v))
            .copied()
            .collect(),
    })
}
/// Copies of the database taken before migrations; older ones are removed.
const PRE_MIGRATE_KEEP: usize = 3;
/// `VACUUM INTO pre-migrate-<version>.sqlite`, so a bad migration can be undone without the
/// off-site backup. Starting without that copy is refused: migrations are not reversible.
async fn backup_before_migrating(
    db: &SqlitePool,
    data: &std::path::Path,
    version: i64,
) -> anyhow::Result<()> {
    let target = data.join(format!("pre-migrate-{version}.sqlite"));
    // A copy left by an earlier failed start is older than the database now.
    if tokio::fs::try_exists(&target).await? {
        tokio::fs::remove_file(&target).await?;
    }
    let path = target
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("The data directory path is not UTF-8"))?;
    sqlx::query("VACUUM INTO ?")
        .bind(path)
        .execute(db)
        .await
        .map_err(|e| anyhow::anyhow!("could not copy the database before migrating: {e}"))?;
    tracing::info!(path, "copied the database before migrating");
    let mut copies = vec![];
    let mut dir = tokio::fs::read_dir(data).await?;
    while let Some(entry) = dir.next_entry().await? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(v) = name
            .strip_prefix("pre-migrate-")
            .and_then(|n| n.strip_suffix(".sqlite"))
            .and_then(|n| n.parse::<i64>().ok())
        {
            copies.push((v, entry.path()));
        }
    }
    copies.sort();
    let excess = copies.len().saturating_sub(PRE_MIGRATE_KEEP);
    for (_, old) in copies.into_iter().take(excess) {
        tokio::fs::remove_file(&old).await?;
    }
    Ok(())
}
fn state(db: SqlitePool, config: Config) -> State {
    Arc::new(App {
        db,
        config,
        writes: Mutex::new(()),
        thumbnails: Arc::new(Semaphore::new(transfers::thumbnail_permits())),
        mcp_images: Arc::new(Semaphore::new(1)),
        password_jobs: Arc::new(Semaphore::new(2)),
        limits: guard::Limiter::default(),
        upload_locks: KeyedLocks::default(),
        setup: Mutex::new(None),
        responses: Default::default(),
        started: std::time::Instant::now(),
        oidc_discovery: Default::default(),
        maintenance_at: Default::default(),
        smtp_probe: Default::default(),
        token_uses: Default::default(),
    })
}
pub fn router(state: State) -> Router {
    let web_dir = state.config.web_dir.clone();
    let api = Router::new()
        .route("/api/v1/instance", get(instance::instance))
        .route("/api/v1/setup", post(instance::setup))
        .route(
            "/health",
            get(|| async {
                Json(serde_json::json!({"status":"ok","version":env!("CARGO_PKG_VERSION")}))
            }),
        )
        .route("/ready", get(ready))
        .route("/api/aurora/health", get(health::aurora))
        .route("/metrics", get(metrics))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/accept", post(auth::accept))
        .route("/api/v1/auth/reset", post(auth::reset_password))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route(
            "/api/v1/me",
            get(auth::me).patch(auth::update_me).delete(auth::delete_me),
        )
        .route("/api/v1/me/password", post(auth::change_password))
        .route("/api/v1/auth/mfa", post(mfa::answer))
        .route("/api/v1/auth/forgot", post(mail::forgot))
        .route("/api/v1/auth/oidc/start", get(oidc::start))
        .route("/api/v1/auth/oidc/callback", get(oidc::callback))
        .route(
            "/api/v1/me/identities",
            get(oidc::identities).post(oidc::link),
        )
        .route(
            "/api/v1/me/identities/{identity}",
            axum::routing::delete(oidc::unlink),
        )
        .route("/api/v1/auth/verify-email", post(mail::verify_email))
        .route(
            "/api/v1/me/email",
            post(mail::set_email).delete(mail::cancel_email),
        )
        .route("/api/v1/users", get(auth::search_users))
        .route("/api/v1/projects/{project}/cleanup", get(cleanup::list))
        .route(
            "/api/v1/projects/{project}/cleanup/dismiss",
            post(cleanup::dismiss),
        )
        .route("/api/v1/admin/cleanup", get(cleanup::overview))
        .route("/api/v1/admin/email/test", post(mail::test))
        .route("/api/v1/me/totp/setup", post(mfa::setup))
        .route("/api/v1/me/totp/enable", post(mfa::enable))
        .route("/api/v1/me/totp/disable", post(mfa::disable))
        .route("/api/v1/me/totp/recovery", post(mfa::regenerate))
        .route("/api/v1/invites/lookup", post(auth::lookup_invite))
        .route("/api/v1/invites/join", post(auth::join))
        .route(
            "/api/v1/tokens",
            get(auth::list_tokens).post(auth::create_token),
        )
        .route(
            "/api/v1/tokens/{token_hash}",
            axum::routing::delete(auth::revoke_token).patch(auth::rename_token),
        )
        .route(
            "/api/v1/tokens/{token_hash}/events",
            get(auth::token_events),
        )
        .route(
            "/api/v1/projects",
            get(content::projects).post(content::create_project),
        )
        .route(
            "/api/v1/projects/{project}",
            axum::routing::patch(content::update_project).delete(content::delete_project),
        )
        .route(
            "/api/v1/projects/{project}/cover",
            get(content::cover)
                .put(content::set_cover)
                .delete(content::remove_cover),
        )
        .route(
            "/api/v1/projects/{project}/leave",
            post(content::leave_project),
        )
        .route(
            "/api/v1/projects/{project}/transfer",
            post(content::transfer_project),
        )
        .route(
            "/api/v1/projects/{project}/members",
            get(content::members).put(content::set_member),
        )
        .route(
            "/api/v1/projects/{project}/members/{user}",
            axum::routing::delete(content::remove_member),
        )
        .route("/api/v1/projects/{project}/invites", post(auth::invite))
        .route(
            "/api/v1/projects/{project}/items",
            get(content::items).post(content::publish),
        )
        .route("/api/v1/projects/{project}/events", get(content::events))
        .route(
            "/api/v1/projects/{project}/uploads",
            post(transfers::create),
        )
        .route(
            "/api/v1/uploads/{upload}",
            get(transfers::status)
                .patch(transfers::chunk)
                .delete(transfers::cancel),
        )
        .route("/api/v1/uploads/{upload}/finish", post(transfers::finish))
        .route(
            "/api/v1/items/{item}",
            get(content::item).delete(content::trash),
        )
        .route(
            "/api/v1/items/{item}/revisions",
            get(content::history).post(content::revise),
        )
        .route(
            "/api/v1/items/{item}/revisions/{version}",
            get(content::revision),
        )
        .route("/api/v1/items/{item}/restore", post(content::restore))
        .route("/api/v1/items/{item}/untrash", post(content::untrash))
        .route("/api/v1/items/{item}/purge", post(content::purge))
        .route("/api/v1/search", get(search::search))
        .route(
            "/api/v1/items/{item}/revisions/{version}/zip",
            get(bulk::item_zip),
        )
        .route("/api/v1/projects/{project}/zip", get(bulk::project_zip))
        .route("/api/v1/items/{item}/move", post(bulk::move_item))
        .route("/api/v1/projects/{project}/tags", post(bulk::retag))
        .route(
            "/api/v1/projects/{project}/workflow",
            get(workflow::get).put(workflow::put),
        )
        .route(
            "/api/v1/projects/{project}/workflow/ack",
            post(workflow::ack),
        )
        .route("/api/v1/workflow/templates", get(workflow::templates))
        .route(
            "/api/v1/projects/{project}/status",
            post(workflow::set_many),
        )
        .route(
            "/api/v1/items/{item}/status",
            axum::routing::put(workflow::set),
        )
        .route("/api/v1/projects/{project}/usage", get(content::usage))
        .route("/api/v1/admin/projects", get(admin::projects))
        .route(
            "/api/v1/admin/projects/{project}",
            axum::routing::patch(admin::update_project),
        )
        .route(
            "/api/v1/items/{item}/shares",
            get(shares::list).post(shares::create),
        )
        .route(
            "/api/v1/shares/{share}",
            axum::routing::delete(shares::revoke),
        )
        .route("/api/v1/public/shares/{token}", get(shares::view))
        .route("/api/v1/public/shares/{token}/unlock", post(shares::unlock))
        .route(
            "/api/v1/public/shares/{token}/files/{file}",
            get(shares::file),
        )
        .route(
            "/api/v1/public/shares/{token}/files/{file}/thumbnail",
            get(shares::thumbnail),
        )
        .route(
            "/api/v1/items/{item}/comments",
            get(comments::list).post(comments::add),
        )
        .route(
            "/api/v1/comments/{comment}",
            axum::routing::patch(comments::edit).delete(comments::delete),
        )
        .route("/api/v1/notifications", get(comments::notifications))
        .route("/api/v1/notifications/read", post(comments::mark_read))
        .route(
            "/api/v1/projects/{project}/webhooks",
            get(webhooks::list).post(webhooks::create),
        )
        .route(
            "/api/v1/webhooks/{webhook}",
            axum::routing::patch(webhooks::update).delete(webhooks::delete),
        )
        .route("/api/v1/webhooks/{webhook}/test", post(webhooks::test))
        .route(
            "/api/v1/webhooks/{webhook}/deliveries",
            get(webhooks::deliveries),
        )
        .route("/api/v1/oauth/client", get(oauth::client_info))
        .route("/api/v1/oauth/approve", post(oauth::approve))
        .route("/api/v1/oauth/grants", get(oauth::grants))
        .route(
            "/api/v1/oauth/grants/{grant}",
            axum::routing::delete(oauth::revoke_grant),
        )
        .route("/api/v1/admin/audit", get(audit::list))
        .route("/api/v1/me/audit", get(audit::mine))
        .route(
            "/api/v1/items/{item}/revisions/{version}/files/{file}",
            get(transfers::download),
        )
        .route(
            "/api/v1/items/{item}/revisions/{version}/files/{file}/thumbnail",
            get(transfers::thumbnail),
        )
        .route("/api/v1/admin/status", get(admin::status))
        .route("/api/v1/admin/users", get(admin::users))
        .route(
            "/api/v1/admin/users/{user}",
            axum::routing::patch(admin::update_user).delete(admin::delete_user),
        )
        .route("/api/v1/admin/users/{user}/reset", post(admin::reset))
        .route("/api/v1/admin/invites", post(admin::invite))
        .route(
            "/api/v1/admin/instance",
            axum::routing::patch(instance::update),
        )
        .route(
            "/api/v1/openapi.json",
            get(|| async { Json(OPENAPI.clone()) }),
        )
        // Slow clients must not hold handlers forever; streamed transfers below are exempt.
        .layer(tower_http::timeout::TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(120),
        ))
        .route(
            "/api/v1/drop",
            get(mcp::drop_download).put(mcp::drop_upload),
        )
        .route("/api/v1/drop/status", get(mcp::drop_status))
        .merge(
            Router::new()
                .route_service("/mcp", mcp::service(state.clone()))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    mcp::authenticate,
                ))
                .layer(open_cors()),
        )
        // OAuth for MCP clients: discovery, registration and tokens. No cookies are involved,
        // so any origin may call them.
        .merge(
            Router::new()
                .route(
                    "/.well-known/oauth-protected-resource",
                    get(oauth::resource_metadata),
                )
                .route(
                    "/.well-known/oauth-protected-resource/mcp",
                    get(oauth::resource_metadata),
                )
                .route(
                    "/.well-known/oauth-authorization-server",
                    get(oauth::server_metadata),
                )
                .route("/api/v1/oauth/register", post(oauth::register))
                .route("/api/v1/oauth/token", post(oauth::token))
                .route("/api/v1/oauth/revoke", post(oauth::revoke))
                .layer(open_cors()),
        )
        // Unknown API paths stay JSON instead of falling through to the web UI.
        .route(
            "/api/{*rest}",
            axum::routing::any(|| async { Error::missing() }),
        )
        .layer(axum::extract::DefaultBodyLimit::max(
            supersync_core::CHUNK_SIZE + 1024,
        ))
        .with_state(state.clone());
    let app = match web_dir {
        Some(dir) => api.fallback_service(web(dir, state.clone())),
        None => api,
    };
    use tower_http::compression::{
        CompressionLayer,
        predicate::{DefaultPredicate, NotForContentType, Predicate},
    };
    use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
    // Text, JSON and scripts compress well; files are sent as stored so ranges keep working.
    let compressible = DefaultPredicate::new()
        .and(NotForContentType::const_new("application/octet-stream"))
        .and(NotForContentType::const_new("application/pdf"))
        .and(NotForContentType::const_new("application/zip"))
        .and(NotForContentType::const_new("video/"))
        .and(NotForContentType::const_new("audio/"));
    let counted = state.clone();
    app.layer(axum::middleware::from_fn_with_state(
        state,
        guard::security_headers,
    ))
    .layer(CompressionLayer::new().compress_when(compressible))
    .layer(axum::middleware::map_response(
        move |response: Response| {
            let class = (response.status().as_u16() / 100).clamp(1, 5) as usize - 1;
            counted.responses[class].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            async move { response }
        },
    ))
    .layer(PropagateRequestIdLayer::x_request_id())
    .layer(
        tower_http::trace::TraceLayer::new_for_http().make_span_with(
            |request: &axum::http::Request<axum::body::Body>| {
                let id = request
                    .headers()
                    .get("x-request-id")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                tracing::info_span!("request", method = %request.method(), uri = %log_path(request.uri().path()), request_id = %id)
            },
        ),
    )
    .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
}
/// The request path for logs, with public link tokens (which grant access) blanked out.
fn log_path(path: &str) -> std::borrow::Cow<'_, str> {
    for prefix in ["/s/", "/api/v1/public/shares/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            let tail = rest.find('/').map_or("", |i| &rest[i..]);
            return format!("{prefix}***{tail}").into();
        }
    }
    path.into()
}
/// Cross-origin access for bearer-token endpoints (browsers never send cookies with it).
fn open_cors() -> tower_http::cors::CorsLayer {
    use tower_http::cors::{Any, CorsLayer};
    CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any)
        .expose_headers([
            axum::http::header::WWW_AUTHENTICATE,
            axum::http::HeaderName::from_static("mcp-session-id"),
        ])
}
static OPENAPI: std::sync::LazyLock<serde_json::Value> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../docs/openapi.json"))
        .expect("valid OpenAPI document")
});
/// Static web UI with SPA fallback: unknown paths get `index.html` so client routes reload.
fn web(dir: PathBuf, state: State) -> Router {
    let index = dir.join("index.html");
    let files = tower_http::services::ServeDir::new(&dir)
        .fallback(tower_http::services::ServeFile::new(&index));
    Router::new()
        .route(
            "/s/{token}",
            get(
                move |axum::extract::State(s): axum::extract::State<State>,
                      axum::extract::Path(token): axum::extract::Path<String>| {
                    let index = index.clone();
                    async move { share_page(&s, &index, &token).await }
                },
            ),
        )
        .fallback_service(files)
        .layer(axum::middleware::map_response(web_headers))
        .with_state(state)
}
/// The web app's page for a public link, with preview tags for chat apps that unfurl it.
async fn share_page(s: &State, index: &std::path::Path, token: &str) -> Response {
    let Ok(html) = tokio::fs::read_to_string(index).await else {
        return Error::missing().into_response();
    };
    let html = match shares::preview_tags(s, token).await {
        Some(tags) => {
            // Drop the generic tags the preview replaces, then add the publication's own.
            let html: String = html
                .lines()
                .filter(|l| {
                    let l = l.trim_start();
                    !(l.starts_with(r#"<meta property="og:"#) || l.starts_with("<title>"))
                })
                .collect::<Vec<_>>()
                .join("\n");
            html.replacen("</head>", &format!("  {tags}\n  </head>"), 1)
        }
        None => html,
    };
    (
        [(
            axum::http::header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        )],
        html,
    )
        .into_response()
}
const WEB_CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' blob: data:; media-src 'self' blob:; worker-src 'self' blob:; font-src 'self' data:; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";
async fn web_headers(uri: axum::http::Uri, mut response: Response) -> Response {
    use axum::http::header;
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(WEB_CSP),
    );
    // Vite fingerprints everything under assets/, so it can be cached forever.
    let cache = if uri.path().starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}
/// Ready to take work: the database answers, the data folder accepts writes and there is more
/// free space than the reserve. Load balancers and orchestrators poll it.
async fn ready(axum::extract::State(s): axum::extract::State<State>) -> Response {
    let not_ready = |reason: &str| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"status":"unavailable","reason":reason})),
        )
            .into_response()
    };
    if sqlx::query("SELECT 1").execute(&s.db).await.is_err() {
        return not_ready("database");
    }
    let probe = s.config.data_dir.join(".ready");
    if tokio::fs::write(&probe, b"ok").await.is_err() {
        return not_ready("data directory is not writable");
    }
    if fs2::available_space(&s.config.data_dir).is_ok_and(|free| free < s.config.disk_reserve) {
        return not_ready("disk space below the reserve");
    }
    Json(serde_json::json!({"status":"ready"})).into_response()
}
/// Prometheus text format, behind `SUPERSYNC_METRICS_TOKEN`.
async fn metrics(
    axum::extract::State(s): axum::extract::State<State>,
    headers: axum::http::HeaderMap,
) -> Result<Response> {
    let expected = s
        .config
        .metrics_token
        .as_deref()
        .ok_or_else(Error::missing)?;
    let given = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .unwrap_or("");
    // Compare hashes so the check takes the same time however much of the token matches.
    if hash(given) != hash(expected) {
        return Err(Error::unauthorized());
    }
    let db = &s.db;
    let count = |sql: &'static str| sqlx::query_scalar::<_, i64>(sql).fetch_one(db);
    let users = count("SELECT count(*) FROM users").await?;
    let projects = count("SELECT count(*) FROM projects").await?;
    let items = count("SELECT count(*) FROM items WHERE trashed=0").await?;
    let used = count(transfers::RESERVED).await?;
    let pending = count("SELECT count(*) FROM uploads WHERE complete=0").await?;
    let free = fs2::available_space(&s.config.data_dir)?;
    let mut out = String::new();
    let mut gauge = |name: &str, help: &str, value: String| {
        out.push_str(&format!(
            "# HELP {name} {help}\n# TYPE {name} gauge\n{name} {value}\n"
        ));
    };
    gauge("supersync_users", "Accounts.", users.to_string());
    gauge("supersync_projects", "Projects.", projects.to_string());
    gauge(
        "supersync_items",
        "Publications outside the trash.",
        items.to_string(),
    );
    gauge(
        "supersync_storage_used_bytes",
        "Bytes reserved by uploads.",
        used.to_string(),
    );
    gauge(
        "supersync_storage_budget_bytes",
        "Storage budget.",
        s.config.storage_budget.to_string(),
    );
    gauge(
        "supersync_disk_free_bytes",
        "Free space on the data volume.",
        free.to_string(),
    );
    gauge(
        "supersync_pending_uploads",
        "Unfinished uploads.",
        pending.to_string(),
    );
    gauge(
        "supersync_uptime_seconds",
        "Seconds since start.",
        s.started.elapsed().as_secs().to_string(),
    );
    out.push_str("# HELP supersync_http_responses_total Responses by status class.\n# TYPE supersync_http_responses_total counter\n");
    for (i, n) in s.responses.iter().enumerate() {
        out.push_str(&format!(
            "supersync_http_responses_total{{class=\"{}xx\"}} {}\n",
            i + 1,
            n.load(std::sync::atomic::Ordering::Relaxed)
        ));
    }
    out.push_str(&format!(
        "# HELP supersync_build_info Version.\n# TYPE supersync_build_info gauge\nsupersync_build_info{{version=\"{}\"}} 1\n",
        env!("CARGO_PKG_VERSION")
    ));
    Ok((
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4",
        )],
        out,
    )
        .into_response())
}
#[derive(Deserialize)]
pub struct Name {
    pub name: String,
}
#[derive(Deserialize)]
pub struct Restore {
    pub version: i64,
    pub base_version: i64,
}
#[derive(Serialize)]
pub struct TokenResult {
    pub token: String,
    pub expires_at: i64,
}

#[cfg(test)]
mod tests {
    #[test]
    fn share_tokens_stay_out_of_logs() {
        assert_eq!(super::log_path("/s/abc123"), "/s/***");
        assert_eq!(
            super::log_path("/api/v1/public/shares/abc123/files/a.png/thumbnail"),
            "/api/v1/public/shares/***/files/a.png/thumbnail"
        );
        assert_eq!(super::log_path("/api/v1/items/x"), "/api/v1/items/x");
    }
}
