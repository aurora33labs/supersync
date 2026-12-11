//! Webhooks: project owners point SuperSync at a URL and every matching activity event is POSTed
//! there as JSON, signed with HMAC-SHA256. Delivery follows the activity log in order, retries
//! with growing pauses, and pauses a hook after many failures. By default only public HTTPS
//! addresses are allowed, so a webhook can't be used to reach the server's own network.
use super::auth::Caller;
use super::*;
use axum::extract::{Path, State as ExtractState};
use hmac::{Hmac, KeyInit, Mac};
use sqlx::Row;
use std::net::{IpAddr, SocketAddr};

const BATCH: i64 = 20;
const PAUSE_AFTER: i64 = 50;
const KEEP_DELIVERIES: i64 = 50;

/// Addresses a webhook may never reach unless private targets are allowed.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            let first = seg[0];
            // Forms that carry an IPv4 address must pass the IPv4 rules for that address:
            // NAT64 (64:ff9b::/96), 6to4 (2002::/16) and the deprecated IPv4-compatible ::a.b.c.d.
            let embedded = |hi: u16, lo: u16| {
                let [a, b] = hi.to_be_bytes();
                let [c, d] = lo.to_be_bytes();
                is_public(IpAddr::V4(std::net::Ipv4Addr::new(a, b, c, d)))
            };
            if first == 0x64 && seg[1] == 0xff9b && seg[2..6] == [0; 4] {
                return embedded(seg[6], seg[7]);
            }
            if first == 0x2002 {
                return embedded(seg[1], seg[2]);
            }
            if seg[..6] == [0; 6] {
                return embedded(seg[6], seg[7]);
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                // Site-local, deprecated but still routed on some networks.
                || (first & 0xffc0) == 0xfec0
                // The local-use NAT64 prefix (64:ff9b:1::/48) reaches whatever the operator maps.
                || (first == 0x64 && seg[1] == 0xff9b)
                || first == 0x2001 && seg[1] == 0x0db8)
        }
    }
}
fn allow_private() -> bool {
    std::env::var("SUPERSYNC_WEBHOOKS_ALLOW_PRIVATE").is_ok_and(|v| v == "true" || v == "1")
}
/// Checks the URL and resolves it once; the request then goes to exactly that address, so a DNS
/// answer can't change between the check and the delivery.
async fn target(url: &str) -> Result<(reqwest::Url, String, SocketAddr)> {
    let invalid = |why: &str| Error::bad(format!("Webhook URL: {why}")).code("invalid_webhook_url");
    let parsed = reqwest::Url::parse(url).map_err(|_| invalid("not a valid URL"))?;
    let private_ok = allow_private();
    match parsed.scheme() {
        "https" => {}
        "http" if private_ok => {}
        _ => return Err(invalid("use https://")),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(invalid(
            "put credentials in a header-free URL path or query instead",
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| invalid("no host"))?
        .to_string();
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| invalid("no port"))?;
    let addr = tokio::net::lookup_host((host.trim_matches(['[', ']']), port))
        .await
        .map_err(|_| invalid("the host does not resolve"))?
        .find(|a| private_ok || is_public(a.ip()))
        .ok_or_else(|| invalid("it points to a private or local address"))?;
    Ok((parsed, host, addr))
}

fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

/// A client bound to one resolved address. A hook's deliveries in one pass share it (and its
/// connection) while the host still resolves to the same address.
struct Pinned {
    host: String,
    addr: SocketAddr,
    client: reqwest::Client,
}
/// Sends one payload. Returns the HTTP status, or the reason it could not be delivered.
async fn deliver(
    url: &str,
    secret: &str,
    event: &str,
    delivery: &str,
    body: &[u8],
    pinned: &mut Option<Pinned>,
) -> std::result::Result<u16, String> {
    let (url, host, addr) = target(url).await.map_err(|e| e.2)?;
    if !pinned
        .as_ref()
        .is_some_and(|p| p.host == host && p.addr == addr)
    {
        let client = reqwest::Client::builder()
            .resolve(host.trim_matches(['[', ']']), addr)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(10))
            .user_agent(concat!("SuperSync-Webhook/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        *pinned = Some(Pinned { host, addr, client });
    }
    let client = &pinned.as_ref().expect("set above").client;
    let response = client
        .post(url)
        .header("content-type", "application/json")
        .header("x-supersync-event", event)
        .header("x-supersync-delivery", delivery)
        .header("x-supersync-signature", sign(secret, body))
        .body(body.to_vec())
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "timed out after 10 s".to_string()
            } else {
                "could not connect".to_string()
            }
        })?;
    Ok(response.status().as_u16())
}

