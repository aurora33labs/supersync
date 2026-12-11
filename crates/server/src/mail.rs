//! Email over SMTP (optional): address verification, "forgot password" links and a digest of
//! notifications. Without `SUPERSYNC_SMTP_URL` all of it stays off and the web app hides it.
use super::auth::{Caller, check_password};
use super::guard::{self, ClientIp};
use super::*;
use axum::extract::State as ExtractState;
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::Mailbox,
    message::header::ContentType,
};
use sqlx::Row;

#[derive(Clone, Debug)]
pub struct Smtp {
    /// `smtps://user:pass@host:465` (TLS) or `smtp://user:pass@host:587?tls=required` (STARTTLS).
    pub url: String,
    /// Sender, e.g. `SuperSync <files@example.com>`.
    pub from: String,
}

pub(crate) fn enabled(s: &State) -> bool {
    s.config.smtp.is_some()
}
fn off() -> Error {
    Error(
        StatusCode::CONFLICT,
        "email_off",
        "This server does not send email; ask an administrator to set up SMTP".into(),
    )
}
pub(crate) fn valid_address(email: &str) -> bool {
    email.len() <= 254 && email.parse::<lettre::Address>().is_ok()
}
/// Links in emails need to know where people reach the server.
fn link(s: &State, path: &str) -> Result<String> {
    let base = s.config.public_url.as_deref().ok_or_else(|| {
        Error::bad("Set SUPERSYNC_PUBLIC_URL so emails can link back to this server")
            .code("public_url_missing")
    })?;
    Ok(format!("{base}{path}"))
}
/// The instance's language, for emails sent to people we know little about.
async fn spanish(s: &State) -> bool {
    super::instance::setting(s, "default_language")
        .await
        .ok()
        .flatten()
        .as_deref()
        == Some("es")
}
async fn instance_name(s: &State) -> String {
    super::instance::setting(s, "instance_name")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "SuperSync".into())
}

pub(crate) async fn send(s: &State, to: &str, subject: &str, text: String) -> Result<()> {
    let smtp = s.config.smtp.as_ref().ok_or_else(off)?;
    let failed = |e: String| {
        tracing::warn!(error = %e, "email not sent");
        Error(
            StatusCode::BAD_GATEWAY,
            "email_failed",
            format!("The email could not be sent: {e}"),
        )
    };
    let from: Mailbox = smtp
        .from
        .parse()
        .map_err(|e: lettre::address::AddressError| failed(e.to_string()))?;
    let to: Mailbox = to
        .parse()
        .map_err(|e: lettre::address::AddressError| failed(e.to_string()))?;
    let message = Message::builder()
        .from(from)
        .to(to)
        .subject(subject)
        .header(ContentType::TEXT_PLAIN)
        .body(text)
        .map_err(|e| failed(e.to_string()))?;
    let transport = AsyncSmtpTransport::<Tokio1Executor>::from_url(&smtp.url)
        .map_err(|e| failed(e.to_string()))?
        .timeout(Some(std::time::Duration::from_secs(20)))
        .build();
    transport
        .send(message)
        .await
        .map_err(|e| failed(e.to_string()))?;
    Ok(())
}

