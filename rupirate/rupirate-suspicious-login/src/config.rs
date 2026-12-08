use laravel::config::Section;

/// Configuration for the suspicious-login package.
///
/// Scores, thresholds, and windows match the upstream Rust port's
/// documented defaults. Every field has an env default, so an
/// application only sets what it wants to change.
#[derive(Clone, Section)]
pub struct SuspiciousLoginConfig {
    /// Dispatch a `SuspiciousLoginDetected` event on suspicious logins.
    /// (The monitor also sends mail when an address is known; see
    /// `SuspiciousLoginMail`.)
    #[env("SUSPICIOUS_LOGIN_NOTIFY", default = true)]
    pub notify_on_suspicious: bool,
    /// Maximum known logins remembered per user by the lightweight
    /// sync service (oldest are dropped).
    #[env("SUSPICIOUS_LOGIN_MAX_KNOWN", default = 10)]
    pub max_known_per_user: usize,
    /// Risk score at which a login counts as medium risk.
    #[env("SUSPICIOUS_LOGIN_MEDIUM_THRESHOLD", default = 40)]
    pub medium_threshold: u32,
    /// Risk score at which a login counts as high risk. Must stay
    /// above `medium_threshold`.
    #[env("SUSPICIOUS_LOGIN_HIGH_THRESHOLD", default = 70)]
    pub high_threshold: u32,
    /// Which policy the monitor uses: `default`, `monitor_only`
    /// (score and fire events, never notify or block), or `none`
    /// (record only, no scoring). Anything else falls back to
    /// `default`.
    #[env("SUSPICIOUS_LOGIN_PRESET", default = "default")]
    pub preset: String,
    /// Days of login attempts to keep. `prune` (and the
    /// `suspicious-login:prune` command) deletes older rows.
    #[env("SUSPICIOUS_LOGIN_PRUNE_AFTER_DAYS", default = 365)]
    pub prune_after_days: u32,
    /// Failed logins that flag a success: at least this many failures
    /// for the account or identifier within the window.
    #[env("SUSPICIOUS_LOGIN_FAILED_ATTEMPT_THRESHOLD", default = 5)]
    pub failed_attempt_threshold: u32,
    /// Window in minutes for the failed-attempts check.
    #[env("SUSPICIOUS_LOGIN_FAILED_ATTEMPT_WINDOW_MINUTES", default = 15)]
    pub failed_attempt_window_minutes: u32,
    /// Distinct rejected identifiers from one IP that flag credential
    /// stuffing, within the window.
    #[env("SUSPICIOUS_LOGIN_CREDENTIAL_STUFFING_THRESHOLD", default = 5)]
    pub credential_stuffing_threshold: u32,
    /// Window in minutes for the credential-stuffing check.
    #[env("SUSPICIOUS_LOGIN_CREDENTIAL_STUFFING_WINDOW_MINUTES", default = 60)]
    pub credential_stuffing_window_minutes: u32,
    /// Impossible travel: flag when the implied speed is above this
    /// (km/h) and the distance is above
    /// `impossible_travel_min_distance_km`.
    #[env("SUSPICIOUS_LOGIN_IMPOSSIBLE_TRAVEL_MAX_SPEED_KMH", default = 900)]
    pub impossible_travel_max_speed_kmh: u32,
    /// Impossible travel: ignore trips shorter than this (km).
    #[env("SUSPICIOUS_LOGIN_IMPOSSIBLE_TRAVEL_MIN_DISTANCE_KM", default = 300)]
    pub impossible_travel_min_distance_km: u32,
    /// Fixed UTC offset in hours applied when the unusual-time check
    /// compares login hours (0 is UTC). There is no IANA timezone
    /// database in this crate, so a fixed offset is the honest
    /// option; set it to the application's local offset.
    #[env("SUSPICIOUS_LOGIN_UNUSUAL_TIME_UTC_OFFSET_HOURS", default = 0)]
    pub unusual_time_utc_offset_hours: i32,
}
