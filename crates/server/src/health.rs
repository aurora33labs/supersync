//! `GET /api/aurora/health` for Aurora Status (https://status.aurora33.org/healthcheck).
//!
//! Anyone gets the overall state; the checks need `Authorization: Bearer $AURORA_HEALTH_TOKEN`.
//! Docker and Railway keep probing `/ready`, so a slow or failing check here never restarts
//! the server. Nothing in this module writes to the database.
use crate::{State, hash};
use axum::{
    Json,
    extract::State as ExtractState,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::future::Future;
use std::time::{Duration, Instant};

/// Each check gets this long; the whole answer stays under Aurora's five seconds.
const LIMIT: Duration = Duration::from_secs(3);
/// The SMTP probe opens a connection, so its result is reused for a minute.
const SMTP_CACHE: Duration = Duration::from_secs(60);
/// The maintenance loop runs hourly; two missed runs is worth a warning.
const MAINTENANCE_LATE: i64 = 2 * 3600;

#[derive(Serialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Degraded,
    Down,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    key: &'static str,
    label: &'static str,
    status: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    latency_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    checked_at: Option<String>,
}
impl Check {
    fn new(
        key: &'static str,
        label: &'static str,
        status: Level,
        detail: impl Into<String>,
    ) -> Self {
        // Aurora shows up to 120 characters; cut by characters, the labels have accents.
        let detail: String = detail.into().chars().take(120).collect();
        Self {
            key,
            label,
            status,
            detail: (!detail.is_empty()).then_some(detail),
            latency_ms: None,
            checked_at: None,
        }
    }
    fn at(mut self, when: DateTime<Utc>) -> Self {
        self.checked_at = Some(when.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        self
    }
}

/// Runs one check with the time limit; one that runs over counts as failed at `failed`.
async fn limited(
    key: &'static str,
    label: &'static str,
    failed: Level,
    check: impl Future<Output = Check>,
) -> Check {
    tokio::time::timeout(LIMIT, check)
        .await
        .unwrap_or_else(|_| Check::new(key, label, failed, "No respondió a tiempo"))
}

fn ago(seconds: i64) -> String {
    match seconds {
        s if s < 3600 => format!("hace {} min", s / 60),
        s if s < 2 * 86400 => format!("hace {} h", s / 3600),
        s => format!("hace {} días", s / 86400),
    }
}
fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

async fn database(s: &State) -> Check {
    let started = Instant::now();
    match sqlx::query("SELECT 1").execute(&s.db).await {
        Ok(_) => {
            let mut check = Check::new("db", "Base de datos", Level::Ok, "");
            check.latency_ms = Some(started.elapsed().as_millis() as u64);
            check
        }
        Err(_) => Check::new(
            "db",
            "Base de datos",
            Level::Down,
            "La base de datos no responde",
        ),
    }
}

fn disk(s: &State) -> Check {
    let label = "Espacio en disco";
    match fs2::available_space(&s.config.data_dir) {
        Ok(free) if free < s.config.disk_reserve => Check::new(
            "disk",
            label,
            Level::Degraded,
            format!(
                "Quedan {} libres, por debajo de la reserva: no se aceptan subidas",
                gib(free)
            ),
        ),
        Ok(free) => Check::new("disk", label, Level::Ok, format!("{} libres", gib(free))),
        Err(_) => Check::new(
            "disk",
            label,
            Level::Degraded,
            "No se pudo leer el espacio libre",
        ),
    }
}

async fn storage(s: &State) -> Check {
    let label = "Presupuesto de almacenamiento";
    let used: Result<i64, _> = sqlx::query_scalar("SELECT COALESCE(sum(size),0) FROM uploads")
        .fetch_one(&s.db)
        .await;
    let Ok(used) = used else {
        return Check::new("storage", label, Level::Degraded, "Sin datos");
    };
    let percent = used as f64 * 100.0 / s.config.storage_budget.max(1) as f64;
    let detail = format!("{percent:.0} % en uso de {}", gib(s.config.storage_budget));
    let level = if percent >= 90.0 {
        Level::Degraded
    } else {
        Level::Ok
    };
    Check::new("storage", label, level, detail)
}

fn maintenance(s: &State) -> Check {
    let label = "Mantenimiento por hora";
    let last = s.maintenance_at.load(std::sync::atomic::Ordering::Relaxed);
    let now = Utc::now();
    if last == 0 {
        // The loop runs once at start; give it a few minutes before calling it late.
        return if s.started.elapsed() < Duration::from_secs(600) {
            Check::new("cron", label, Level::Ok, "Primera ejecución pendiente")
        } else {
            Check::new(
                "cron",
                label,
                Level::Degraded,
                "No se ha completado desde el arranque",
            )
        };
    }
    let when = DateTime::from_timestamp(last, 0).unwrap_or(now);
    let age = (now - when).num_seconds();
    let level = if age > MAINTENANCE_LATE {
        Level::Degraded
    } else {
        Level::Ok
    };
    Check::new(
        "cron",
        label,
        level,
        format!("Última ejecución {}", ago(age)),
    )
    .at(when)
}

async fn backup(s: &State) -> Check {
    let label = "Respaldo";
    let written = tokio::fs::read_to_string(s.config.data_dir.join("last-backup.txt")).await;
    let last = written
        .ok()
        .and_then(|t| DateTime::parse_from_rfc3339(t.trim()).ok())
        .map(|t| t.with_timezone(&Utc));
    let hours = crate::backup::interval_hours() as i64;
    match last {
        Some(when) => {
            let age = (Utc::now() - when).num_seconds();
            let level = if age > 2 * hours * 3600 {
                Level::Degraded
            } else {
                Level::Ok
            };
            Check::new(
                "backup",
                label,
                level,
                format!("Último respaldo {}", ago(age)),
            )
            .at(when)
        }
        // The first scheduled copy waits ten minutes plus one interval after a deploy.
        None if crate::backup::configured()
            && s.started.elapsed() > Duration::from_secs(hours as u64 * 3600 + 600) =>
        {
            Check::new(
                "backup",
                label,
                Level::Degraded,
                "Programado, pero sin respaldo registrado",
            )
        }
        None if crate::backup::configured() => Check::new(
            "backup",
            label,
            Level::Ok,
            "Programado, aún sin primera copia",
        ),
        None => Check::new(
            "backup",
            label,
            Level::Ok,
            "Sin respaldo programado en este servidor",
        ),
    }
}

async fn email(s: &State) -> Check {
    let label = "Correo";
    let Some(smtp) = s.config.smtp.as_ref() else {
        return Check::new("email", label, Level::Ok, "Sin configurar");
    };
    if let Some((at, check)) = s
        .smtp_probe
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        && at.elapsed() < SMTP_CACHE
    {
        return check;
    }
    use lettre::{AsyncSmtpTransport, Tokio1Executor};
    let started = Instant::now();
    let check = match AsyncSmtpTransport::<Tokio1Executor>::from_url(&smtp.url) {
        Err(_) => Check::new(
            "email",
            label,
            Level::Degraded,
            "La configuración de correo no es válida",
        ),
        Ok(builder) => {
            let transport: AsyncSmtpTransport<Tokio1Executor> =
                builder.timeout(Some(LIMIT)).build();
            match transport.test_connection().await {
                Ok(true) => {
                    let mut check = Check::new("email", label, Level::Ok, "");
                    check.latency_ms = Some(started.elapsed().as_millis() as u64);
                    check
                }
                _ => Check::new(
                    "email",
                    label,
                    Level::Degraded,
                    "El servidor de correo no responde",
                ),
            }
        }
    }
    .at(Utc::now());
    *s.smtp_probe.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), check.clone()));
    check
}