/// The JSON sent for one activity event.
async fn payload(s: &State, seq: i64) -> Result<Option<(String, Vec<u8>)>> {
    let Some(r) = sqlx::query("SELECT e.*,u.display_name AS author,u.username,p.name AS project_name,(SELECT r.title FROM items i JOIN revisions r ON r.item_id=i.id AND r.version=i.head WHERE i.id=e.item_id) AS title,(SELECT i.head FROM items i WHERE i.id=e.item_id) AS version FROM events e JOIN users u ON u.id=e.author_id JOIN projects p ON p.id=e.project_id WHERE e.seq=?")
        .bind(seq)
        .fetch_optional(&s.db)
        .await?
    else {
        return Ok(None);
    };
    let action: String = r.get("action");
    let item = r.get::<Option<String>, _>("item_id").map(|id| {
        serde_json::json!({"id": id, "title": r.get::<Option<String>, _>("title"), "version": r.get::<Option<i64>, _>("version")})
    });
    let body = serde_json::to_vec(&serde_json::json!({
        "id": seq,
        "action": action,
        "created_at": r.get::<String, _>("created_at"),
        "project": {"id": r.get::<String, _>("project_id"), "name": r.get::<String, _>("project_name")},
        "item": item,
        "author": {"name": r.get::<String, _>("author"), "username": r.get::<String, _>("username")},
        "via": r.get::<Option<String>, _>("via"),
        "detail": r.get::<Option<String>, _>("detail").and_then(|d| serde_json::from_str::<serde_json::Value>(&d).ok()),
    }))?;
    Ok(Some((action, body)))
}

fn wants(events: &str, action: &str) -> bool {
    events == "*" || events.split(',').any(|e| e == action)
}

/// Hooks delivered at the same time; one slow endpoint only holds up its own hook.
const CONCURRENT_HOOKS: usize = 8;
/// One pass over every active hook: send what happened since its last delivery, in order. The
/// first failure stops that hook until its pause is over. Hooks go in parallel (a slow endpoint
/// can take 10 s per event), each one strictly in order.
pub async fn dispatch_once(s: &State) -> Result<()> {
    use futures_util::StreamExt;
    let now_ts = Utc::now().timestamp();
    let hooks = sqlx::query("SELECT * FROM webhooks WHERE active=1 AND next_attempt<=?")
        .bind(now_ts)
        .fetch_all(&s.db)
        .await?;
    futures_util::stream::iter(hooks)
        .for_each_concurrent(CONCURRENT_HOOKS, |hook| async move {
            if let Err(Error(_, _, message)) = dispatch_hook(s, hook, now_ts).await {
                tracing::warn!(message, "webhook delivery failed");
            }
        })
        .await;
    Ok(())
}
async fn dispatch_hook(s: &State, hook: sqlx::sqlite::SqliteRow, now_ts: i64) -> Result<()> {
    let id: String = hook.get("id");
    let mut pinned = None;
    let events: String = hook.get("events");
    let pending: Vec<i64> = sqlx::query_scalar(
        "SELECT seq FROM events WHERE project_id=? AND seq>? ORDER BY seq LIMIT ?",
    )
    .bind(hook.get::<String, _>("project_id"))
    .bind(hook.get::<i64, _>("last_seq"))
    .bind(BATCH)
    .fetch_all(&s.db)
    .await?;
    for seq in pending {
        let Some((action, body)) = payload(s, seq).await? else {
            continue;
        };
        if !wants(&events, &action) {
            sqlx::query("UPDATE webhooks SET last_seq=? WHERE id=?")
                .bind(seq)
                .bind(&id)
                .execute(&s.db)
                .await?;
            continue;
        }
        let started = std::time::Instant::now();
        let result = deliver(
            &hook.get::<String, _>("url"),
            &hook.get::<String, _>("secret"),
            &action,
            &seq.to_string(),
            &body,
            &mut pinned,
        )
        .await;
        let elapsed = started.elapsed().as_millis() as i64;
        let (status, error) = match &result {
            Ok(code) if (200..300).contains(code) => (Some(*code as i64), None),
            Ok(code) => (Some(*code as i64), Some(format!("answered {code}"))),
            Err(e) => (None, Some(e.clone())),
        };
        sqlx::query("INSERT INTO webhook_deliveries(webhook_id,event_seq,action,status,error,duration_ms,created_at) VALUES (?,?,?,?,?,?,?)")
            .bind(&id).bind(seq).bind(&action).bind(status).bind(&error).bind(elapsed).bind(now())
            .execute(&s.db).await?;
        sqlx::query("DELETE FROM webhook_deliveries WHERE webhook_id=? AND id NOT IN (SELECT id FROM webhook_deliveries WHERE webhook_id=? ORDER BY id DESC LIMIT ?)")
            .bind(&id).bind(&id).bind(KEEP_DELIVERIES)
            .execute(&s.db).await?;
        if error.is_none() {
            sqlx::query("UPDATE webhooks SET last_seq=?,failures=0,next_attempt=0,last_status=?,last_error=NULL,last_delivery_at=? WHERE id=?")
                .bind(seq).bind(status).bind(now()).bind(&id)
                .execute(&s.db).await?;
            continue;
        }
        // Waits 10 s, 20 s, 40 s… up to an hour; after many failures the hook pauses and
        // its owner is told.
        let failures: i64 = hook.get::<i64, _>("failures") + 1;
        let wait = (10i64 << failures.min(9)).min(3600);
        let paused = failures >= PAUSE_AFTER;
        sqlx::query("UPDATE webhooks SET failures=?,next_attempt=?,last_status=?,last_error=?,last_delivery_at=?,active=? WHERE id=?")
            .bind(failures).bind(now_ts + wait).bind(status).bind(&error).bind(now()).bind(!paused).bind(&id)
            .execute(&s.db).await?;
        if paused {
            let mut tx = s.db.begin().await?;
            let owner: String = hook.get("created_by");
            super::comments::notify(
                &mut tx,
                std::slice::from_ref(&owner),
                "webhook_paused",
                &hook.get::<String, _>("project_id"),
                None,
                None,
                Some(&hook.get::<String, _>("url")),
            )
            .await?;
            tx.commit().await?;
        }
        break;
    }
    Ok(())
}
/// Delivers webhooks every few seconds for as long as the server runs.
pub fn schedule(s: State) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(5));
        loop {
            interval.tick().await;
            if let Err(Error(_, _, message)) = dispatch_once(&s).await {
                tracing::warn!(message, "webhook delivery failed");
            }
        }
    });
}

