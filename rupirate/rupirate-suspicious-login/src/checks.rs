//! The checks: each one flags one suspicious signal and adds its
//! score. A check reads the attempt, the user's history, and the
//! store; it never writes anything and never sends mail.
//!
//! Each check carries a default score. Extra
//! rules (multiple countries, unusual time, country lists, IP
//! reputation) are opt-in: build one and push it onto a policy.

use std::pin::Pin;

use std::future::Future;

use crate::attempt::{LoginAttempt, Reason};
use crate::location::Location;
use crate::reputation::Reputation;
use crate::store::AttemptStore;
use crate::suspicious_login::{canonical_ip, network_of};

/// Network derived from the attempt's IP, not the stored column:
/// a stale or app-forged `network` value must not decide
/// familiarity or stuffing scope. Falls back to the stored
/// column only when the IP does not parse.
fn attempt_network(attempt: &LoginAttempt) -> String {
    match attempt.ip.parse::<std::net::IpAddr>() {
        Ok(ip) => network_of(&canonical_ip(ip)),
        Err(_) => attempt.network.clone(),
    }
}

/// What a check sees: the attempt being scored, the user's history
/// (successful and failed, oldest first), the store for windowed
/// counts, and the reputation the monitor already looked up.
pub struct CheckContext<'a> {
    /// The login being assessed.
    pub attempt: &'a LoginAttempt,
    /// The user's earlier attempts, oldest first. Only successful,
    /// unblocked logins establish familiarity; failed and blocked
    /// ones never do.
    pub history: &'a [LoginAttempt],
    /// The attempt store, for windowed counts (failures, stuffing).
    pub store: &'a dyn AttemptStore,
    /// Now, as Unix seconds.
    pub now_unix: i64,
    /// Reputation for the attempt's IP, when the monitor looked one
    /// up. `None` means no backend, or the backend did not know it.
    pub reputation: Option<Reputation>,
}

impl<'a> CheckContext<'a> {
    /// Successful, unblocked history: the only logins that establish
    /// familiarity.
    pub fn known_history(&self) -> Vec<&LoginAttempt> {
        self.history
            .iter()
            .filter(|attempt| attempt.success && !attempt.blocked)
            .collect()
    }

    /// Whether any successful, unblocked history exists at all. The
    /// first login is the baseline, so familiarity checks stay quiet
    /// until there is something to compare against.
    pub fn has_known_history(&self) -> bool {
        self.history
            .iter()
            .any(|attempt| attempt.success && !attempt.blocked)
    }
}

/// One check. `evaluate` returns the reason when the login flags,
/// `None` when it passes. Checks are async so a custom check may do
/// I/O of its own; the built-ins are pure over the context.
///
/// Use `Check::from_fn` for a custom check that needs no I/O: it
/// wraps a plain closure.
pub trait Check: Send + Sync {
    /// Stable name, used in reasons and in the stored attempt.
    fn name(&self) -> &'static str;
    /// Points added when the check flags.
    fn score(&self) -> u32;
    /// Whether the check needs an IP reputation lookup. The monitor
    /// only calls the reputation backend when a configured check says
    /// so; the default is false.
    fn needs_reputation(&self) -> bool {
        false
    }
    /// Evaluate the login. `None` means it passes.
    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>>;
}

/// A check built from a plain closure, for custom checks without I/O.
type CheckFn = dyn Fn(&CheckContext<'_>) -> Option<Reason> + Send + Sync;

pub struct FnCheck {
    name: &'static str,
    score: u32,
    check: Box<CheckFn>,
}

impl FnCheck {
    pub fn new(
        name: &'static str,
        score: u32,
        check: impl Fn(&CheckContext<'_>) -> Option<Reason> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            score,
            check: Box::new(check),
        }
    }
}

impl Check for FnCheck {
    fn name(&self) -> &'static str {
        self.name
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let reason = (self.check)(ctx);
        Box::pin(async move { reason })
    }
}

/// The `Check` trait's closure helper.
pub trait CheckExt {
    /// Build a check from a name, a score, and a closure.
    fn from_fn(
        name: &'static str,
        score: u32,
        check: impl Fn(&CheckContext<'_>) -> Option<Reason> + Send + Sync + 'static,
    ) -> FnCheck;
}

impl CheckExt for dyn Check {
    fn from_fn(
        name: &'static str,
        score: u32,
        check: impl Fn(&CheckContext<'_>) -> Option<Reason> + Send + Sync + 'static,
    ) -> FnCheck {
        FnCheck::new(name, score, check)
    }
}

fn flag(name: &'static str, score: u32, detail: String) -> Option<Reason> {
    // Details land in stored reasons, events, mail, and logs: strip
    // controls/bidi overrides and bound them at the source.
    Some(Reason::new(
        name,
        score,
        crate::attempt::sanitize_text(&detail, 300),
    ))
}

/// A device the user has never logged in from. A recognized device
/// cookie counts as a known device even when the user agent changed.
#[derive(Clone, Debug)]
pub struct NewDeviceCheck {
    pub score: u32,
}

impl NewDeviceCheck {
    pub fn new() -> Self {
        Self { score: 25 }
    }

