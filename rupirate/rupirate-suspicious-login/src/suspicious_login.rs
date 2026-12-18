use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

use laravel::http::Request;
use serde::Serialize;

use crate::config::SuspiciousLoginConfig;
use crate::location::Location;

/// How much of a user-agent string is kept (characters). A client can
/// send a multi-megabyte header; storing it whole on every login would
/// bloat the attempts table, so anything longer is cut here. The cut
/// happens before device parsing, so the stored string and the parsed
/// device always agree.
pub const MAX_USER_AGENT_CHARS: usize = 1024;

/// Cut a user-agent string to `MAX_USER_AGENT_CHARS` characters, on a
/// character boundary.
pub fn bound_user_agent(user_agent: &str) -> String {
    if user_agent.chars().count() <= MAX_USER_AGENT_CHARS {
        user_agent.to_string()
    } else {
        user_agent.chars().take(MAX_USER_AGENT_CHARS).collect()
    }
}

/// Where a login came from: IP + user agent.
#[derive(Clone, Debug)]
pub struct LoginContext {
    /// Source IP address.
    pub ip: IpAddr,
    /// Full user-agent string, bounded to `MAX_USER_AGENT_CHARS`.
    pub user_agent: String,
    /// When the login happened.
    pub at: SystemTime,
    /// Raw value of the `suspicious_login_device` cookie, when the
    /// request carried one. The monitor checks it against the user;
    /// a cookie for another user, or a malformed one, counts as no
    /// cookie.
    pub device_cookie: Option<String>,
    /// Location resolved before the check (for example from Cloudflare
    /// headers, via `Location::from_cloudflare_headers`). When set,
    /// the monitor uses it instead of calling its locator.
    pub location: Option<Location>,
}

impl LoginContext {
    /// A login context for now.
    pub fn new(ip: IpAddr, user_agent: impl Into<String>) -> Self {
        Self {
            // An IPv6-mapped IPv4 address is the same host as the
            // IPv4 address: canonicalize it so the new-IP check, the
            // stored IP, and the network all agree.
            ip: canonical_ip(ip),
            user_agent: bound_user_agent(&user_agent.into()),
            at: SystemTime::now(),
            device_cookie: None,
            location: None,
        }
    }

    /// Build from an HTTP request (IP + `User-Agent` header + device
    /// cookie). This does not read Cloudflare location headers: any
    /// client can send those, so they are only trusted behind
    /// Cloudflare; use `with_location` with
    /// `Location::from_cloudflare_headers` when the app really runs
    /// behind it.
    pub fn from_request(request: &Request) -> Self {
        Self {
            ip: canonical_ip(request.ip()),
            user_agent: bound_user_agent(request.header("user-agent").unwrap_or("")),
            at: SystemTime::now(),
            device_cookie: request.cookie(crate::device_cookie::COOKIE_NAME),
            location: None,
        }
    }

    /// Attach a pre-resolved location (for example from Cloudflare
    /// headers). The monitor uses it instead of its locator.
    pub fn with_location(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }

    /// Attach a raw device-cookie value, as `from_request` does.
    pub fn with_device_cookie(mut self, cookie: impl Into<String>) -> Self {
        self.device_cookie = Some(cookie.into());
        self
    }

    /// The device this login came from, e.g. `Chrome on macOS`.
    pub fn device(&self) -> String {
        parse_device(&self.user_agent)
    }

    /// The network this login came from: the /24 for IPv4, the first four
    /// hextets for IPv6. Used as a location proxy (no GeoIP database).
    pub fn network(&self) -> String {
        network_of(&self.ip)
    }
}

/// The /24 (IPv4) or /64-ish prefix (IPv6) of an address.
/// IPv4-mapped IPv6 addresses (`::ffff:203.0.113.10`) group with their
/// IPv4 /24, so one host never gets two networks.
/// An IPv6-mapped IPv4 address (`::ffff:8.8.8.8`) is the same host
/// as its IPv4 address: return the IPv4 form. Anything else passes
/// through unchanged.
pub fn canonical_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => ip,
        },
        IpAddr::V4(_) => ip,
    }
}

pub fn network_of(ip: &IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            format!("{}.{}.{}.0/24", octets[0], octets[1], octets[2])
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return network_of(&IpAddr::V4(v4));
            }
            let segments = v6.segments();
            format!(
                "{:x}:{:x}:{:x}:{:x}::/64",
                segments[0], segments[1], segments[2], segments[3]
            )
        }
    }
}