#[derive(Deserialize)]
pub struct EmailInput {
    pub email: Option<String>,
    /// Needed for any change; resending the link to an address already on the account doesn't.
    pub current_password: Option<String>,
}
/// `POST /api/v1/me/email`: sets (or clears) your address and emails a link to verify it. A
/// verified address is only replaced once the new one is verified. Changing it needs the password,
/// since the address can then reset it.
pub async fn set_email(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
    Json(input): Json<EmailInput>,
) -> Result<StatusCode> {
    caller.human()?;
    let email = input
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty());
    let (current, verified, pending): (Option<String>, bool, Option<String>) =
        sqlx::query_as("SELECT email,email_verified,pending_email FROM users WHERE id=?")
            .bind(&caller.user)
            .fetch_one(&s.db)
            .await?;
    let resend = email.is_some()
        && (email == pending.as_deref() || (!verified && email == current.as_deref()));
    if !resend {
        let password = input.current_password.as_deref().unwrap_or_default();
        check_password(&s, &ip, &caller, password).await?;
    }
    let Some(email) = email else {
        sqlx::query("UPDATE users SET email=NULL,email_verified=0,pending_email=NULL WHERE id=?")
            .bind(&caller.user)
            .execute(&s.db)
            .await?;
        super::audit::note(
            &s,
            Some(&caller.user),
            "email_removed",
            Some(&caller.user),
            Some(&ip),
            None,
        )
        .await;
        return Ok(StatusCode::NO_CONTENT);
    };
    if !enabled(&s) {
        return Err(off());
    }
    if !valid_address(email) {
        return Err(Error::bad("That is not a valid email address").code("invalid_email"));
    }
    guard::code_attempt(&s, &ip, "email")?;
    let code = secret();
    let url = link(&s, &format!("/verify#{code}"))?;
    if verified && current.as_deref() == Some(email) {
        cancel(&s, &caller.user).await?;
        return Ok(StatusCode::NO_CONTENT);
    }
    let sql = if verified && current.is_some() {
        "UPDATE users SET pending_email=? WHERE id=?"
    } else {
        "UPDATE users SET email=?,email_verified=0,pending_email=NULL WHERE id=?"
    };
    sqlx::query(sql)
        .bind(email)
        .bind(&caller.user)
        .execute(&s.db)
        .await?;
    sqlx::query("DELETE FROM email_codes WHERE user_id=?")
        .bind(&caller.user)
        .execute(&s.db)
        .await?;
    sqlx::query("INSERT INTO email_codes(hash,user_id,email,expires_at) VALUES (?,?,?,?)")
        .bind(hash(&code))
        .bind(&caller.user)
        .bind(email)
        .bind(Utc::now().timestamp() + 86400)
        .execute(&s.db)
        .await?;
    let name = instance_name(&s).await;
    let (subject, text) = if spanish(&s).await {
        (
            format!("Confirma tu email en {name}"),
            format!(
                "Hola:\n\nAbre este enlace para confirmar {email} en {name}:\n\n{url}\n\nCaduca en 24 horas. Si no lo pediste, ignora este mensaje.\n"
            ),
        )
    } else {
        (
            format!("Confirm your email for {name}"),
            format!(
                "Hi,\n\nOpen this link to confirm {email} for {name}:\n\n{url}\n\nIt expires in 24 hours. If you did not ask for this, ignore this message.\n"
            ),
        )
    };
    send(&s, email, &subject, text).await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "email_change_requested",
        Some(&caller.user),
        Some(&ip),
        Some(email.to_string()),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
