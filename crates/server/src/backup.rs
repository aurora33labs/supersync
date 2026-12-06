//! Optional in-process backup schedule for single-container hosts such as Railway.
//!
//! When `RESTIC_REPOSITORY` and a password (`RESTIC_PASSWORD` or `RESTIC_PASSWORD_FILE`) are set,
//! the server runs `supersync-backup` (restic over a consistent snapshot) every
//! `SUPERSYNC_BACKUP_INTERVAL_HOURS` (default 24). Compose deployments can keep using a sidecar.
use super::State;
use std::time::Duration;

pub(crate) fn configured() -> bool {
    let set = |k: &str| std::env::var(k).is_ok_and(|v| !v.trim().is_empty());
    set("RESTIC_REPOSITORY")
        && (set("RESTIC_PASSWORD") || set("RESTIC_PASSWORD_FILE"))
        && !std::env::var("SUPERSYNC_BACKUP_SCHEDULE").is_ok_and(|v| v == "off")
}

/// Hours between copies, `SUPERSYNC_BACKUP_INTERVAL_HOURS` (default 24).
pub(crate) fn interval_hours() -> u64 {
    std::env::var("SUPERSYNC_BACKUP_INTERVAL_HOURS")
        .ok()
        .and_then(|h| h.parse().ok())
        .filter(|h| *h > 0)
        .unwrap_or(24)
}

pub fn schedule(s: State) {
    if !configured() {
        return;
    }
    let hours = interval_hours();
    tracing::info!(hours, "scheduled backups enabled");
    tokio::spawn(async move {
        // Let the server settle after a deploy before the first copy.
        tokio::time::sleep(Duration::from_secs(600)).await;
        let mut interval = tokio::time::interval(Duration::from_secs(hours * 3600));
        loop {
            interval.tick().await;
            let status = tokio::process::Command::new("supersync-backup")
                .env("SUPERSYNC_DATA_DIR", &s.config.data_dir)
                .status()
                .await;
            match status {
                Ok(status) if status.success() => tracing::info!("backup finished"),
                Ok(status) => tracing::error!(%status, "backup failed"),
                Err(error) => tracing::error!(%error, "could not start supersync-backup"),
            }
        }
    });
}