    /// Change the points this check adds.
    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }
}

impl Default for NewDeviceCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for NewDeviceCheck {
    fn name(&self) -> &'static str {
        "new_device"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        Box::pin(async move {
            if !ctx.has_known_history() {
                return None;
            }
            if ctx.attempt.device_cookie {
                return None;
            }
            let known = ctx
                .known_history()
                .iter()
                .any(|attempt| attempt.device == ctx.attempt.device);
            if known {
                None
            } else {
                flag(
                    "new_device",
                    score,
                    format!("new device: {}", ctx.attempt.device),
                )
            }
        })
    }
}

/// An address on a network (/24 IPv4, /64 IPv6) the user has
/// never logged in from. Network-level, so IPv6 privacy-address
/// rotation inside one /64 does not flag every login as new.
#[derive(Clone, Debug)]
pub struct NewIpCheck {
    pub score: u32,
}

impl NewIpCheck {
    pub fn new() -> Self {
        Self { score: 10 }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }
}

impl Default for NewIpCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for NewIpCheck {
    fn name(&self) -> &'static str {
        "new_ip"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        Box::pin(async move {
            if !ctx.has_known_history() {
                return None;
            }
            let known = ctx
                .known_history()
                .iter()
                .any(|attempt| attempt_network(attempt) == attempt_network(ctx.attempt));
            if known {
                None
            } else {
                flag(
                    "new_ip",
                    score,
                    format!("new IP address: {}", ctx.attempt.ip),
                )
            }
        })
    }
}

/// A country the user has never logged in from. Unknown location is
/// not a signal: when the locator could not place this login, or no
/// earlier login has a known country, the check passes.
#[derive(Clone, Debug)]
pub struct NewCountryCheck {
    pub score: u32,
}

impl NewCountryCheck {
    pub fn new() -> Self {
        Self { score: 30 }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }
}

impl Default for NewCountryCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for NewCountryCheck {
    fn name(&self) -> &'static str {
        "new_country"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        Box::pin(async move {
            let country = ctx.attempt.country_code.as_deref()?.to_ascii_uppercase();
            let known_countries: Vec<String> = ctx
                .known_history()
                .iter()
                .filter_map(|attempt| attempt.country_code.as_deref())
                .map(str::to_ascii_uppercase)
                .collect();
            if known_countries.is_empty() {
                return None;
            }
            if known_countries.contains(&country) {
                None
            } else {
                flag("new_country", score, format!("new country: {country}"))
            }
        })
    }
}

/// Impossible travel: the login implies moving faster than
/// `max_speed_kmh` over more than `min_distance_km`, measured from
/// the latest known coordinates. Short hops are ignored, and a
/// non-positive time gap (same second, clock skew) cannot produce a
/// speed, so it passes.
#[derive(Clone, Debug)]
pub struct ImpossibleTravelCheck {
    pub score: u32,
    pub max_speed_kmh: u32,
    pub min_distance_km: u32,
}

impl ImpossibleTravelCheck {
    pub fn new() -> Self {
        Self {
            score: 60,
            max_speed_kmh: 900,
            min_distance_km: 300,
        }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }

    /// Flag above this speed, in km/h.
    pub fn max_speed_kmh(mut self, max_speed_kmh: u32) -> Self {
        self.max_speed_kmh = max_speed_kmh;
        self
    }

    /// Ignore trips shorter than this, in km.
    pub fn min_distance_km(mut self, min_distance_km: u32) -> Self {
        self.min_distance_km = min_distance_km;
        self
    }
}

impl Default for ImpossibleTravelCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for ImpossibleTravelCheck {
    fn name(&self) -> &'static str {
        "impossible_travel"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        let max_speed_kmh = self.max_speed_kmh;
        let min_distance_km = self.min_distance_km;
        Box::pin(async move {
            let known = ctx.known_history();
            let last = known
                .iter()
                .rev()
                .find(|attempt| attempt.latitude.is_some() && attempt.longitude.is_some())?;
            let (from_lat, from_lon) = match (last.latitude, last.longitude) {
                (Some(lat), Some(lon)) => (lat, lon),
                _ => return None,
            };
            let (to_lat, to_lon) = match (ctx.attempt.latitude, ctx.attempt.longitude) {
                (Some(lat), Some(lon)) => (lat, lon),
                _ => return None,
            };
            let gap_seconds = ctx.attempt.observed_at.saturating_sub(last.observed_at);
            if gap_seconds <= 0 {
                // Same second (or clock skew): no speed can be
                // computed, and other checks still score the login.
                return None;
            }
            let distance_km = haversine_km((from_lat, from_lon), (to_lat, to_lon));
            if distance_km < f64::from(min_distance_km) {
                return None;
            }
            let speed_kmh = distance_km / (gap_seconds as f64 / 3600.0);
            if speed_kmh > f64::from(max_speed_kmh) {
                flag(
                    "impossible_travel",
                    score,
                    format!(
                        "impossible travel: {distance_km:.0} km in {} minutes ({speed_kmh:.0} km/h)",
                        gap_seconds / 60
                    ),
                )
            } else {
                None
            }
        })
    }
}

