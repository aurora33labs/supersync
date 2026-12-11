//! Two-step sign-in with an authenticator app (TOTP, RFC 6238: SHA-1, 6 digits, 30 seconds) and
//! single-use recovery codes. A password alone then only opens a five-minute challenge.
use super::auth::{Caller, session, session_response, verify};
use super::guard::{self, ClientIp};
use super::*;
use axum::extract::State as ExtractState;
use axum::http::HeaderMap;
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use sqlx::Row;

const STEP: i64 = 30;
const CHALLENGE_SECONDS: i64 = 300;
const CHALLENGE_ATTEMPTS: i64 = 5;

/// The 6-digit code for one 30-second step.
pub(crate) fn totp(secret: &[u8], step: i64) -> String {
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(secret).expect("HMAC takes any key");
    mac.update(&(step as u64).to_be_bytes());
    let h = mac.finalize().into_bytes();
    let o = (h[19] & 0x0f) as usize;
    let value = u32::from_be_bytes([h[o] & 0x7f, h[o + 1], h[o + 2], h[o + 3]]) % 1_000_000;
    format!("{value:06}")
}
/// The step a code matches (the current one, or one either side for clock drift), skipping
/// steps already used so a code can't be replayed.
pub(crate) fn matching_step(
    secret_b32: &str,
    code: &str,
    now: i64,
    last: Option<i64>,
) -> Option<i64> {
    let secret = BASE32_NOPAD.decode(secret_b32.as_bytes()).ok()?;
    let code: String = code.chars().filter(char::is_ascii_digit).collect();
    if code.len() != 6 {
        return None;
    }
    let current = now / STEP;
    (current - 1..=current + 1)
        .filter(|step| last.is_none_or(|l| *step > l))
        .find(|step| {
            let expected = totp(&secret, *step);
            // Same work for every guess, however many digits match.
            expected
                .bytes()
                .zip(code.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
        })
}
fn new_secret() -> String {
    let bytes: Vec<u8> = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()]
        .iter()
        .flat_map(|u| *u.as_bytes())
        .take(20)
        .collect();
    BASE32_NOPAD.encode(&bytes)
}
/// Ten codes like `k3vq-8mzt-2hxa`, stored only as hashes.
fn recovery_codes() -> Vec<String> {
    (0..10)
        .map(|_| {
            let raw = BASE32_NOPAD
                .encode(uuid::Uuid::new_v4().as_bytes())
                .to_lowercase();
            format!("{}-{}-{}", &raw[0..4], &raw[4..8], &raw[8..12])
        })
        .collect()
}
fn canonical_recovery(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
async fn store_recovery(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    user: &str,
) -> Result<Vec<String>> {
    sqlx::query("DELETE FROM recovery_codes WHERE user_id=?")
        .bind(user)
        .execute(&mut **tx)
        .await?;
    let codes = recovery_codes();
    for code in &codes {
        sqlx::query("INSERT INTO recovery_codes(hash,user_id) VALUES (?,?)")
            .bind(hash(canonical_recovery(code)))
            .bind(user)
            .execute(&mut **tx)
            .await?;
    }
    Ok(codes)
}

/// `POST /api/v1/me/totp/setup`: a new secret to scan, active only after `enable` confirms a code.
pub async fn setup(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    let enabled: Option<String> = sqlx::query_scalar("SELECT totp_secret FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    if enabled.is_some() {
        return Err(Error::conflict("Two-step sign-in is already on").code("totp_enabled"));
    }
    let secret = new_secret();
    sqlx::query("UPDATE users SET totp_pending=? WHERE id=?")
        .bind(&secret)
        .bind(&caller.user)
        .execute(&s.db)
        .await?;
    let issuer = super::instance::setting(&s, "instance_name")
        .await?
        .unwrap_or_else(|| "SuperSync".into());
    let label = |v: &str| {
        v.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>()
    };
    let uri = format!(
        "otpauth://totp/{}:{}?secret={secret}&issuer={}&algorithm=SHA1&digits=6&period=30",
        label(&issuer),
        label(&caller.username),
        label(&issuer)
    );
    let svg = qrcode::QrCode::new(uri.as_bytes())
        .map_err(|_| Error::bad("Could not draw the QR code"))?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(220, 220)
        .quiet_zone(true)
        .build();
    Ok(Json(
        serde_json::json!({"secret": secret, "uri": uri, "qr_svg": svg}),
    ))
}
#[derive(Deserialize)]
pub struct Confirm {
    pub code: String,
}
/// `POST /api/v1/me/totp/enable`: turns it on with a first code; returns the recovery codes once.
pub async fn enable(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
    Json(input): Json<Confirm>,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    guard::code_attempt(&s, &ip, "totp")?;
    let pending: Option<String> = sqlx::query_scalar("SELECT totp_pending FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    let pending = pending.ok_or_else(|| Error::bad("Start the setup first"))?;
    let step =
        matching_step(&pending, &input.code, Utc::now().timestamp(), None).ok_or_else(|| {
            Error::bad("That code is not right; check the time on your phone").code("wrong_code")
        })?;
    let mut tx = s.db.begin().await?;
    sqlx::query(
        "UPDATE users SET totp_secret=totp_pending,totp_pending=NULL,totp_last_step=? WHERE id=?",
    )
    .bind(step)
    .bind(&caller.user)
    .execute(&mut *tx)
    .await?;
    let codes = store_recovery(&mut tx, &caller.user).await?;
    // Other sessions were signed in with the password only; they end now.
    sqlx::query("DELETE FROM tokens WHERE user_id=? AND scope='session' AND hash!=?")
        .bind(&caller.user)
        .bind(&caller.token_hash)
        .execute(&mut *tx)
        .await?;
    super::audit::record(
        &mut *tx,
        Some(&caller.user),
        "totp_enabled",
        Some(&caller.user),
        Some(&ip),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(serde_json::json!({"recovery_codes": codes})))
}
#[derive(Deserialize)]
pub struct WithPassword {
    pub password: String,
    pub code: Option<String>,
}
async fn check_password(s: &State, ip: &ClientIp, caller: &Caller, password: String) -> Result<()> {
    guard::password_attempt(s, ip, &caller.username)?;
    let encoded: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&s.db)
        .await?;
    if password.len() > 1024 || !verify(s, Some(encoded), password).await? {
        return Err(Error::bad("The password is not correct").code("wrong_password"));
    }
    Ok(())
}
/// `POST /api/v1/me/totp/disable`: needs the password and a current code (or a recovery code).
pub async fn disable(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
    Json(input): Json<WithPassword>,
) -> Result<StatusCode> {
    caller.human()?;
    check_password(&s, &ip, &caller, input.password).await?;
    let mut tx = s.db.begin().await?;
    if !second_factor(&mut tx, &caller.user, input.code.as_deref().unwrap_or("")).await? {
        return Err(Error::bad("That code is not right").code("wrong_code"));
    }
    sqlx::query(
        "UPDATE users SET totp_secret=NULL,totp_pending=NULL,totp_last_step=NULL WHERE id=?",
    )
    .bind(&caller.user)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM recovery_codes WHERE user_id=?")
        .bind(&caller.user)
        .execute(&mut *tx)
        .await?;
    super::audit::record(
        &mut *tx,
        Some(&caller.user),
        "totp_disabled",
        Some(&caller.user),
        Some(&ip),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
/// `POST /api/v1/me/totp/recovery`: a fresh set of recovery codes (the old ones stop working).
pub async fn regenerate(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    caller: Caller,
    Json(input): Json<WithPassword>,
) -> Result<Json<serde_json::Value>> {
    caller.human()?;
    check_password(&s, &ip, &caller, input.password).await?;
    let mut tx = s.db.begin().await?;
    let on: Option<String> = sqlx::query_scalar("SELECT totp_secret FROM users WHERE id=?")
        .bind(&caller.user)
        .fetch_one(&mut *tx)
        .await?;
    if on.is_none() {
        return Err(Error::bad("Two-step sign-in is off"));
    }
    let codes = store_recovery(&mut tx, &caller.user).await?;
    super::audit::record(
        &mut *tx,
        Some(&caller.user),
        "recovery_codes_renewed",
        Some(&caller.user),
        Some(&ip),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(serde_json::json!({"recovery_codes": codes})))
}

/// Checks a code from the app (once per step) or a recovery code (once ever).
async fn second_factor(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    user: &str,
    code: &str,
) -> Result<bool> {
    let r = sqlx::query("SELECT totp_secret,totp_last_step FROM users WHERE id=?")
        .bind(user)
        .fetch_one(&mut **tx)
        .await?;
    let Some(secret) = r.get::<Option<String>, _>("totp_secret") else {
        return Ok(false);
    };
    if let Some(step) = matching_step(
        &secret,
        code,
        Utc::now().timestamp(),
        r.get("totp_last_step"),
    ) {
        sqlx::query("UPDATE users SET totp_last_step=? WHERE id=?")
            .bind(step)
            .bind(user)
            .execute(&mut **tx)
            .await?;
        return Ok(true);
    }
    let used = sqlx::query("DELETE FROM recovery_codes WHERE hash=? AND user_id=?")
        .bind(hash(canonical_recovery(code)))
        .bind(user)
        .execute(&mut **tx)
        .await?;
    Ok(used.rows_affected() == 1)
}

/// After a correct password: a challenge instead of a session when two-step sign-in is on.
pub(crate) async fn challenge_for(s: &State, user: &str) -> Result<Option<String>> {
    let on: Option<String> = sqlx::query_scalar("SELECT totp_secret FROM users WHERE id=?")
        .bind(user)
        .fetch_one(&s.db)
        .await?;
    if on.is_none() {
        return Ok(None);
    }
    if guard::mfa_blocked(s, user) {
        return Err(guard::too_many_attempts());
    }
    let challenge = secret();
    sqlx::query("INSERT INTO mfa_challenges(hash,user_id,expires_at) VALUES (?,?,?)")
        .bind(hash(&challenge))
        .bind(user)
        .bind(Utc::now().timestamp() + CHALLENGE_SECONDS)
        .execute(&s.db)
        .await?;
    Ok(Some(challenge))
}
#[derive(Deserialize)]
pub struct Answer {
    pub challenge: String,
    pub code: String,
}
/// `POST /api/v1/auth/mfa`: completes a sign-in with the code; five tries per challenge.
pub async fn answer(
    ExtractState(s): ExtractState<State>,
    ip: ClientIp,
    headers: HeaderMap,
    Json(input): Json<Answer>,
) -> Result<Response> {
    guard::code_attempt(&s, &ip, "mfa")?;
    let expired =
        || Error::bad("The sign-in expired; enter your password again").code("mfa_expired");
    if input.challenge.len() > 128 {
        return Err(expired());
    }
    let mut tx = s.db.begin().await?;
    let user: String = sqlx::query_scalar("UPDATE mfa_challenges SET attempts=attempts+1 WHERE hash=? AND expires_at>? AND attempts<? RETURNING user_id")
        .bind(hash(&input.challenge))
        .bind(Utc::now().timestamp())
        .bind(CHALLENGE_ATTEMPTS)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(expired)?;
    // Refused without using up a try: the transaction rolls back.
    if guard::mfa_blocked(&s, &user) {
        return Err(guard::too_many_attempts());
    }
    if !second_factor(&mut tx, &user, &input.code).await? {
        tx.commit().await?;
        guard::mfa_failed(&s, &user);
        super::audit::note(&s, None, "mfa_failed", Some(&user), Some(&ip), None).await;
        return Err(Error::bad("That code is not right").code("wrong_code"));
    }
    sqlx::query("DELETE FROM mfa_challenges WHERE hash=?")
        .bind(hash(&input.challenge))
        .execute(&mut *tx)
        .await?;
    let username: String =
        sqlx::query_scalar("SELECT username FROM users WHERE id=? AND disabled=0")
            .bind(&user)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(Error::unauthorized)?;
    super::audit::record(
        &mut *tx,
        Some(&user),
        "login",
        Some(&user),
        Some(&ip),
        Some("two-step".into()),
    )
    .await?;
    tx.commit().await?;
    let session = session(&s, &headers, &ip, &user, &username).await?;
    Ok(session_response(&s, &headers, session))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rfc_6238_vectors() {
        // RFC 6238, SHA-1 secret "12345678901234567890": 8-digit codes, last six digits here.
        let secret = b"12345678901234567890";
        assert_eq!(totp(secret, 59 / 30), "287082");
        assert_eq!(totp(secret, 1111111109 / 30), "081804");
        assert_eq!(totp(secret, 1234567890 / 30), "005924");
        assert_eq!(totp(secret, 2000000000 / 30), "279037");
    }
    #[test]
    fn codes_allow_drift_but_not_replay() {
        let b32 = BASE32_NOPAD.encode(b"12345678901234567890");
        let now = 1111111109;
        assert_eq!(matching_step(&b32, "081804", now, None), Some(now / 30));
        assert_eq!(
            matching_step(&b32, "081 804", now + 30, None),
            Some(now / 30)
        );
        assert_eq!(matching_step(&b32, "081804", now, Some(now / 30)), None);
        assert_eq!(matching_step(&b32, "000000", now, None), None);
        assert_eq!(matching_step(&b32, "12345", now, None), None);
    }
}