/// Best-effort device description from a user-agent string.
pub fn parse_device(user_agent: &str) -> String {
    let ua = user_agent.to_ascii_lowercase();
    let browser = if ua.contains("edg/")
        || ua.contains("edge/")
        || ua.contains("edga/")
        || ua.contains("edgios/")
    {
        "Edge"
    } else if ua.contains("opr/") || ua.contains("opera") {
        "Opera"
    } else if ua.contains("samsungbrowser/") {
        "Samsung Internet"
    } else if ua.contains("vivaldi/") {
        "Vivaldi"
    } else if ua.contains("chrome/") || ua.contains("crios/") {
        "Chrome"
    } else if ua.contains("firefox/") || ua.contains("fxios/") {
        "Firefox"
    } else if ua.contains("safari/") {
        "Safari"
    } else {
        "Unknown browser"
    };
    let os = if ua.contains("windows") {
        "Windows"
    } else if ua.contains("iphone") || ua.contains("ipad") {
        "iOS"
    } else if ua.contains("cros") {
        "ChromeOS"
    } else if ua.contains("mac os") {
        "macOS"
    } else if ua.contains("android") {
        "Android"
    } else if ua.contains("linux") {
        "Linux"
    } else {
        "Unknown OS"
    };
    format!("{browser} on {os}")
}

/// One remembered login (device + network) for a user.
#[derive(Clone, Debug, Serialize)]
pub struct LoginRecord {
    /// The user id (as a string, so any key type works).
    pub user_id: String,
    /// Source IP of the login.
    pub ip: String,
    /// /24 network (location proxy).
    pub network: String,
    /// Device description, e.g. `Chrome on macOS`.
    pub device: String,
    /// Full user-agent string.
    pub user_agent: String,
    /// First time this device/network was seen.
    pub first_seen: SystemTime,
    /// Most recent login from this device/network.
    pub last_seen: SystemTime,
    /// Logins from this device/network.
    pub count: u64,
}

/// What a login check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// A device + network this user has used before.
    Known,
    /// A device this user has never used.
    NewDevice { device: String },
    /// A network this user has never used.
    NewLocation { network: String },
    /// Both a new device and a new network.
    NewDeviceAndLocation { device: String, network: String },
}

impl Verdict {
    /// `true` for anything other than [`Verdict::Known`].
    pub fn is_suspicious(&self) -> bool {
        !matches!(self, Verdict::Known)
    }

    /// Human-readable reason, for notifications.
    pub fn reason(&self) -> String {
        match self {
            Verdict::Known => "known device and location".to_string(),
            Verdict::NewDevice { device } => format!("new device: {device}"),
            Verdict::NewLocation { network } => format!("new location: {network}"),
            Verdict::NewDeviceAndLocation { device, network } => {
                format!("new device ({device}) from a new location ({network})")
            }
        }
    }
}

/// Dispatched when a suspicious login is detected, so applications can
/// notify the user (mail, SMS, …) by listening for it. The full event
/// type lives in [`crate::events`]; the lightweight path leaves
/// `score` empty because it does not score logins.
pub use crate::events::SuspiciousLoginDetected;

/// Storage for known logins. Implement it to persist records (database,
/// Redis, …); the default is in-memory.
pub trait LoginStore: Send + Sync {
    /// All known logins for a user.
    fn known_logins(&self, user_id: &str) -> Vec<LoginRecord>;
    /// Record a login (insert, or bump the matching record's count).
    fn record(&self, record: LoginRecord);
    /// Forget everything known about a user.
    fn forget_user(&self, user_id: &str);
}

/// In-memory login store (per process).
#[derive(Debug, Default)]
pub struct InMemoryLoginStore {
    records: RwLock<HashMap<String, Vec<LoginRecord>>>,
}

impl InMemoryLoginStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl LoginStore for InMemoryLoginStore {
    fn known_logins(&self, user_id: &str) -> Vec<LoginRecord> {
        self.records
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(user_id)
            .cloned()
            .unwrap_or_default()
    }

