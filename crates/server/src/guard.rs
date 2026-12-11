//! Abuse protection shared by the routes: client addresses, rate limits and response headers.
use super::*;
use axum::{
    extract::{ConnectInfo, FromRequestParts, Request, State as ExtractState},
    http::{HeaderName, header, request::Parts},
    middleware::Next,
};
use std::net::SocketAddr;

/// Address used for rate limits: the TCP peer, or the client a trusted proxy reports.
#[derive(Clone, Debug)]
pub struct ClientIp(pub String);
impl ClientIp {
    /// Key for rate limits. One IPv6 host usually owns a whole /64, so it counts as one client.
    pub fn bucket(&self) -> String {
        match self.0.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V6(v6)) if v6.to_ipv4_mapped().is_none() => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
            Ok(std::net::IpAddr::V6(v6)) => v6.to_ipv4_mapped().unwrap().to_string(),
            _ => self.0.clone(),
        }
    }
}
impl FromRequestParts<State> for ClientIp {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(
        parts: &mut Parts,
        s: &State,
    ) -> std::result::Result<Self, Self::Rejection> {
        Ok(Self(client_ip(parts, s)))
    }
}
/// An address range such as `10.0.0.0/8`, `fd00::/8` or a single address.
#[derive(Clone, Debug, PartialEq)]
pub struct Cidr {
    network: std::net::IpAddr,
    prefix: u8,
}
impl std::str::FromStr for Cidr {
    type Err = String;
    fn from_str(value: &str) -> std::result::Result<Self, String> {
        let invalid = || format!("invalid address range: {value}");
        let (ip, prefix) = match value.trim().split_once('/') {
            Some((ip, prefix)) => (ip, Some(prefix)),
            None => (value.trim(), None),
        };
        let network: std::net::IpAddr = ip.parse().map_err(|_| invalid())?;
        let max = if network.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(p) => p
                .parse::<u8>()
                .ok()
                .filter(|p| *p <= max)
                .ok_or_else(invalid)?,
            None => max,
        };
        Ok(Self { network, prefix })
    }
}
impl Cidr {
    pub fn contains(&self, ip: std::net::IpAddr) -> bool {
        let ip = match ip {
            std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, std::net::IpAddr::V4),
            v4 => v4,
        };
        let bits = |a: std::net::IpAddr| -> u128 {
            match a {
                std::net::IpAddr::V4(v) => u32::from(v) as u128,
                std::net::IpAddr::V6(v) => u128::from(v),
            }
        };
        if ip.is_ipv4() != self.network.is_ipv4() {
            return false;
        }
        let width = if ip.is_ipv4() { 32 } else { 128 };
        if self.prefix == 0 {
            return true;
        }
        let shift = width - self.prefix as u32;
        bits(ip) >> shift == bits(self.network) >> shift
    }
}
/// Forwarded headers count only from a trusted proxy: any peer when no list is configured,
/// else one whose address is in `trusted_proxies`.
pub fn proxy_trusted(parts: &Parts, s: &State) -> bool {
    if !s.config.trust_proxy {
        return false;
    }
    if s.config.trusted_proxies.is_empty() {
        return true;
    }
    parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|c| {
            s.config
                .trusted_proxies
                .iter()
                .any(|r| r.contains(c.0.ip()))
        })
}
fn client_ip(parts: &Parts, s: &State) -> String {
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_string())
        .unwrap_or_else(|| "unknown".into());
    if !proxy_trusted(parts, s) {
        return peer;
    }
    let header_value = |name: &str| {
        parts
            .headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty() && v.len() <= 64)
            .map(str::to_string)
    };
    if let Some(name) = &s.config.client_ip_header {
        return header_value(name).unwrap_or(peer);
    }
    // The last hop is the one our own proxy appended; earlier entries are client-controlled.
    parts
        .headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .rfind(|v| !v.is_empty() && v.len() <= 64)
        .map(str::to_string)
        .unwrap_or(peer)
}