async fn webhooks(s: &State) -> Check {
    let label = "Webhooks";
    let failing: Result<i64, _> =
        sqlx::query_scalar("SELECT count(*) FROM webhooks WHERE active=1 AND failures>0")
            .fetch_one(&s.db)
            .await;
    // Their endpoints belong to users; a failing one is information, not an outage here.
    let detail = match failing {
        Ok(0) => "Sin entregas fallando".to_string(),
        Ok(n) => format!("{n} con entregas fallando"),
        Err(_) => "Sin datos".to_string(),
    };
    Check::new("webhooks", label, Level::Ok, detail)
}

async fn uploads(s: &State) -> Check {
    let pending: Result<i64, _> =
        sqlx::query_scalar("SELECT count(*) FROM uploads WHERE complete=0")
            .fetch_one(&s.db)
            .await;
    let detail = match pending {
        Ok(n) => format!("{n} en curso"),
        Err(_) => "Sin datos".to_string(),
    };
    Check::new("uploads", "Subidas", Level::Ok, detail)
}

pub async fn checks(s: &State) -> Vec<Check> {
    let (db, storage, backup, email, webhooks, uploads) = tokio::join!(
        limited("db", "Base de datos", Level::Down, database(s)),
        limited(
            "storage",
            "Presupuesto de almacenamiento",
            Level::Degraded,
            storage(s)
        ),
        limited("backup", "Respaldo", Level::Degraded, backup(s)),
        limited("email", "Correo", Level::Degraded, email(s)),
        limited("webhooks", "Webhooks", Level::Ok, webhooks(s)),
        limited("uploads", "Subidas", Level::Ok, uploads(s)),
    );
    vec![
        db,
        disk(s),
        storage,
        maintenance(s),
        backup,
        email,
        webhooks,
        uploads,
    ]
}

fn authorized(s: &State, headers: &HeaderMap) -> bool {
    let Some(expected) = s.config.health_token.as_deref() else {
        return false;
    };
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .unwrap_or("");
    // Compare hashes so the check takes the same time however much of the token matches.
    hash(given) == hash(expected)
}

pub async fn aurora(ExtractState(s): ExtractState<State>, headers: HeaderMap) -> Response {
    let checks = checks(&s).await;
    let status = checks.iter().map(|c| c.status).max().unwrap_or(Level::Ok);
    let code = if status == Level::Down {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    let body = if authorized(&s, &headers) {
        let deployed =
            Utc::now() - chrono::Duration::from_std(s.started.elapsed()).unwrap_or_default();
        let mut version = serde_json::json!({
            "deployedAt": deployed.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        });
        if let Some(commit) = option_env!("SUPERSYNC_COMMIT").filter(|c| !c.is_empty()) {
            version["commit"] = commit.chars().take(12).collect::<String>().into();
        }
        serde_json::json!({"status": status, "checks": checks, "version": version})
    } else {
        serde_json::json!({"status": status})
    };
    (code, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}