    fn record(&self, record: LoginRecord) {
        let mut records = self.records.write().unwrap_or_else(|e| e.into_inner());
        // Bound total users as well as records per user: an
        // attacker cycling account ids must not grow this map
        // without limit. Evicted users simply get a fresh baseline.
        const MAX_USERS: usize = 100_000;
        if !records.contains_key(&record.user_id) && records.len() >= MAX_USERS {
            if let Some(oldest) = records
                .iter()
                .min_by_key(|(_, logins)| logins.iter().map(|r| r.last_seen).max())
                .map(|(user, _)| user.clone())
            {
                records.remove(&oldest);
            }
        }
        let entry = records.entry(record.user_id.clone()).or_default();
        if let Some(existing) = entry
            .iter_mut()
            .find(|r| r.device == record.device && r.network == record.network)
        {
            existing.last_seen = record.last_seen;
            existing.ip = record.ip;
            existing.count += 1;
        } else {
            entry.push(record);
        }
    }

    fn forget_user(&self, user_id: &str) {
        self.records
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(user_id);
    }
}

/// Detects logins from new devices or locations.
///
/// Laravel Rust 0.4.0 added framework authentication events
/// (`laravel::auth::events`), but this package does not subscribe to
/// them yet, so call
/// [`SuspiciousLogin::check_and_record`] from your login handler after a
/// successful login, or use the async [`crate::monitor::SuspiciousLoginMonitor`]
/// for the full risk-scored path.
#[derive(Clone)]
pub struct SuspiciousLogin {
    store: Arc<dyn LoginStore>,
    notify_on_suspicious: bool,
    max_known_per_user: usize,
}

impl SuspiciousLogin {
    /// Build from the package config section (in-memory store).
    pub fn new(config: &SuspiciousLoginConfig) -> Self {
        Self::with_store(
            Arc::new(InMemoryLoginStore::new()),
            config.notify_on_suspicious,
            config.max_known_per_user,
        )
    }

    /// Build with a custom store.
    pub fn with_store(
        store: Arc<dyn LoginStore>,
        notify_on_suspicious: bool,
        max_known_per_user: usize,
    ) -> Self {
        Self {
            store,
            notify_on_suspicious,
            max_known_per_user: max_known_per_user.max(1),
        }
    }

    /// Check a login without recording it.
    pub fn check(&self, user_id: &str, context: &LoginContext) -> Verdict {
        let known = self.store.known_logins(user_id);
        if known.is_empty() {
            // First login ever: nothing to compare against. Spatie treats
            // the first login as the baseline, not as suspicious.
            return Verdict::Known;
        }
        let device = context.device();
        let network = context.network();
        let known_device = known.iter().any(|r| r.device == device)
            || context.device_cookie.as_deref().is_some_and(|cookie| {
                crate::device_cookie::DeviceCookie::recognize(cookie, user_id).is_some()
            });
        let known_network = known.iter().any(|r| r.network == network);
        match (known_device, known_network) {
            (true, true) => Verdict::Known,
            (false, true) => Verdict::NewDevice { device },
            (true, false) => Verdict::NewLocation { network },
            (false, false) => Verdict::NewDeviceAndLocation { device, network },
        }
    }

    /// Record a login (insert, or bump the matching record).
    pub fn record_login(&self, user_id: &str, context: &LoginContext) {
        self.store.record(LoginRecord {
            user_id: user_id.to_string(),
            ip: context.ip.to_string(),
            network: context.network(),
            device: context.device(),
            user_agent: context.user_agent.clone(),
            first_seen: context.at,
            last_seen: context.at,
            count: 1,
        });
        // Enforce the per-user cap.
        let mut known = self.store.known_logins(user_id);
        if known.len() > self.max_known_per_user {
            known.sort_by_key(|r| r.last_seen);
            let excess = known.len() - self.max_known_per_user;
            // Rebuild: keep only the newest records.
            let keep: Vec<LoginRecord> = known.into_iter().skip(excess).collect();
            self.store.forget_user(user_id);
            for record in keep {
                self.store.record(record);
            }
        }
    }

    /// Check a login, record it, and dispatch
    /// [`SuspiciousLoginDetected`] when it is suspicious (and
    /// notifications are enabled). Returns the verdict.
    pub fn check_and_record(&self, user_id: &str, context: &LoginContext) -> Verdict {
        let verdict = self.check(user_id, context);
        self.record_login(user_id, context);
        if verdict.is_suspicious() && self.notify_on_suspicious {
            let reason_name = match &verdict {
                Verdict::NewDevice { .. } => "new_device",
                Verdict::NewLocation { .. } => "new_location",
                Verdict::NewDeviceAndLocation { .. } => "new_device_and_location",
                Verdict::Known => "known",
            };
            let _ = laravel::event::dispatch_background(SuspiciousLoginDetected {
                user_id: user_id.to_string(),
                ip: context.ip.to_string(),
                device: context.device(),
                reason: verdict.reason(),
                // The lightweight path does not score: the reason
                // carries the verdict, and the score stays unset.
                score: None,
                reasons: vec![crate::monitor::legacy_reason(reason_name, verdict.reason())],
                attempt_id: None,
            });
        }
        verdict
    }