/// Fixed-window counters keyed by purpose and caller. Memory stays bounded: when full, expired
/// windows go first and then the oldest ones, but a key that is over its limit is never evicted,
/// so flooding the table with junk keys can't reset an attacker's own counters.
#[derive(Default)]
pub struct Limiter {
    windows: std::sync::Mutex<HashMap<String, Window>>,
}
struct Window {
    start: i64,
    hits: u32,
    max: u32,
    length: i64,
}
impl Window {
    fn live(&self, now: i64) -> bool {
        self.start + self.length > now
    }
    fn blocked(&self, now: i64) -> bool {
        self.live(now) && self.hits > self.max
    }
}
const LIMITER_CAPACITY: usize = 50_000;
impl Limiter {
    /// Count one hit; fails once `key` passed `max` hits within `window` seconds.
    pub fn hit(&self, key: String, max: u32, window: i64) -> Result<()> {
        let now = Utc::now().timestamp();
        let limited = || {
            Error(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Too many attempts; wait a few minutes and try again".into(),
            )
        };
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        if windows.len() >= LIMITER_CAPACITY && !windows.contains_key(&key) {
            windows.retain(|_, w| w.live(now));
            if windows.len() >= LIMITER_CAPACITY {
                let mut starts: Vec<i64> = windows
                    .values()
                    .filter(|w| !w.blocked(now))
                    .map(|w| w.start)
                    .collect();
                starts.sort_unstable();
                if let Some(&cutoff) = starts.get(starts.len() / 2) {
                    windows.retain(|_, w| w.blocked(now) || w.start > cutoff);
                }
            }
            // Only blocked keys left: refuse new ones rather than forget who is blocked.
            if windows.len() >= LIMITER_CAPACITY {
                return Err(limited());
            }
        }
        let entry = windows.entry(key).or_insert(Window {
            start: now,
            hits: 0,
            max,
            length: window,
        });
        if !entry.live(now) {
            *entry = Window {
                start: now,
                hits: 0,
                max,
                length: window,
            };
        }
        entry.hits = entry.hits.saturating_add(1);
        if entry.hits > max {
            return Err(limited());
        }
        Ok(())
    }
    /// True while `key` is over its limit, without counting a hit.
    pub fn blocked(&self, key: &str) -> bool {
        let now = Utc::now().timestamp();
        self.windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .is_some_and(|w| w.blocked(now))
    }
    pub fn clear(&self, key: &str) {
        self.windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }
}

/// Password checks per address, and per address and account. The per-address check runs first,
/// so a refused address can't add keys for made-up usernames.
pub fn password_attempt(s: &State, ip: &ClientIp, username: &str) -> Result<()> {
    let username = username.to_lowercase();
    let ip = ip.bucket();
    s.limits.hit(format!("pw-ip:{ip}"), 50, 300)?;
    s.limits.hit(format!("pw:{ip}:{username}"), 10, 300)
}
/// A looser cap per account against guessing spread over many addresses. Only failures count,
/// and callers let through addresses the account signed in from before, so an attacker can't
/// lock the owner out.
const ACCOUNT_FAILURES: u32 = 100;
pub fn account_under_attack(s: &State, username: &str) -> bool {
    s.limits
        .blocked(&format!("pw-user:{}", username.to_lowercase()))
}
pub fn password_failed(s: &State, username: &str) {
    let _ = s.limits.hit(
        format!("pw-user:{}", username.to_lowercase()),
        ACCOUNT_FAILURES,
        300,
    );
}
pub fn too_many_attempts() -> Error {
    Error(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Too many attempts; wait a few minutes and try again".into(),
    )
}
pub fn password_ok(s: &State, ip: &ClientIp, username: &str) {
    s.limits
        .clear(&format!("pw:{}:{}", ip.bucket(), username.to_lowercase()));
}
/// Wrong second-factor codes per account, whatever the challenge or address. Each correct password
/// opens a fresh challenge with its own five tries, and a correct password clears the address
/// counters, so only this cap stops someone who knows the password from guessing codes. Nothing
/// but time resets it.
const MFA_FAILURES: u32 = 10;
const MFA_WINDOW: i64 = 900;
pub fn mfa_blocked(s: &State, user: &str) -> bool {
    s.limits.blocked(&format!("mfa-user:{user}"))
}
pub fn mfa_failed(s: &State, user: &str) {
    // `hit` refuses once past `max`, so `max` is the last failure still allowed.
    let _ = s
        .limits
        .hit(format!("mfa-user:{user}"), MFA_FAILURES - 1, MFA_WINDOW);
}
/// Endpoints that take a secret code (invites, resets, setup): generous for people, useless for guessing.
pub fn code_attempt(s: &State, ip: &ClientIp, purpose: &str) -> Result<()> {
    s.limits
        .hit(format!("code:{purpose}:{}", ip.bucket()), 30, 300)
}