/// Great-circle distance in km between two points (haversine).
pub fn haversine_km(from: (f64, f64), to: (f64, f64)) -> f64 {
    const EARTH_RADIUS_KM: f64 = 6371.0;
    let valid = |(lat, lon): (f64, f64)| {
        lat.is_finite()
            && lon.is_finite()
            && (-90.0..=90.0).contains(&lat)
            && (-180.0..=180.0).contains(&lon)
    };
    if !valid(from) || !valid(to) {
        return 0.0;
    }
    let (lat1, lon1) = (from.0.to_radians(), from.1.to_radians());
    let (lat2, lon2) = (to.0.to_radians(), to.1.to_radians());
    let dlat = lat2 - lat1;
    let dlon = lon2 - lon1;
    let a = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    // Clamp: floating-point error near antipodes can push `a` past 1,
    // and NaN coordinates must not produce a NaN distance that every
    // comparison then waves through.
    if !a.is_finite() {
        return 0.0;
    }
    2.0 * EARTH_RADIUS_KM * a.clamp(0.0, 1.0).sqrt().asin()
}

/// A success after many recent failures on the account or identifier.
#[derive(Clone, Debug)]
pub struct FailedAttemptsCheck {
    pub score: u32,
    pub threshold: u32,
    pub window_minutes: u32,
}

impl FailedAttemptsCheck {
    pub fn new() -> Self {
        Self {
            score: 30,
            threshold: 5,
            window_minutes: 15,
        }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }

    pub fn threshold(mut self, threshold: u32) -> Self {
        self.threshold = threshold;
        self
    }

    pub fn window_minutes(mut self, window_minutes: u32) -> Self {
        self.window_minutes = window_minutes.max(1);
        self
    }
}

impl Default for FailedAttemptsCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for FailedAttemptsCheck {
    fn name(&self) -> &'static str {
        "failed_attempts"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        let threshold = self.threshold;
        let window = i64::from(self.window_minutes) * 60;
        Box::pin(async move {
            let since = ctx.now_unix.saturating_sub(window);
            let count = ctx
                .store
                .failed_count(
                    ctx.attempt.user_id.as_deref(),
                    &ctx.attempt.identifier,
                    since,
                )
                .await
                .ok()?;
            if u64::from(threshold.max(1)) <= count {
                flag(
                    "failed_attempts",
                    score,
                    format!(
                        "{count} failed login attempts in the last {} minutes",
                        window / 60
                    ),
                )
            } else {
                None
            }
        })
    }
}

/// A success from an IP that failed on many different accounts:
/// credential stuffing.
#[derive(Clone, Debug)]
pub struct CredentialStuffingCheck {
    pub score: u32,
    pub threshold: u32,
    pub window_minutes: u32,
}

impl CredentialStuffingCheck {
    pub fn new() -> Self {
        Self {
            score: 40,
            threshold: 5,
            window_minutes: 60,
        }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }

    pub fn threshold(mut self, threshold: u32) -> Self {
        self.threshold = threshold;
        self
    }

    pub fn window_minutes(mut self, window_minutes: u32) -> Self {
        self.window_minutes = window_minutes.max(1);
        self
    }
}

impl Default for CredentialStuffingCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for CredentialStuffingCheck {
    fn name(&self) -> &'static str {
        "credential_stuffing"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        let threshold = self.threshold;
        let window = i64::from(self.window_minutes) * 60;
        Box::pin(async move {
            let since = ctx.now_unix.saturating_sub(window);
            // Exact IP and whole network: rotating host bits
            // inside a /64 (or a /24) must not keep every source
            // under the threshold.
            let from_ip = ctx
                .store
                .distinct_failed_identifiers_from_ip(&ctx.attempt.ip, since)
                .await
                .ok()?;
            let from_network = ctx
                .store
                .distinct_failed_identifiers_from_network(&attempt_network(ctx.attempt), since)
                .await
                .ok()?;
            let distinct = from_ip.max(from_network);
            if u64::from(threshold.max(1)) <= distinct {
                flag(
                    "credential_stuffing",
                    score,
                    format!(
                        "{distinct} different accounts failed from this network in the last {} minutes",
                        window / 60
                    ),
                )
            } else {
                None
            }
        })
    }
}

/// User agents that belong to automation, not people: missing entirely,
/// or matching a known automation client. The list is deliberately
/// short and specific; a real browser never contains these tokens.
pub const AUTOMATION_TOKENS: &[&str] = &[
    "curl",
    "wget",
    "python-requests",
    "python-urllib",
    "go-http-client",
    "headlesschrome",
    "headless",
    "phantomjs",
    "scrapy",
    "postmanruntime",
    "httpclient",
    "libwww-perl",
    "java/",
    "okhttp",
    "axios",
    "selenium",
    "puppeteer",
    "playwright",
];

/// A missing user agent, or one from a known automation client.
#[derive(Clone, Debug)]
pub struct SuspiciousUserAgentCheck {
    pub score: u32,
}

impl SuspiciousUserAgentCheck {
    pub fn new() -> Self {
        Self { score: 20 }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }
}