pub struct Code {
    pub code: String,
}
/// `POST /api/v1/auth/verify-email`: confirms the address the code was sent to.
pub async fn verify_email(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    Json(input): Json<Code>,
) -> Result<StatusCode> {
    guard::code_attempt(&s, &ip, "email")?;
    let r = sqlx::query(
        "DELETE FROM email_codes WHERE hash=? AND expires_at>? RETURNING user_id,email",
    )
    .bind(hash(&input.code))
    .bind(Utc::now().timestamp())
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::bad("The link is invalid or expired").code("invalid_code"))?;
    let (user, email): (String, String) = (r.get("user_id"), r.get("email"));
    // A change of address: the new one takes over and the old one hears about it.
    let mut tx = s.db.begin().await?;
    let (old, pending): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT email,pending_email FROM users WHERE id=?")
            .bind(&user)
            .fetch_one(&mut *tx)
            .await?;
    let previous = if pending.as_deref() == Some(email.as_str()) {
        sqlx::query(
            "UPDATE users SET email=pending_email,email_verified=1,pending_email=NULL WHERE id=?",
        )
        .bind(&user)
        .execute(&mut *tx)
        .await?;
        Some(old)
    } else {
        None
    };
    tx.commit().await?;
    match previous {
        Some(old) => {
            super::audit::note(
                &s,
                Some(&user),
                "email_changed",
                Some(&user),
                Some(&ip),
                Some(email.clone()),
            )
            .await;
            if let Some(old) = old.filter(|o| *o != email) {
                let name = instance_name(&s).await;
                let (subject, text) = if spanish(&s).await {
                    (
                        format!("Tu email en {name} cambió"),
                        format!(
                            "Hola:\n\nTu cuenta de {name} ahora usa {email}; esta dirección ya no recibirá avisos ni enlaces para restablecer la contraseña.\n\nSi no fuiste tú, pide a un administrador que revise tu cuenta.\n"
                        ),
                    )
                } else {
                    (
                        format!("Your email for {name} changed"),
                        format!(
                            "Hi,\n\nYour {name} account now uses {email}; this address will no longer get notices or password reset links.\n\nIf this wasn't you, ask an administrator to check your account.\n"
                        ),
                    )
                };
                // Best effort: `send` already logs a failure, and the change stands either way.
                let _ = send(&s, &old, &subject, text).await;
            }
        }
        None => {
            sqlx::query("UPDATE users SET email_verified=1 WHERE id=? AND email=?")
                .bind(&user)
                .bind(&email)
                .execute(&s.db)
                .await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}
/// `DELETE /api/v1/me/email`: drops an address change that was not verified yet.
pub async fn cancel_email(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<StatusCode> {
    caller.human()?;
    cancel(&s, &caller.user).await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn cancel(s: &State, user: &str) -> Result<()> {
    sqlx::query("UPDATE users SET pending_email=NULL WHERE id=?")
        .bind(user)
        .execute(&s.db)
        .await?;
    sqlx::query("DELETE FROM email_codes WHERE user_id=?")
        .bind(user)
        .execute(&s.db)
        .await?;
    Ok(())
}
#[derive(Deserialize)]
pub struct Forgot {
    /// Username or verified email address.
    pub login: String,
}
/// `POST /api/v1/auth/forgot`: emails a one-hour reset link to the account's verified address.
/// Always answers the same, so it can't be used to find out who has an account.
pub async fn forgot(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    Json(input): Json<Forgot>,
) -> Result<StatusCode> {
    if !enabled(&s) {
        return Err(off());
    }
    guard::code_attempt(&s, &ip, "forgot")?;
    let login = input.login.trim();
    if login.is_empty() || login.len() > 254 {
        return Ok(StatusCode::NO_CONTENT);
    }
    let found = sqlx::query("SELECT id,email FROM users WHERE (username=? OR lower(email)=lower(?)) AND email_verified=1 AND disabled=0")
        .bind(login)
        .bind(login)
        .fetch_optional(&s.db)
        .await?;
    if let Some(r) = found {
        let user: String = r.get("id");
        let email: String = r.get("email");
        let code = super::admin::reset_link(&s, &user).await?;
        let url = link(&s, &format!("/reset#{code}"))?;
        let name = instance_name(&s).await;
        let (subject, text) = if spanish(&s).await {
            (
                format!("Restablece tu contraseña de {name}"),
                format!(
                    "Hola:\n\nAbre este enlace para elegir una contraseña nueva en {name}:\n\n{url}\n\nCaduca en una hora. Si no lo pediste, ignora este mensaje: tu contraseña no cambia.\n"
                ),
            )
        } else {
            (
                format!("Reset your {name} password"),
                format!(
                    "Hi,\n\nOpen this link to choose a new password for {name}:\n\n{url}\n\nIt expires in one hour. If you did not ask for this, ignore this message; your password stays the same.\n"
                ),
            )
        };
        // Sent in the background: the answer must not reveal whether an account matched.
        let s2 = s.clone();
        tokio::spawn(async move {
            let _ = send(&s2, &email, &subject, text).await;
        });
        super::audit::note(
            &s,
            None,
            "password_reset_requested",
            Some(&user),
            Some(&ip),
            None,
        )
        .await;
    }
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
pub struct TestEmail {
    pub to: Option<String>,
}
/// `POST /api/v1/admin/email/test`: sends a test message and reports the SMTP server's answer.
pub async fn test(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Json(input): Json<TestEmail>,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    if !caller.admin {
        return Err(Error::forbidden());
    }
    let own: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    let to = input
        .to
        .or(own)
        .ok_or_else(|| Error::bad("Add your email in your profile, or give an address"))?;
    if !valid_address(&to) {
        return Err(Error::bad("That is not a valid email address").code("invalid_email"));
    }
    let name = instance_name(&s).await;
    send(
        &s,
        &to,
        &format!("{name}: test email"),
        format!("This is a test from {name}. Email works.\n"),
    )
    .await?;
    Ok(Json(serde_json::json!({"sent_to": to})))
}

/// Days a notification keeps being retried when its digest cannot be sent.
const GIVE_UP_DAYS: i64 = 3;
/// Emails each person who wants them a digest of their unread notifications, every minute.
pub fn schedule(s: State) {
    if !enabled(&s) {
        return;
    }
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            if let Err(Error(_, _, message)) = digest_once(&s).await {
                tracing::warn!(message, "notification emails failed");
            }
        }
    });
}
pub async fn digest_once(s: &State) -> Result<()> {
    // Current names only while the recipient can still see the project, as in the inbox.
    let rows = sqlx::query(
        "SELECT n.id,n.user_id,n.kind,n.detail,n.item_id,n.project_id,u.email,u.email_verified,u.notify_email,u.disabled,a.display_name AS actor,\
         (SELECT p.name FROM projects p WHERE p.id=n.project_id AND (u.admin=1 OR EXISTS (SELECT 1 FROM members m WHERE m.project_id=p.id AND m.user_id=n.user_id))) AS project_name,\
         (SELECT r.title FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head WHERE i.id=n.item_id AND (u.admin=1 OR EXISTS (SELECT 1 FROM members m WHERE m.project_id=i.project_id AND m.user_id=n.user_id))) AS title \
         FROM notifications n JOIN users u ON u.id=n.user_id LEFT JOIN users a ON a.id=n.actor_id WHERE n.emailed=0 AND n.read_at IS NULL ORDER BY n.user_id,n.created_at LIMIT 500",
    )
        .fetch_all(&s.db)
        .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let spanish = spanish(s).await;
    let name = instance_name(s).await;
    let mut by_user: std::collections::BTreeMap<String, (String, Vec<String>, Vec<String>)> =
        Default::default();
    // Notifications nobody gets by email are done with right away.
    let mut done: Vec<String> = vec![];
    for r in &rows {
        let wants = r.get::<i64, _>("email_verified") != 0
            && r.get::<i64, _>("notify_email") != 0
            && r.get::<i64, _>("disabled") == 0;
        let Some(email) = r.get::<Option<String>, _>("email").filter(|_| wants) else {
            done.push(r.get("id"));
            continue;
        };
        let actor = r.get::<Option<String>, _>("actor").unwrap_or_default();
        let title = r.get::<Option<String>, _>("title").unwrap_or_default();
        let project = r
            .get::<Option<String>, _>("project_name")
            .unwrap_or_default();
        let detail = r.get::<Option<String>, _>("detail").unwrap_or_default();
        let kind: String = r.get("kind");
        let line = match (kind.as_str(), spanish) {
            ("comment", false) => format!("{actor} commented on “{title}” ({project}): {detail}"),
            ("comment", true) => format!("{actor} comentó en «{title}» ({project}): {detail}"),
            ("mention", false) => {
                format!("{actor} mentioned you on “{title}” ({project}): {detail}")
            }
            ("mention", true) => format!("{actor} te mencionó en «{title}» ({project}): {detail}"),
            ("revised", false) => {
                format!("{actor} saved version {detail} of “{title}” ({project})")
            }
            ("revised", true) => {
                format!("{actor} guardó la versión {detail} de «{title}» ({project})")
            }
            ("added", false) => format!("{actor} added you to {project}"),
            ("added", true) => format!("{actor} te añadió a {project}"),
            ("ownership", false) => format!("{actor} made you the owner of {project}"),
            ("ownership", true) => format!("{actor} te hizo propietario de {project}"),
            ("webhook_paused", false) => {
                format!("A webhook of {project} was paused after failing many times: {detail}")
            }
            ("webhook_paused", true) => {
                format!("Se pausó un webhook de {project} tras fallar muchas veces: {detail}")
            }
            ("cleanup", false) => format!(
                "{project} has {detail} suggestions to free space; review them under Cleanup"
            ),
            ("cleanup", true) => format!(
                "{project} tiene {detail} sugerencias para liberar espacio; revísalas en Limpieza"
            ),
            (_, false) => format!("{actor} changed something in {project}"),
            (_, true) => format!("{actor} cambió algo en {project}"),
        };
        let line = match (
            r.get::<Option<String>, _>("item_id"),
            r.get::<Option<String>, _>("project_id"),
            s.config.public_url.as_deref(),
        ) {
            (Some(item), Some(project), Some(base)) => {
                format!("{line}\n  {base}/p/{project}/i/{item}")
            }
            _ => line,
        };
        let entry = by_user
            .entry(r.get("user_id"))
            .or_insert_with(|| (email, vec![], vec![]));
        entry.1.push(line);
        entry.2.push(r.get("id"));
    }
    // A digest that fails (SMTP down) is tried again next minute; after a few days the address
    // is given up on so a dead mailbox does not retry forever.
    let give_up = (Utc::now() - chrono::Duration::days(GIVE_UP_DAYS)).to_rfc3339();
    for (user, (email, lines, ids)) in by_user {
        let subject = if spanish {
            format!("{name}: {} novedades", lines.len())
        } else {
            format!("{name}: {} new notifications", lines.len())
        };
        let footer = if spanish {
            "Puedes desactivar estos emails en Ajustes → Perfil."
        } else {
            "You can turn these emails off in Settings → Profile."
        };
        let text = format!("{}\n\n{footer}\n", lines.join("\n\n"));
        if send(s, &email, &subject, text).await.is_ok() {
            done.extend(ids);
            continue;
        }
        tracing::warn!(user, "notification digest not sent; will retry");
        for id in ids {
            sqlx::query("UPDATE notifications SET emailed=1 WHERE id=? AND created_at<?")
                .bind(id)
                .bind(&give_up)
                .execute(&s.db)
                .await?;
        }
    }
    for id in done {
        sqlx::query("UPDATE notifications SET emailed=1 WHERE id=?")
            .bind(id)
            .execute(&s.db)
            .await?;
    }
    Ok(())
}