/// Headers every response carries; the web UI adds its CSP on top.
pub async fn security_headers(
    ExtractState(s): ExtractState<State>,
    request: Request,
    next: Next,
) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    let mut set = |name: HeaderName, value: &'static str| {
        if !headers.contains_key(&name) {
            headers.insert(name, HeaderValue::from_static(value));
        }
    };
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::X_FRAME_OPTIONS, "DENY");
    set(header::REFERRER_POLICY, "no-referrer");
    set(
        HeaderName::from_static("permissions-policy"),
        "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
    );
    set(
        HeaderName::from_static("cross-origin-opener-policy"),
        "same-origin",
    );
    if s.config
        .public_url
        .as_deref()
        .is_some_and(|u| u.starts_with("https://"))
    {
        set(
            header::STRICT_TRANSPORT_SECURITY,
            "max-age=31536000; includeSubDomains",
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limiter_blocks_after_max_and_stays_bounded() {
        let l = Limiter::default();
        for _ in 0..3 {
            l.hit("a".into(), 3, 60).unwrap();
        }
        assert!(l.hit("a".into(), 3, 60).is_err());
        l.clear("a");
        assert!(l.hit("a".into(), 3, 60).is_ok());
        for i in 0..LIMITER_CAPACITY + 10 {
            l.hit(format!("k{i}"), 3, 60).unwrap();
        }
        assert!(l.windows.lock().unwrap().len() <= LIMITER_CAPACITY);
        // Unrelated keys still work after the flood.
        assert!(l.hit("fresh".into(), 3, 60).is_ok());
    }
    #[test]
    fn flooding_keys_does_not_reset_a_blocked_counter() {
        let l = Limiter::default();
        for _ in 0..4 {
            let _ = l.hit("attacker".into(), 3, 300);
        }
        for i in 0..LIMITER_CAPACITY * 2 {
            let _ = l.hit(format!("junk{i}"), 3, 300);
        }
        assert!(l.windows.lock().unwrap().len() <= LIMITER_CAPACITY);
        assert!(l.hit("attacker".into(), 3, 300).is_err());
    }
    #[test]
    fn mfa_failures_block_after_ten() {
        let l = Limiter::default();
        for _ in 0..MFA_FAILURES - 1 {
            let _ = l.hit("m".into(), MFA_FAILURES - 1, MFA_WINDOW);
            assert!(!l.blocked("m"));
        }
        let _ = l.hit("m".into(), MFA_FAILURES - 1, MFA_WINDOW);
        assert!(l.blocked("m"));
    }
    #[test]
    fn address_ranges() {
        let r: Cidr = "10.0.0.0/8".parse().unwrap();
        assert!(r.contains("10.1.2.3".parse().unwrap()));
        assert!(!r.contains("11.0.0.1".parse().unwrap()));
        assert!(r.contains("::ffff:10.9.9.9".parse().unwrap()));
        let one: Cidr = "203.0.113.7".parse().unwrap();
        assert!(one.contains("203.0.113.7".parse().unwrap()));
        assert!(!one.contains("203.0.113.8".parse().unwrap()));
        let v6: Cidr = "fd00::/8".parse().unwrap();
        assert!(v6.contains("fd12::1".parse().unwrap()));
        assert!(!v6.contains("fe80::1".parse().unwrap()));
        assert!("10.0.0.0/33".parse::<Cidr>().is_err());
        assert!("nonsense".parse::<Cidr>().is_err());
    }
    #[test]
    fn ipv6_addresses_share_their_64() {
        let a = ClientIp("2001:db8:1:2:aaaa::1".into()).bucket();
        let b = ClientIp("2001:db8:1:2:bbbb::9".into()).bucket();
        assert_eq!(a, b);
        assert_ne!(a, ClientIp("2001:db8:1:3::1".into()).bucket());
        assert_eq!(ClientIp("203.0.113.7".into()).bucket(), "203.0.113.7");
        assert_eq!(
            ClientIp("::ffff:203.0.113.7".into()).bucket(),
            "203.0.113.7"
        );
    }
}