impl Default for SuspiciousUserAgentCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for SuspiciousUserAgentCheck {
    fn name(&self) -> &'static str {
        "suspicious_user_agent"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        Box::pin(async move {
            let ua = ctx.attempt.user_agent.trim();
            if ua.is_empty() {
                return flag(
                    "suspicious_user_agent",
                    score,
                    "missing user agent".to_string(),
                );
            }
            let lower = ua.to_ascii_lowercase();
            if AUTOMATION_TOKENS.iter().any(|token| lower.contains(token)) {
                return flag(
                    "suspicious_user_agent",
                    score,
                    format!(
                        "automation user agent: {}",
                        crate::attempt::sanitize_text(ua, 120)
                    ),
                );
            }
            None
        })
    }
}

/// Logins from two different countries within the window, even when
/// both countries are already known. Opt-in: not in the default policy.
#[derive(Clone, Debug)]
pub struct MultipleCountriesCheck {
    pub score: u32,
    pub window_minutes: u32,
}

impl MultipleCountriesCheck {
    pub fn new() -> Self {
        Self {
            score: 40,
            window_minutes: 60,
        }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }

    pub fn window_minutes(mut self, window_minutes: u32) -> Self {
        self.window_minutes = window_minutes.max(1);
        self
    }
}

impl Default for MultipleCountriesCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for MultipleCountriesCheck {
    fn name(&self) -> &'static str {
        "multiple_countries"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        let window = i64::from(self.window_minutes) * 60;
        Box::pin(async move {
            let country = ctx.attempt.country_code.as_deref()?.to_ascii_uppercase();
            let since = ctx.attempt.observed_at.saturating_sub(window);
            let other = ctx.known_history().iter().any(|attempt| {
                attempt.observed_at >= since
                    && attempt
                        .country_code
                        .as_deref()
                        .is_some_and(|known| !known.eq_ignore_ascii_case(&country))
            });
            if other {
                flag(
                    "multiple_countries",
                    score,
                    format!("logins from two countries within {} minutes", window / 60),
                )
            } else {
                None
            }
        })
    }
}

/// A login at an hour far from the user's usual hours. The usual hours
/// come from prior successful, unblocked logins (at least
/// `min_history` of them), compared in the configured UTC offset so
/// the distance wraps correctly across midnight. Opt-in: not in the
/// default policy.
#[derive(Clone, Debug)]
pub struct UnusualTimeCheck {
    pub score: u32,
    pub min_history: usize,
    pub tolerance_hours: i64,
    pub utc_offset_hours: i32,
}

impl UnusualTimeCheck {
    pub fn new() -> Self {
        Self {
            score: 20,
            min_history: 10,
            tolerance_hours: 3,
            utc_offset_hours: 0,
        }
    }

    /// Build from the package config, so the check uses the
    /// `SUSPICIOUS_LOGIN_UNUSUAL_TIME_UTC_OFFSET_HOURS` value instead
    /// of UTC. (The config field is read here, not by the policy:
    /// this check is opt-in, so the application builds it.)
    pub fn from_config(config: &crate::config::SuspiciousLoginConfig) -> Self {
        Self::new().utc_offset_hours(config.unusual_time_utc_offset_hours)
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }

    pub fn min_history(mut self, min_history: usize) -> Self {
        self.min_history = min_history;
        self
    }

    pub fn tolerance_hours(mut self, tolerance_hours: i64) -> Self {
        self.tolerance_hours = tolerance_hours;
        self
    }

    pub fn utc_offset_hours(mut self, utc_offset_hours: i32) -> Self {
        self.utc_offset_hours = utc_offset_hours;
        self
    }
}

impl Default for UnusualTimeCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for UnusualTimeCheck {
    fn name(&self) -> &'static str {
        "unusual_time"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        let min_history = self.min_history;
        let tolerance = self.tolerance_hours;
        let offset = i64::from(self.utc_offset_hours) * 3600;
        Box::pin(async move {
            let known = ctx.known_history();
            if known.len() < min_history.max(1) {
                return None;
            }
            let tolerance = tolerance.max(0);
            // Hours are 0-23 in the configured offset; cap the sample
            // at the most recent 100.
            let hours: Vec<i64> = known
                .iter()
                .rev()
                .take(100)
                .map(|attempt| {
                    attempt
                        .observed_at
                        .saturating_add(offset)
                        .rem_euclid(86_400)
                        / 3600
                })
                .collect();
            let current = ctx
                .attempt
                .observed_at
                .saturating_add(offset)
                .rem_euclid(86_400)
                / 3600;
            let closest = hours
                .iter()
                .map(|hour| {
                    let diff = (current - hour).abs();
                    diff.min(24 - diff)
                })
                .min()
                .unwrap_or(0);
            if closest > tolerance {
                flag(
                    "unusual_time",
                    score,
                    format!("login at an unusual hour ({current:02}:00 local)"),
                )
            } else {
                None
            }
        })
    }
}

