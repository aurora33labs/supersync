use clap::{Parser, Subcommand};
use std::{io::Read, path::PathBuf};
use supersync_server::{Config, admin, open, open_existing, router};
#[derive(Parser)]
#[command(
    name = "supersync-server",
    version,
    about = "Self-hosted SuperSync server"
)]
struct Args {
    #[arg(long, env = "SUPERSYNC_DATA_DIR", default_value = "data")]
    data_dir: PathBuf,
    /// Total bytes all uploads may use: a number with an optional unit (`50GiB`), or `auto`
    /// for the size of the data volume minus the disk reserve.
    #[arg(long, env = "SUPERSYNC_STORAGE_BUDGET", default_value = "10GiB")]
    storage_budget: String,
    /// Largest single file (`1GiB`).
    #[arg(long, env = "SUPERSYNC_MAX_FILE_SIZE", default_value = "1GiB")]
    max_file_size: String,
    /// Free disk space that uploads must never consume.
    #[arg(long, env = "SUPERSYNC_DISK_RESERVE", default_value = "256MiB")]
    disk_reserve: String,
    /// Public URL people and agents use, e.g. `https://files.example.com`.
    #[arg(long, env = "SUPERSYNC_PUBLIC_URL")]
    public_url: Option<String>,
    /// Trust `X-Forwarded-For/Host/Proto` from the reverse proxy in front of the server.
    #[arg(long, env = "SUPERSYNC_TRUST_PROXY", default_value_t = false)]
    trust_proxy: bool,
    /// Comma-separated addresses or ranges of the proxies allowed to set forwarded headers
    /// (`10.0.0.0/8,fd00::/8`); setting it also turns on `--trust-proxy`.
    #[arg(long, env = "SUPERSYNC_TRUSTED_PROXIES")]
    trusted_proxies: Option<String>,
    /// Header with the real client IP behind the proxy (e.g. `CF-Connecting-IP`); by default
    /// the last `X-Forwarded-For` hop. Only used with `--trust-proxy`.
    #[arg(long, env = "SUPERSYNC_CLIENT_IP_HEADER")]
    client_ip_header: Option<String>,
    /// Bearer token that unlocks `GET /metrics` (Prometheus); unset keeps the endpoint off.
    #[arg(long, env = "SUPERSYNC_METRICS_TOKEN", hide_env_values = true)]
    metrics_token: Option<String>,
    /// Bearer token that adds the checks to `GET /api/aurora/health` (Aurora Status).
    #[arg(long, env = "AURORA_HEALTH_TOKEN", hide_env_values = true)]
    aurora_health_token: Option<String>,
    /// Outgoing mail server: `smtps://user:pass@host:465` or `smtp://user:pass@host:587?tls=required`.
    #[arg(long, env = "SUPERSYNC_SMTP_URL", hide_env_values = true)]
    smtp_url: Option<String>,
    /// Sender of emails, e.g. `SuperSync <files@example.com>`.
    #[arg(long, env = "SUPERSYNC_SMTP_FROM")]
    smtp_from: Option<String>,
    /// OpenID Connect issuer for single sign-on, e.g. `https://accounts.google.com`.
    #[arg(long, env = "SUPERSYNC_OIDC_ISSUER")]
    oidc_issuer: Option<String>,
    #[arg(long, env = "SUPERSYNC_OIDC_CLIENT_ID")]
    oidc_client_id: Option<String>,
    #[arg(long, env = "SUPERSYNC_OIDC_CLIENT_SECRET", hide_env_values = true)]
    oidc_client_secret: Option<String>,
    /// Name on the sign-in button ("Sign in with …").
    #[arg(long, env = "SUPERSYNC_OIDC_NAME", default_value = "single sign-on")]
    oidc_name: String,
    /// Create accounts for new people with a verified email from the provider.
    #[arg(long, env = "SUPERSYNC_OIDC_AUTO_CREATE", default_value_t = false)]
    oidc_auto_create: bool,
    /// With auto-create, only these comma-separated email domains.
    #[arg(long, env = "SUPERSYNC_OIDC_ALLOWED_DOMAINS")]
    oidc_allowed_domains: Option<String>,
    #[arg(
        long,
        env = "SUPERSYNC_OIDC_SCOPES",
        default_value = "openid email profile"
    )]
    oidc_scopes: String,
    /// Language for names the server picks itself, like the default workflow: `en` or `es`.
    #[arg(long, env = "SUPERSYNC_DEFAULT_LOCALE", default_value = "en")]
    default_locale: String,
    /// Built web UI (apps/web/dist) to serve at `/`.
    #[arg(long, env = "SUPERSYNC_WEB_DIR")]
    web_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Run the HTTP server
    Serve {
        /// Listen address; defaults to `0.0.0.0:$PORT` when `PORT` is set, else `127.0.0.1:8787`.
        #[arg(long, env = "SUPERSYNC_BIND")]
        bind: Option<String>,
    },
    /// Create an administrator; reads the password from stdin
    CreateAdmin { username: String },
    /// Print a single-use link code for a new account
    Invite,
    /// Print a one-hour password reset code
    Reset { username: String },
    /// Write a consistent snapshot (database and referenced files) for backups
    Snapshot {
        #[arg(long)]
        out: PathBuf,
    },
    /// Remove abandoned uploads and expired codes
    Gc,
}