    /// Known logins for a user.
    pub fn known_logins(&self, user_id: &str) -> Vec<LoginRecord> {
        self.store.known_logins(user_id)
    }

    /// Forget everything known about a user.
    pub fn forget_user(&self, user_id: &str) {
        self.store.forget_user(user_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login() -> SuspiciousLogin {
        SuspiciousLogin::new(&SuspiciousLoginConfig {
            notify_on_suspicious: false,
            max_known_per_user: 10,
            ..Default::default()
        })
    }

    fn ctx(ip: &str, ua: &str) -> LoginContext {
        LoginContext::new(ip.parse().unwrap(), ua)
    }

    const CHROME_MAC: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";
    const FIREFOX_WIN: &str =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0";

    #[test]
    fn first_login_is_the_baseline() {
        let login = login();
        let verdict = login.check("user-1", &ctx("203.0.113.10", CHROME_MAC));
        assert_eq!(verdict, Verdict::Known);
    }

    #[test]
    fn same_device_and_network_is_known() {
        let login = login();
        login.record_login("user-1", &ctx("203.0.113.10", CHROME_MAC));
        let verdict = login.check("user-1", &ctx("203.0.113.99", CHROME_MAC));
        assert_eq!(verdict, Verdict::Known);
    }

    #[test]
    fn new_device_is_flagged() {
        let login = login();
        login.record_login("user-1", &ctx("203.0.113.10", CHROME_MAC));
        let verdict = login.check("user-1", &ctx("203.0.113.10", FIREFOX_WIN));
        assert!(matches!(verdict, Verdict::NewDevice { .. }));
        assert!(verdict.reason().contains("Firefox"));
    }

    #[test]
    fn new_network_is_flagged() {
        let login = login();
        login.record_login("user-1", &ctx("203.0.113.10", CHROME_MAC));
        let verdict = login.check("user-1", &ctx("198.51.100.7", CHROME_MAC));
        assert!(matches!(verdict, Verdict::NewLocation { .. }));
    }

    #[test]
    fn new_device_and_network_is_flagged() {
        let login = login();
        login.record_login("user-1", &ctx("203.0.113.10", CHROME_MAC));
        let verdict = login.check("user-1", &ctx("198.51.100.7", FIREFOX_WIN));
        assert!(matches!(verdict, Verdict::NewDeviceAndLocation { .. }));
    }

    #[test]
    fn device_parsing_covers_common_browsers() {
        assert_eq!(parse_device(CHROME_MAC), "Chrome on macOS");
        assert_eq!(parse_device(FIREFOX_WIN), "Firefox on Windows");
        assert_eq!(
            parse_device("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1"),
            "Safari on iOS"
        );
    }

    #[test]
    fn networks_group_by_24() {
        assert_eq!(
            network_of(&"203.0.113.10".parse().unwrap()),
            "203.0.113.0/24"
        );
        assert_eq!(
            network_of(&"203.0.113.200".parse().unwrap()),
            "203.0.113.0/24"
        );
        assert_ne!(
            network_of(&"203.0.114.10".parse().unwrap()),
            network_of(&"203.0.113.10".parse().unwrap())
        );
    }

    #[test]
    fn ipv4_mapped_ipv6_groups_with_its_ipv4_network() {
        assert_eq!(
            network_of(&"::ffff:203.0.113.10".parse().unwrap()),
            network_of(&"203.0.113.10".parse().unwrap())
        );
        assert_eq!(
            network_of(&"::ffff:203.0.113.200".parse().unwrap()),
            "203.0.113.0/24"
        );
    }

    #[test]
    fn user_agent_is_bounded_at_1024_chars() {
        let long = "a".repeat(10_000);
        let context = ctx("203.0.113.10", &long);
        assert_eq!(context.user_agent.chars().count(), MAX_USER_AGENT_CHARS);
        assert_eq!(bound_user_agent("short"), "short");
        // Multi-byte characters are cut on a boundary, never split.
        let wide = "é".repeat(2000);
        let cut = bound_user_agent(&wide);
        assert_eq!(cut.chars().count(), MAX_USER_AGENT_CHARS);
        assert!(cut.is_char_boundary(cut.len()));
    }
}