fn hook_json(r: &sqlx::sqlite::SqliteRow) -> serde_json::Value {
    serde_json::json!({
        "id": r.get::<String, _>("id"),
        "url": r.get::<String, _>("url"),
        "events": r.get::<String, _>("events").split(',').map(str::to_string).collect::<Vec<_>>(),
        "active": r.get::<i64, _>("active") != 0,
        "failures": r.get::<i64, _>("failures"),
        "last_status": r.get::<Option<i64>, _>("last_status"),
        "last_error": r.get::<Option<String>, _>("last_error"),
        "last_delivery_at": r.get::<Option<String>, _>("last_delivery_at"),
        "created_at": r.get::<String, _>("created_at"),
    })
}
pub async fn list(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>> {
    caller.owner(&s, &project).await?;
    let rows = sqlx::query("SELECT * FROM webhooks WHERE project_id=? ORDER BY created_at")
        .bind(&project)
        .fetch_all(&s.db)
        .await?;
    Ok(Json(rows.iter().map(hook_json).collect()))
}
#[derive(Deserialize)]
pub struct NewHook {
    pub url: String,
    /// Activity actions to send (`published`, `revised`…); empty or `["*"]` sends everything.
    #[serde(default)]
    pub events: Vec<String>,
}
fn events_field(events: &[String]) -> Result<String> {
    if events.is_empty() || events.iter().any(|e| e == "*") {
        return Ok("*".into());
    }
    if events.len() > 30
        || events.iter().any(|e| {
            e.is_empty() || e.len() > 40 || !e.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        })
    {
        return Err(Error::bad("Unknown event names"));
    }
    Ok(events.join(","))
}
/// Owners add a webhook; the signing secret is shown once.
pub async fn create(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(project): Path<String>,
    Json(input): Json<NewHook>,
) -> Result<Json<serde_json::Value>> {
    caller.owner(&s, &project).await?;
    if input.url.len() > 2000 {
        return Err(Error::bad("The URL is too long"));
    }
    target(&input.url).await?;
    let events = events_field(&input.events)?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM webhooks WHERE project_id=?")
        .bind(&project)
        .fetch_one(&s.db)
        .await?;
    if count >= 10 {
        return Err(Error::bad("A project can have up to 10 webhooks"));
    }
    let hook = id();
    let secret = format!("whsec_{}", secret());
    // Start after the latest event: a new hook does not replay history.
    let last: i64 =
        sqlx::query_scalar("SELECT COALESCE(max(seq),0) FROM events WHERE project_id=?")
            .bind(&project)
            .fetch_one(&s.db)
            .await?;
    sqlx::query("INSERT INTO webhooks(id,project_id,url,secret,events,created_by,created_at,last_seq) VALUES (?,?,?,?,?,?,?,?)")
        .bind(&hook).bind(&project).bind(&input.url).bind(&secret).bind(&events).bind(&caller.user).bind(now()).bind(last)
        .execute(&s.db).await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "webhook_created",
        Some(&project),
        None,
        Some(input.url.clone()),
    )
    .await;
    Ok(Json(serde_json::json!({"id": hook, "secret": secret})))
}
async fn owned(s: &State, caller: &Caller, hook: &str) -> Result<sqlx::sqlite::SqliteRow> {
    let r = sqlx::query("SELECT * FROM webhooks WHERE id=?")
        .bind(hook)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(Error::missing)?;
    caller.owner(s, &r.get::<String, _>("project_id")).await?;
    Ok(r)
}
#[derive(Deserialize)]
pub struct HookUpdate {
    pub active: Option<bool>,
    pub url: Option<String>,
    pub events: Option<Vec<String>>,
}
pub async fn update(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(hook): Path<String>,
    Json(input): Json<HookUpdate>,
) -> Result<Json<serde_json::Value>> {
    owned(&s, &caller, &hook).await?;
    if let Some(url) = &input.url {
        target(url).await?;
        sqlx::query("UPDATE webhooks SET url=? WHERE id=?")
            .bind(url)
            .bind(&hook)
            .execute(&s.db)
            .await?;
    }
    if let Some(events) = &input.events {
        sqlx::query("UPDATE webhooks SET events=? WHERE id=?")
            .bind(events_field(events)?)
            .bind(&hook)
            .execute(&s.db)
            .await?;
    }
    if let Some(active) = input.active {
        // Turning a hook back on retries right away and forgets earlier failures.
        sqlx::query("UPDATE webhooks SET active=?,failures=0,next_attempt=0 WHERE id=?")
            .bind(active)
            .bind(&hook)
            .execute(&s.db)
            .await?;
    }
    Ok(Json(hook_json(&owned(&s, &caller, &hook).await?)))
}
pub async fn delete(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(hook): Path<String>,
) -> Result<StatusCode> {
    let r = owned(&s, &caller, &hook).await?;
    sqlx::query("DELETE FROM webhooks WHERE id=?")
        .bind(&hook)
        .execute(&s.db)
        .await?;
    super::audit::note(
        &s,
        Some(&caller.user),
        "webhook_deleted",
        Some(&r.get::<String, _>("project_id")),
        None,
        Some(r.get("url")),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
/// Sends a `ping` now and reports what the endpoint answered.
pub async fn test(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(hook): Path<String>,
) -> Result<Json<serde_json::Value>> {
    let r = owned(&s, &caller, &hook).await?;
    let body = serde_json::to_vec(
        &serde_json::json!({"action": "ping", "hook": hook, "created_at": now()}),
    )?;
    let started = std::time::Instant::now();
    let result = deliver(
        &r.get::<String, _>("url"),
        &r.get::<String, _>("secret"),
        "ping",
        "ping",
        &body,
        &mut None,
    )
    .await;
    let ms = started.elapsed().as_millis() as i64;
    Ok(Json(match result {
        Ok(status) => {
            serde_json::json!({"ok": (200..300).contains(&status), "status": status, "duration_ms": ms})
        }
        Err(error) => serde_json::json!({"ok": false, "error": error, "duration_ms": ms}),
    }))
}
pub async fn deliveries(
    ExtractState(s): ExtractState<State>,
    caller: Caller,
    Path(hook): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>> {
    owned(&s, &caller, &hook).await?;
    let rows = sqlx::query("SELECT * FROM webhook_deliveries WHERE webhook_id=? ORDER BY id DESC")
        .bind(&hook)
        .fetch_all(&s.db)
        .await?;
    Ok(Json(
        rows.iter()
            .map(|r| {
                serde_json::json!({
                    "event_seq": r.get::<i64, _>("event_seq"),
                    "action": r.get::<String, _>("action"),
                    "status": r.get::<Option<i64>, _>("status"),
                    "error": r.get::<Option<String>, _>("error"),
                    "duration_ms": r.get::<i64, _>("duration_ms"),
                    "created_at": r.get::<String, _>("created_at"),
                })
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_addresses_are_refused() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.20.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "fec0::1",
            "64:ff9b::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "64:ff9b:1::1",
            "2002:7f00:1::",
            "2002:c0a8:101::1",
            "::127.0.0.1",
            "::10.0.0.1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        // Embedded IPv4 addresses are judged as IPv4.
        for ip in [
            "1.1.1.1",
            "203.0.114.1",
            "2606:4700::1111",
            "64:ff9b::808:808",
            "2002:808:808::1",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }
    #[test]
    fn signatures_match_the_documented_scheme() {
        // python3 -c 'import hmac,hashlib;print(hmac.new(b"secret",b"{\"a\":1}",hashlib.sha256).hexdigest())'
        assert_eq!(
            sign("secret", br#"{"a":1}"#),
            "sha256=aa9e2e3575f5d7098b6caccd790888c36d5fdb63342a73bada2d6a51747a8494"
        );
        assert!(wants("*", "published"));
        assert!(wants("published,revised", "revised"));
        assert!(!wants("published", "trashed"));
    }
}