/// Parse `1073741824`, `512MiB`, `10GiB`, `1.5GB`… into bytes.
fn parse_size(value: &str) -> anyhow::Result<u64> {
    let value = value.trim();
    let split = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let number: f64 = number
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid size: {value}"))?;
    let factor: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" => 1_000,
        "kib" => 1 << 10,
        "m" | "mb" => 1_000_000,
        "mib" => 1 << 20,
        "g" | "gb" => 1_000_000_000,
        "gib" => 1 << 30,
        "t" | "tb" => 1_000_000_000_000,
        "tib" => 1 << 40,
        other => anyhow::bail!("unknown size unit {other:?} in {value}"),
    };
    Ok((number * factor as f64) as u64)
}

fn listen_address(bind: Option<String>) -> String {
    bind.or_else(|| {
        std::env::var("PORT")
            .ok()
            .filter(|p| !p.is_empty())
            .map(|p| format!("0.0.0.0:{p}"))
    })
    .unwrap_or_else(|| "127.0.0.1:8787".into())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutting down");
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "supersync_server=info,tower_http=info".into());
    // SUPERSYNC_LOG_FORMAT=json writes one JSON object per line for log collectors.
    if std::env::var("SUPERSYNC_LOG_FORMAT").is_ok_and(|v| v.eq_ignore_ascii_case("json")) {
        tracing_subscriber::fmt()
            .json()
            .with_writer(std::io::stderr)
            .with_env_filter(filter)
            .init();
    } else {
        tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_env_filter(filter)
            .init();
    }
    let args = Args::parse();
    let mut cfg = Config::new(args.data_dir.clone());
    cfg.max_file_size = parse_size(&args.max_file_size)?;
    cfg.disk_reserve = parse_size(&args.disk_reserve)?;
    cfg.storage_budget = if args.storage_budget.trim().eq_ignore_ascii_case("auto") {
        std::fs::create_dir_all(&args.data_dir)?;
        fs2::total_space(&args.data_dir)?.saturating_sub(cfg.disk_reserve)
    } else {
        parse_size(&args.storage_budget)?
    };
    cfg.default_locale = args.default_locale.trim().to_lowercase();
    cfg.web_dir = args.web_dir.filter(|d| d.join("index.html").is_file());
    cfg.metrics_token = args.metrics_token.filter(|t| t.len() >= 16);
    cfg.health_token = args.aurora_health_token.filter(|t| !t.trim().is_empty());
    cfg.smtp = match (
        args.smtp_url.filter(|u| !u.is_empty()),
        args.smtp_from.filter(|f| !f.is_empty()),
    ) {
        (Some(url), Some(from)) => Some(supersync_server::mail::Smtp { url, from }),
        (Some(_), None) => anyhow::bail!("SUPERSYNC_SMTP_FROM is required with SUPERSYNC_SMTP_URL"),
        _ => None,
    };
    if let Some(issuer) = args.oidc_issuer.filter(|i| !i.is_empty()) {
        let (Some(client_id), Some(client_secret)) = (args.oidc_client_id, args.oidc_client_secret)
        else {
            anyhow::bail!(
                "SUPERSYNC_OIDC_CLIENT_ID and SUPERSYNC_OIDC_CLIENT_SECRET are required with SUPERSYNC_OIDC_ISSUER"
            );
        };
        if cfg.public_url.is_none() {
            anyhow::bail!(
                "SUPERSYNC_PUBLIC_URL is required for single sign-on (it forms the redirect address)"
            );
        }
        cfg.oidc = Some(supersync_server::oidc::OidcConfig {
            issuer: issuer.trim_end_matches('/').to_string(),
            client_id,
            client_secret,
            name: args.oidc_name,
            auto_create: args.oidc_auto_create,
            allowed_domains: args
                .oidc_allowed_domains
                .iter()
                .flat_map(|d| d.split(','))
                .map(|d| d.trim().trim_start_matches('@').to_lowercase())
                .filter(|d| !d.is_empty())
                .collect(),
            scopes: args.oidc_scopes,
        });
    }
    cfg.trusted_proxies = args
        .trusted_proxies
        .iter()
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.parse().map_err(anyhow::Error::msg))
        .collect::<anyhow::Result<_>>()?;
    cfg.trust_proxy = args.trust_proxy || !cfg.trusted_proxies.is_empty();
    cfg.client_ip_header = args
        .client_ip_header
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty());
    cfg.public_url = args
        .public_url
        .map(|u| u.trim().trim_end_matches('/').to_string())
        .filter(|u| !u.is_empty());
    if let Some(url) = &cfg.public_url
        && !(url.starts_with("https://") || url.starts_with("http://"))
    {
        anyhow::bail!("SUPERSYNC_PUBLIC_URL must start with https:// or http://");
    }
    if cfg.trust_proxy && cfg.public_url.is_none() {
        tracing::warn!(
            "SUPERSYNC_TRUST_PROXY is on without SUPERSYNC_PUBLIC_URL: links for agents follow the forwarded host; set the public URL"
        );
    }
    if cfg.trust_proxy && cfg.trusted_proxies.is_empty() {
        tracing::info!(
            "forwarded headers are trusted from any peer; set SUPERSYNC_TRUSTED_PROXIES if the port is reachable without the proxy"
        );
    }
    let bind = match &args.command {
        Command::Serve { bind } => Some(listen_address(bind.clone())),
        _ => None,
    };
    if let Some(bind) = &bind {
        // Browsers drop Secure cookies over plain HTTP: follow the public URL when known,
        // otherwise only loopback development runs without TLS.
        cfg.secure_cookies = match &cfg.public_url {
            Some(url) => url.starts_with("https://"),
            None => !bind
                .parse::<std::net::SocketAddr>()
                .is_ok_and(|a| a.ip().is_loopback()),
        };
    }
    // Only the server and the first administrator may create or migrate the database; the
    // maintenance commands work on the schema as it is.
    let s = match args.command {
        Command::Serve { .. } | Command::CreateAdmin { .. } => open(cfg).await?,
        _ => open_existing(cfg).await?,
    };
    match args.command {
        Command::Serve { .. } => {
            let bind = bind.expect("serve has an address");
            supersync_server::instance::bootstrap(
                &s,
                std::env::var("SUPERSYNC_ADMIN_USERNAME").ok(),
                std::env::var("SUPERSYNC_ADMIN_PASSWORD").ok(),
            )
            .await?;
            let listener = tokio::net::TcpListener::bind(&bind).await?;
            tracing::info!(%bind, budget = s.config.storage_budget, "SuperSync listening");
            let maintenance = s.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
                loop {
                    interval.tick().await;
                    match admin::cleanup(&maintenance).await {
                        Ok(_) => maintenance.maintenance_at.store(
                            chrono::Utc::now().timestamp(),
                            std::sync::atomic::Ordering::Relaxed,
                        ),
                        Err(error) => tracing::error!(%error, "maintenance failed"),
                    }
                    // Only a notice: suggestions are never acted on without a person.
                    if let Err(error) = supersync_server::cleanup::notify_owners(&maintenance).await
                    {
                        tracing::error!(%error, "cleanup notices failed");
                    }
                }
            });
            supersync_server::backup::schedule(s.clone());
            supersync_server::webhooks::schedule(s.clone());
            supersync_server::mail::schedule(s.clone());
            axum::serve(
                listener,
                router(s).into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .with_graceful_shutdown(shutdown_signal())
            .await?;
        }
        Command::CreateAdmin { username } => {
            eprintln!("Reading the password from stdin (at least 12 characters)");
            let mut password = String::new();
            std::io::stdin().read_to_string(&mut password)?;
            admin::create_admin(&s, &username, password.trim_end()).await?;
            println!("Administrator created");
        }
        Command::Invite => println!("{}", admin::account_invite(&s).await?),
        Command::Reset { username } => println!("{}", admin::reset_code(&s, &username).await?),
        Command::Snapshot { out } => {
            admin::snapshot(&s, &out).await?;
            println!("Consistent snapshot ready");
        }
        Command::Gc => println!("{} abandoned uploads removed", admin::cleanup(&s).await?),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_size;
    #[test]
    fn sizes() {
        assert_eq!(parse_size("1073741824").unwrap(), 1 << 30);
        assert_eq!(parse_size("1GiB").unwrap(), 1 << 30);
        assert_eq!(parse_size("256 MiB").unwrap(), 256 << 20);
        assert_eq!(parse_size("1.5GB").unwrap(), 1_500_000_000);
        assert!(parse_size("12 parsecs").is_err());
    }
}