/// Only these countries may log in, or these countries may not, or
/// both. Blocking takes precedence over allowing. Unknown location
/// never triggers: without a country there is nothing to allow or
/// block. Opt-in: not in the default policy.
#[derive(Clone, Debug, Default)]
pub struct CountryCheck {
    pub score: u32,
    pub allowed: Vec<String>,
    pub blocked: Vec<String>,
}

impl CountryCheck {
    pub fn new() -> Self {
        Self {
            score: 60,
            allowed: Vec::new(),
            blocked: Vec::new(),
        }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }

    /// Only these countries (ISO codes, case-insensitive) may log in.
    pub fn only_allow(mut self, countries: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed = countries
            .into_iter()
            .map(|code| code.into().trim().to_ascii_uppercase())
            .collect();
        self
    }

    /// These countries (ISO codes, case-insensitive) may not log in.
    pub fn block(mut self, countries: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.blocked = countries
            .into_iter()
            .map(|code| code.into().trim().to_ascii_uppercase())
            .collect();
        self
    }
}

impl Check for CountryCheck {
    fn name(&self) -> &'static str {
        "country"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        let allowed = self.allowed.clone();
        let blocked = self.blocked.clone();
        Box::pin(async move {
            let country = ctx.attempt.country_code.as_deref()?;
            let country = country.to_ascii_uppercase();
            if blocked.iter().any(|code| code == &country) {
                return flag(
                    "country",
                    score,
                    format!("login from a blocked country: {country}"),
                );
            }
            if !allowed.is_empty() && !allowed.iter().any(|code| code == &country) {
                return flag(
                    "country",
                    score,
                    format!("login from a country outside the allowed list: {country}"),
                );
            }
            None
        })
    }
}

/// IP reputation: Tor exits, and abuse-confidence at or above the
/// configured threshold. Needs a `ReputationLookup` wired into the
/// monitor; with the null lookup the check never fires. Opt-in: not
/// in the default policy.
#[derive(Clone, Debug)]
pub struct IpReputationCheck {
    pub score: u32,
    pub flag_tor: bool,
    pub abuse_threshold: Option<u8>,
}

impl IpReputationCheck {
    pub fn new() -> Self {
        Self {
            score: 40,
            flag_tor: true,
            abuse_threshold: None,
        }
    }

    pub fn score(mut self, score: u32) -> Self {
        self.score = score;
        self
    }

    pub fn flag_tor(mut self, flag_tor: bool) -> Self {
        self.flag_tor = flag_tor;
        self
    }

    /// Flag when the abuse confidence is at or above this (0-100).
    pub fn abuse_threshold(mut self, threshold: u8) -> Self {
        self.abuse_threshold = Some(threshold);
        self
    }
}

impl Default for IpReputationCheck {
    fn default() -> Self {
        Self::new()
    }
}

impl Check for IpReputationCheck {
    fn name(&self) -> &'static str {
        "ip_reputation"
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn needs_reputation(&self) -> bool {
        true
    }

    fn evaluate<'a>(
        &'a self,
        ctx: &'a CheckContext<'a>,
    ) -> Pin<Box<dyn Future<Output = Option<Reason>> + Send + 'a>> {
        let score = self.score;
        let flag_tor = self.flag_tor;
        let threshold = self.abuse_threshold;
        Box::pin(async move {
            let reputation = ctx.reputation.as_ref()?;
            if flag_tor && reputation.tor {
                return flag(
                    "ip_reputation",
                    score,
                    "login from a Tor exit node".to_string(),
                );
            }
            if let (Some(threshold), Some(confidence)) = (threshold, reputation.abuse_confidence) {
                if confidence >= threshold {
                    return flag(
                        "ip_reputation",
                        score,
                        format!("IP abuse confidence is {confidence}%"),
                    );
                }
            }
            None
        })
    }
}

/// The location of a login, for checks that need coordinates.
pub fn location_of(attempt: &LoginAttempt) -> Option<Location> {
    match (attempt.latitude, attempt.longitude) {
        (Some(latitude), Some(longitude)) => Some(Location {
            country_code: attempt.country_code.clone(),
            city: attempt.city.clone(),
            latitude: Some(latitude),
            longitude: Some(longitude),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attempt::{minimal_attempt_with, unix_seconds};
    use crate::store::InMemoryAttemptStore;
    use std::time::SystemTime;

    fn store() -> InMemoryAttemptStore {
        InMemoryAttemptStore::new()
    }

    fn check_ctx<'a>(
        attempt: &'a LoginAttempt,
        history: &'a [LoginAttempt],
        store: &'a dyn AttemptStore,
        now_unix: i64,
    ) -> CheckContext<'a> {
        CheckContext {
            attempt,
            history,
            store,
            now_unix,
            reputation: None,
        }
    }

    fn ctx_with_reputation<'a>(
        attempt: &'a LoginAttempt,
        history: &'a [LoginAttempt],
        store: &'a dyn AttemptStore,
        now_unix: i64,
        reputation: Option<Reputation>,
    ) -> CheckContext<'a> {
        CheckContext {
            attempt,
            history,
            store,
            now_unix,
            reputation,
        }
    }

    fn now_unix() -> i64 {
        unix_seconds(SystemTime::now())
    }

    /// A known login an hour ago from Antwerp, Chrome on macOS.
    fn known_antwerp() -> LoginAttempt {
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        attempt.country_code = Some("BE".to_string());
        attempt.city = Some("Antwerp".to_string());
        attempt.latitude = Some(51.2194);
        attempt.longitude = Some(4.4025);
        attempt.observed_at = now_unix() - 3600;
        attempt
    }

    #[tokio::test]
    async fn first_login_is_the_baseline_for_familiarity_checks() {
        let store = store();
        let attempt = minimal_attempt_with("user-1", "Firefox on Windows", "198.51.100.7");
        let history: Vec<LoginAttempt> = vec![];
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(NewDeviceCheck::new().evaluate(&ctx).await.is_none());
        assert!(NewIpCheck::new().evaluate(&ctx).await.is_none());
        assert!(NewCountryCheck::new().evaluate(&ctx).await.is_none());
    }

    #[tokio::test]
    async fn new_device_and_ip_flag_but_known_passes() {
        let store = store();
        let history = vec![known_antwerp()];
        let mut attempt = minimal_attempt_with("user-1", "Firefox on Windows", "198.51.100.7");
        attempt.country_code = Some("BE".to_string());
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        let device = NewDeviceCheck::new().evaluate(&ctx).await.unwrap();
        assert_eq!(device.score, 25);
        assert!(device.detail.contains("Firefox"));
        assert!(NewIpCheck::new().evaluate(&ctx).await.is_some());
        // Same device and IP again: both pass.
        attempt.device = "Chrome on macOS".to_string();
        attempt.ip = "203.0.113.10".to_string();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(NewDeviceCheck::new().evaluate(&ctx).await.is_none());
        assert!(NewIpCheck::new().evaluate(&ctx).await.is_none());
    }

    #[tokio::test]
    async fn device_cookie_marks_a_changed_user_agent_known() {
        let store = store();
        let history = vec![known_antwerp()];
        let mut attempt = minimal_attempt_with("user-1", "Firefox on Windows", "203.0.113.10");
        attempt.device_cookie = true;
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(NewDeviceCheck::new().evaluate(&ctx).await.is_none());
        // The cookie does not excuse a new IP.
        attempt.ip = "198.51.100.7".to_string();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(NewIpCheck::new().evaluate(&ctx).await.is_some());
    }

    #[tokio::test]
    async fn failed_and_blocked_history_never_establishes_familiarity() {
        let store = store();
        let mut failed = known_antwerp();
        failed.success = false;
        let mut blocked = known_antwerp();
        blocked.blocked = true;
        let history = vec![failed, blocked];
        let attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(NewDeviceCheck::new().evaluate(&ctx).await.is_none());
        assert!(NewIpCheck::new().evaluate(&ctx).await.is_none());
    }

    #[tokio::test]
    async fn new_country_needs_known_countries_and_a_known_location() {
        let store = store();
        let history = vec![known_antwerp()];
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        attempt.country_code = Some("US".to_string());
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        let reason = NewCountryCheck::new().evaluate(&ctx).await.unwrap();
        assert_eq!(reason.score, 30);
        assert!(reason.detail.contains("US"));
        // Same country passes; unknown location passes.
        attempt.country_code = Some("BE".to_string());
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(NewCountryCheck::new().evaluate(&ctx).await.is_none());
        attempt.country_code = None;
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(NewCountryCheck::new().evaluate(&ctx).await.is_none());
        // No known countries in history: passes.
        let mut no_country = known_antwerp();
        no_country.country_code = None;
        let history = vec![no_country];
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        attempt.country_code = Some("US".to_string());
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(NewCountryCheck::new().evaluate(&ctx).await.is_none());
    }

    #[tokio::test]
    async fn impossible_travel_flags_antwerp_to_new_york_in_an_hour() {
        let store = store();
        let history = vec![known_antwerp()];
        // New York, one hour after Antwerp: ~5900 km at ~5900 km/h.
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "198.51.100.7");
        attempt.latitude = Some(40.7128);
        attempt.longitude = Some(-74.0060);
        attempt.observed_at = now_unix();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        let reason = ImpossibleTravelCheck::new().evaluate(&ctx).await.unwrap();
        assert_eq!(reason.score, 60);
        assert!(reason.detail.contains("impossible travel"));
        // Same trip spread over 24 hours is a normal flight.
        attempt.observed_at = now_unix() + 23 * 3600;
        let ctx = check_ctx(&attempt, &history, &store, now_unix() + 23 * 3600);
        assert!(ImpossibleTravelCheck::new().evaluate(&ctx).await.is_none());
    }

    #[tokio::test]
    async fn impossible_travel_ignores_short_hops_and_zero_time_gaps() {
        let store = store();
        let history = vec![known_antwerp()];
        // Brussels is ~45 km from Antwerp: below the 300 km floor.
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "198.51.100.7");
        attempt.latitude = Some(50.8503);
        attempt.longitude = Some(4.3517);
        attempt.observed_at = now_unix();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(ImpossibleTravelCheck::new().evaluate(&ctx).await.is_none());
        // Same second as the last login: no speed can be computed.
        attempt.latitude = Some(40.7128);
        attempt.longitude = Some(-74.0060);
        attempt.observed_at = history[0].observed_at;
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(ImpossibleTravelCheck::new().evaluate(&ctx).await.is_none());
        // No coordinates anywhere: passes.
        let mut no_coords = known_antwerp();
        no_coords.latitude = None;
        no_coords.longitude = None;
        let history = vec![no_coords];
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(ImpossibleTravelCheck::new().evaluate(&ctx).await.is_none());
    }

    #[test]
    fn haversine_matches_known_distances() {
        // Antwerp to New York is about 5,900 km; Antwerp to Brussels
        // is about 45 km.
        let antwerp_new_york = haversine_km((51.2194, 4.4025), (40.7128, -74.0060));
        assert!((5800.0..6000.0).contains(&antwerp_new_york));
        let antwerp_brussels = haversine_km((51.2194, 4.4025), (50.8503, 4.3517));
        assert!((40.0..50.0).contains(&antwerp_brussels));
        assert!(haversine_km((51.2194, 4.4025), (51.2194, 4.4025)) < 0.001);
    }

    #[tokio::test]
    async fn failed_attempts_check_uses_the_window() {
        let store = store();
        let history = vec![known_antwerp()];
        let attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(FailedAttemptsCheck::new().evaluate(&ctx).await.is_none());
        // Four failures: below the threshold of five.
        for _ in 0..4 {
            record_login(&store, Some("user-1"), "user@example.com", false).await;
        }
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(FailedAttemptsCheck::new().evaluate(&ctx).await.is_none());
        // The fifth failure trips it.
        record_login(&store, Some("user-1"), "user@example.com", false).await;
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        let reason = FailedAttemptsCheck::new().evaluate(&ctx).await.unwrap();
        assert_eq!(reason.score, 30);
    }

    async fn record_login(
        store: &InMemoryAttemptStore,
        user_id: Option<&str>,
        identifier: &str,
        success: bool,
    ) {
        store
            .record(crate::attempt::NewAttempt {
                user_id: user_id.map(str::to_string),
                identifier: identifier.to_string(),
                email: None,
                ip: "203.0.113.10".to_string(),
                user_agent: "Test".to_string(),
                device: "Chrome on macOS".to_string(),
                network: "203.0.113.0/24".to_string(),
                country_code: None,
                city: None,
                latitude: None,
                longitude: None,
                success,
                blocked: false,
                device_cookie: false,
                risk_score: None,
                reasons: None,
                properties: None,
                observed_at: SystemTime::now(),
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn credential_stuffing_counts_distinct_identifiers() {
        let store = store();
        let history = vec![known_antwerp()];
        let attempt = minimal_attempt_with("user-1", "Chrome on macOS", "198.51.100.7");
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(CredentialStuffingCheck::new()
            .evaluate(&ctx)
            .await
            .is_none());
        // Five failures for the SAME identifier do not trip stuffing.
        for _ in 0..5 {
            record_failed(&store, "victim@example.com", "198.51.100.7").await;
        }
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(CredentialStuffingCheck::new()
            .evaluate(&ctx)
            .await
            .is_none());
        // Five failures for DIFFERENT identifiers from the same IP do.
        for i in 0..4 {
            record_failed(&store, &format!("user{i}@example.com"), "198.51.100.7").await;
        }
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        let reason = CredentialStuffingCheck::new().evaluate(&ctx).await.unwrap();
        assert_eq!(reason.score, 40);
    }

    async fn record_failed(store: &InMemoryAttemptStore, identifier: &str, ip: &str) {
        store
            .record(crate::attempt::NewAttempt {
                user_id: None,
                identifier: identifier.to_string(),
                email: None,
                ip: ip.to_string(),
                user_agent: "Test".to_string(),
                device: "Unknown browser on Unknown OS".to_string(),
                network: "198.51.100.0/24".to_string(),
                country_code: None,
                city: None,
                latitude: None,
                longitude: None,
                success: false,
                blocked: false,
                device_cookie: false,
                risk_score: None,
                reasons: None,
                properties: None,
                observed_at: SystemTime::now(),
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn suspicious_user_agent_flags_missing_and_automation() {
        let store = store();
        let history = vec![known_antwerp()];
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        attempt.user_agent = String::new();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(SuspiciousUserAgentCheck::new()
            .evaluate(&ctx)
            .await
            .is_some());
        attempt.user_agent = "curl/8.5.0".to_string();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(SuspiciousUserAgentCheck::new()
            .evaluate(&ctx)
            .await
            .is_some());
        attempt.user_agent =
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 HeadlessChrome/120.0 Safari/537.36"
                .to_string();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(SuspiciousUserAgentCheck::new()
            .evaluate(&ctx)
            .await
            .is_some());
        attempt.user_agent = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36".to_string();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(SuspiciousUserAgentCheck::new()
            .evaluate(&ctx)
            .await
            .is_none());
    }

    #[tokio::test]
    async fn multiple_countries_flags_a_second_country_within_the_hour() {
        let store = store();
        // The Antwerp login was 61 minutes ago: outside the 60-minute
        // window (windows are inclusive), so no flag.
        let mut old = known_antwerp();
        old.observed_at = now_unix() - 3660;
        let history = vec![old];
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "198.51.100.7");
        attempt.country_code = Some("US".to_string());
        attempt.observed_at = now_unix();
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(MultipleCountriesCheck::new().evaluate(&ctx).await.is_none());
        // Ten minutes ago: inside the window, flag.
        let mut recent = known_antwerp();
        recent.observed_at = now_unix() - 600;
        let history = vec![recent];
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(MultipleCountriesCheck::new().evaluate(&ctx).await.is_some());
        // Same country twice: no flag.
        attempt.country_code = Some("BE".to_string());
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(MultipleCountriesCheck::new().evaluate(&ctx).await.is_none());
    }

    #[tokio::test]
    async fn unusual_time_flags_hours_far_from_the_users_usual_hours() {
        let store = store();
        // Ten logins at 09:00 UTC over the last ten days.
        let base = now_unix() - now_unix().rem_euclid(86_400) + 9 * 3600;
        let mut history = Vec::new();
        for day in 1..=10 {
            let mut login = known_antwerp();
            login.observed_at = base - i64::from(day) * 86_400;
            history.push(login);
        }
        history.sort_by_key(|attempt| attempt.observed_at);
        // 10:00 is within tolerance; 03:00 is not.
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        attempt.observed_at = base + 3600;
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(UnusualTimeCheck::new().evaluate(&ctx).await.is_none());
        attempt.observed_at = base - 6 * 3600;
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(UnusualTimeCheck::new().evaluate(&ctx).await.is_some());
        // Fewer than min_history logins: never flags.
        let short_history = history[..5].to_vec();
        let ctx = check_ctx(&attempt, &short_history, &store, now_unix());
        assert!(UnusualTimeCheck::new().evaluate(&ctx).await.is_none());
    }

    #[test]
    fn unusual_time_check_reads_its_offset_from_config() {
        let config = crate::config::SuspiciousLoginConfig {
            unusual_time_utc_offset_hours: 2,
            ..Default::default()
        };
        let check = UnusualTimeCheck::from_config(&config);
        assert_eq!(check.utc_offset_hours, 2);
        assert_eq!(UnusualTimeCheck::new().utc_offset_hours, 0);
    }

    #[tokio::test]
    async fn country_check_blocks_before_allowing_and_ignores_unknown() {
        let store = store();
        let history = vec![known_antwerp()];
        let check = CountryCheck::new().only_allow(["BE", "NL"]).block(["NL"]);
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        // NL is allowed AND blocked: blocking wins.
        attempt.country_code = Some("NL".to_string());
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        let reason = check.evaluate(&ctx).await.unwrap();
        assert!(reason.detail.contains("blocked"));
        // US is neither allowed nor blocked: not allowed, flags.
        attempt.country_code = Some("us".to_string());
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(check.evaluate(&ctx).await.is_some());
        // BE is allowed: passes.
        attempt.country_code = Some("BE".to_string());
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(check.evaluate(&ctx).await.is_none());
        // Unknown location: passes.
        attempt.country_code = None;
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        assert!(check.evaluate(&ctx).await.is_none());
    }

    #[tokio::test]
    async fn ip_reputation_flags_tor_and_high_abuse_confidence() {
        let store = store();
        let history = vec![known_antwerp()];
        let attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        let check = IpReputationCheck::new().abuse_threshold(80);
        // No reputation at all: passes.
        let ctx = ctx_with_reputation(&attempt, &history, &store, now_unix(), None);
        assert!(check.evaluate(&ctx).await.is_none());
        // Tor: flags.
        let ctx = ctx_with_reputation(
            &attempt,
            &history,
            &store,
            now_unix(),
            Some(Reputation {
                tor: true,
                abuse_confidence: Some(10),
            }),
        );
        assert!(check.evaluate(&ctx).await.is_some());
        // High confidence without Tor: flags at the threshold.
        let ctx = ctx_with_reputation(
            &attempt,
            &history,
            &store,
            now_unix(),
            Some(Reputation {
                tor: false,
                abuse_confidence: Some(80),
            }),
        );
        assert!(check.evaluate(&ctx).await.is_some());
        // Below the threshold: passes.
        let ctx = ctx_with_reputation(
            &attempt,
            &history,
            &store,
            now_unix(),
            Some(Reputation {
                tor: false,
                abuse_confidence: Some(79),
            }),
        );
        assert!(check.evaluate(&ctx).await.is_none());
    }

    #[tokio::test]
    async fn custom_check_from_a_closure_runs() {
        let store = store();
        let history = vec![known_antwerp()];
        let attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        let ctx = check_ctx(&attempt, &history, &store, now_unix());
        let check = <dyn Check>::from_fn("always_flags", 5, |_| {
            Some(Reason::new("always_flags", 5, "test check"))
        });
        let reason = check.evaluate(&ctx).await.unwrap();
        assert_eq!(reason.name, "always_flags");
        assert_eq!(check.score(), 5);
    }
}
