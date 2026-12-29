//! The monitor: the full risk-scored path. It records every login
//! attempt, scores successes against the policy, fires the events,
//! and runs the actions.
//!
//! Call it from the login handler after the credentials check out, or
//! use the `attempt` / `login` helpers, which do the credential check
//! through the guard for you. A blocked login is logged out by the
//! helper; callers of `record_success` must check
//! `Assessment::blocked` and end the session themselves.

use std::sync::Arc;
use std::time::SystemTime;

use laravel::auth::{Auth, Authenticatable};
use laravel::hash::Password;
use laravel::http::Request;
use serde_json::Value;

use crate::attempt::{unix_seconds, LoginAttempt, NewAttempt, Reason};
use crate::checks::CheckContext;
use crate::config::SuspiciousLoginConfig;
use crate::device_cookie::DeviceCookie;
use crate::events::{LoginAttemptRecorded, SuspiciousLoginDetected};
use crate::location::{is_public_ip, Location, Locator, NullLocator};
use crate::policy::{Assessment, Policy, RiskLevel};
use crate::reputation::{NullReputationLookup, Reputation, ReputationLookup};
use crate::store::{AttemptStore, DatabaseAttemptStore, HISTORY_LIMIT};
use crate::suspicious_login::{parse_device, LoginContext};

/// Identifiers and addresses are bounded before storage, so a client
/// cannot bloat the attempts table with a megabyte-long login name.
pub const MAX_IDENTIFIER_CHARS: usize = 255;

/// Bound an identifier to `MAX_IDENTIFIER_CHARS` without collisions:
/// plain truncation made two identifiers differing only past the cap
/// identical, mixing their failed-attempt history (and, for user ids,
/// their whole history). Overlong values keep a readable prefix plus
/// a SHA-256 digest of the full value, so distinct inputs stay
/// distinct and the stored form stays within the cap.
pub fn bound_identifier(value: &str) -> String {
    if value.chars().count() <= MAX_IDENTIFIER_CHARS {
        return value.to_string();
    }
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(value.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let prefix: String = value.chars().take(MAX_IDENTIFIER_CHARS - 65).collect();
    format!("{prefix}#{hex}")
}

/// Bound a string to a character count, on a boundary.
pub fn bound_chars(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_string()
    } else {
        value.chars().take(max).collect()
    }
}

/// Options for one recorded login.
#[derive(Clone, Default)]
pub struct LoginOptions {
    /// The account id, when the login belongs to a known account.
    /// Failed logins for an unknown identifier leave this empty.
    pub user_id: Option<String>,
    /// The address warnings go to, when the caller knows it.
    pub email: Option<String>,
    /// Guard label, stored on the attempt for auditing.
    pub guard: Option<String>,
    /// Login identifier as typed (usually an email). Defaults to the
    /// user id for successes, and is required for failures.
    pub identifier: Option<String>,
    /// Extra JSON properties, stored on the attempt.
    pub properties: serde_json::Map<String, Value>,
}

impl LoginOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// The account id, when the login belongs to a known account.
    pub fn user_id(mut self, user_id: impl Into<String>) -> Self {
        self.user_id = Some(user_id.into());
        self
    }

    /// The address warnings go to.
    pub fn email(mut self, email: impl Into<String>) -> Self {
        self.email = Some(email.into());
        self
    }

    /// The address warnings go to, when there is one.
    pub fn maybe_email(mut self, email: Option<String>) -> Self {
        self.email = email;
        self
    }

    /// Guard label, stored on the attempt.
    pub fn guard(mut self, guard: impl Into<String>) -> Self {
        self.guard = Some(guard.into());
        self
    }

    /// Login identifier as typed.
    pub fn identifier(mut self, identifier: impl Into<String>) -> Self {
        self.identifier = Some(identifier.into());
        self
    }

    /// One extra JSON property, stored on the attempt.
    pub fn property(mut self, key: impl Into<String>, value: Value) -> Self {
        self.properties.insert(key.into(), value);
        self
    }
}

/// A user type the monitor can log in. The app's user implements this
/// in a few lines: the id as a string, and the warning address (or
/// `None` to skip warnings).
pub trait LoginUser: Authenticatable {
    /// The account id as a string (the same value attempts are stored
    /// under).
    fn suspicious_login_id(&self) -> String;
    /// The address warnings go to, or `None` to skip them.
    fn suspicious_login_email(&self) -> Option<String> {
        None
    }
}

/// A successful login through the `attempt` / `login` helpers: the
/// user, and what the assessment found.
pub struct LoginOutcome<U> {
    /// The logged-in user.
    pub user: U,
    /// The assessment of this login.
    pub assessment: Assessment,
}

/// The risk-scored suspicious-login monitor.
#[derive(Clone)]
pub struct SuspiciousLoginMonitor {
    store: Arc<dyn AttemptStore>,
    locator: Arc<dyn Locator>,
    reputation: Arc<dyn ReputationLookup>,
    policy: Policy,
    config: SuspiciousLoginConfig,
    device_cookie_key: Option<Vec<u8>>,
}

/// Normalize a login identifier for storage and matching: trimmed
/// and lowercased, always — not only when it looks like an email
/// address. Login names are matched case-insensitively by the
/// guard in practice, so failures typed as `ADMIN` or
/// `USER@example.com` must match the success recorded as `admin`
/// / `user@example.com` instead of evading the failed-attempts
/// and credential-stuffing checks by varying case.
pub fn normalize_identifier(identifier: &str) -> String {
    identifier.trim().to_ascii_lowercase()
}

/// Bound caller-supplied JSON properties: anything whose serialized
/// form exceeds 16 KiB is replaced by a marker, so one login cannot
/// bloat the attempts table.
fn bound_properties(properties: Option<Value>) -> Option<Value> {
    let properties = properties?;
    match serde_json::to_string(&properties) {
        Ok(text) if text.len() <= 16_384 => Some(properties),
        _ => Some(serde_json::json!({ "truncated": true })),
    }
}

impl SuspiciousLoginMonitor {
    /// Build from the package config: database store, null locator,
    /// null reputation lookup, and the policy the config names
    /// (`default`, `monitor_only`, or `none`).
    pub fn new(config: &SuspiciousLoginConfig) -> Self {
        Self {
            store: Arc::new(DatabaseAttemptStore::new()),
            locator: Arc::new(NullLocator),
            reputation: Arc::new(NullReputationLookup),
            policy: Policy::from_config(config),
            config: config.clone(),
            device_cookie_key: None,
        }
    }

    /// Build with an in-memory store (tests, or applications without
    /// a database). History is lost on restart.
    pub fn with_in_memory_store(config: &SuspiciousLoginConfig) -> Self {
        let mut monitor = Self::new(config);
        monitor.store = Arc::new(crate::store::InMemoryAttemptStore::new());
        monitor
    }

    /// Use a different attempt store.
    pub fn with_store(mut self, store: Arc<dyn AttemptStore>) -> Self {
        self.store = store;
        self
    }

    /// Use a different locator (ipinfo, MaxMind, a static table…).
    pub fn with_locator(mut self, locator: Arc<dyn Locator>) -> Self {
        self.locator = locator;
        self
    }

    /// Use a different reputation backend (Tor list, AbuseIPDB…).
    pub fn with_reputation(mut self, reputation: Arc<dyn ReputationLookup>) -> Self {
        self.reputation = reputation;
        self
    }

    /// Use a different policy.
    pub fn with_policy(mut self, policy: Policy) -> Self {
        self.policy = policy;
        self
    }

    /// Require HMAC-signed device cookies (see
    /// `device_cookie::issue_signed`). With a key set, unsigned or
    /// wrongly signed cookies count as no cookie, so the known-device
    /// excuse cannot be forged when cookie encryption is unavailable.
    pub fn with_device_cookie_key(mut self, key: impl Into<Vec<u8>>) -> Self {
        let key = key.into();
        assert!(
            key.len() >= 16,
            "device cookie key must be at least 16 bytes"
        );
        self.device_cookie_key = Some(key);
        self
    }

    /// The policy this monitor scores with.
    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// Record a successful login: resolve the location, assess it
    /// against the policy, persist it, fire the events, and run the
    /// actions for its risk level. Returns the assessment; check
    /// `blocked` and end the session yourself when it is set.
    pub async fn record_success(
        &self,
        user_id: &str,
        context: &LoginContext,
        options: LoginOptions,
    ) -> laravel::Result<Assessment> {
        let user_id_owned = bound_identifier(user_id);
        let user_id = user_id_owned.as_str();
        let identifier = bound_identifier(&normalize_identifier(
            options.identifier.as_deref().unwrap_or(user_id),
        ));
        let email = options
            .email
            .as_deref()
            .map(|email| email.trim().to_string())
            .filter(|email| {
                email.chars().count() <= MAX_IDENTIFIER_CHARS
                    && crate::attempt::is_valid_email(email)
            });
        let properties = if options.properties.is_empty() && options.guard.is_none() {
            None
        } else {
            let mut map = options.properties.clone();
            if let Some(guard) = &options.guard {
                map.insert("guard".to_string(), Value::String(bound_chars(guard, 64)));
            }
            bound_properties(Some(Value::Object(map)))
        };
        let device_cookie =
            context
                .device_cookie
                .as_deref()
                .is_some_and(|cookie| match &self.device_cookie_key {
                    Some(key) => DeviceCookie::recognize_signed(key, cookie, user_id).is_some(),
                    None => DeviceCookie::recognize(cookie, user_id).is_some(),
                });
        // A caller-built context can carry a future timestamp or an
        // unbounded user agent through the public fields; clamp both
        // before they poison history or storage.
        let observed_at = context.at.min(SystemTime::now());
        let user_agent = crate::suspicious_login::bound_user_agent(&context.user_agent);
        // A caller-built context may carry an IPv4-mapped IPv6
        // address; store and compare the canonical form.
        let ip = crate::suspicious_login::canonical_ip(context.ip);

        // The `none` policy records without lookups, scoring, or
        // actions, and leaves score and level unset.
        if !self.policy.assess {
            let stored = self
                .store
                .record(NewAttempt {
                    user_id: Some(user_id.to_string()),
                    identifier,
                    email,
                    ip: ip.to_string(),
                    user_agent: user_agent.clone(),
                    device: context.device(),
                    network: context.network(),
                    country_code: None,
                    city: None,
                    latitude: None,
                    longitude: None,
                    success: true,
                    blocked: false,
                    device_cookie,
                    risk_score: None,
                    reasons: None,
                    properties,
                    observed_at,
                })
                .await?;
            laravel::event::dispatch(LoginAttemptRecorded {
                attempt: stored.clone(),
            })
            .await?;
            let mut assessment = Assessment::unassessed();
            assessment.attempt_id = Some(stored.id);
            return Ok(assessment);
        }

        let location = self.resolve_location(context).await?;
        let reputation = self.resolve_reputation(context).await?;
        let history = self.store.history_for_user(user_id, HISTORY_LIMIT).await?;
        let now_unix = unix_seconds(SystemTime::now());
        let transient = LoginAttempt {
            id: 0,
            user_id: Some(user_id.to_string()),
            identifier: identifier.clone(),
            email: email.clone(),
            ip: ip.to_string(),
            user_agent: user_agent.clone(),
            device: context.device(),
            network: context.network(),
            country_code: location
                .as_ref()
                .and_then(|loc| loc.country_code.as_ref())
                .map(|code| bound_chars(&code.trim().to_ascii_uppercase(), 8)),
            city: location
                .as_ref()
                .and_then(|loc| loc.city.as_ref())
                .map(|city| bound_chars(city, 120)),
            latitude: location
                .as_ref()
                .and_then(|loc| loc.latitude)
                .filter(|lat| lat.is_finite() && (-90.0..=90.0).contains(lat)),
            longitude: location
                .as_ref()
                .and_then(|loc| loc.longitude)
                .filter(|lon| lon.is_finite() && (-180.0..=180.0).contains(lon)),
            success: true,
            blocked: false,
            device_cookie,
            risk_score: None,
            reasons: None,
            properties: properties.clone(),
            observed_at: unix_seconds(observed_at),
        };
        let check_ctx = CheckContext {
            attempt: &transient,
            history: &history,
            store: self.store.as_ref(),
            now_unix,
            reputation,
        };
        let mut assessment = self.policy.assess(&check_ctx).await;

        let stored = self
            .store
            .record(NewAttempt {
                user_id: Some(user_id.to_string()),
                identifier,
                email,
                ip: ip.to_string(),
                user_agent: user_agent.clone(),
                device: context.device(),
                network: context.network(),
                country_code: transient.country_code.clone(),
                city: transient.city.clone(),
                latitude: transient.latitude,
                longitude: transient.longitude,
                success: true,
                blocked: false,
                device_cookie,
                risk_score: Some(i64::from(assessment.score)),
                reasons: Some(assessment.reasons.clone()),
                properties,
                observed_at,
            })
            .await?;
        assessment.attempt_id = Some(stored.id);

        // Fail closed: a failing event listener or a failing Notify
        // action must not stop a later Block action, and must not
        // leave a blocked login looking allowed. Errors are
        // collected, actions keep running, and the first error is
        // returned only when the login was not blocked.
        let mut first_error: Option<laravel::Error> = None;
        if let Err(error) = laravel::event::dispatch(LoginAttemptRecorded {
            attempt: stored.clone(),
        })
        .await
        {
            first_error = Some(error);
        }

        if let Some(level) = assessment.level {
            if level >= RiskLevel::Medium {
                if let Err(error) = laravel::event::dispatch(SuspiciousLoginDetected {
                    user_id: user_id.to_string(),
                    ip: ip.to_string(),
                    device: context.device(),
                    reason: assessment
                        .reasons
                        .iter()
                        .map(|reason| reason.detail.clone())
                        .collect::<Vec<_>>()
                        .join("; "),
                    score: Some(assessment.score),
                    reasons: assessment.reasons.clone(),
                    attempt_id: Some(stored.id),
                })
                .await
                {
                    first_error.get_or_insert(error);
                }
                let action_ctx = crate::actions::ActionContext {
                    attempt: &stored,
                    assessment: &assessment,
                    store: self.store.as_ref(),
                    notify_enabled: self.config.notify_on_suspicious,
                    notify_cooldown_minutes: self.config.notify_cooldown_minutes,
                    medium_threshold: self.policy.medium_threshold,
                };
                for action in self.policy.actions_for(level) {
                    match action.execute(&action_ctx).await {
                        Ok(true) => {
                            assessment.blocked = true;
                            break;
                        }
                        Ok(false) => {}
                        Err(error) => {
                            first_error.get_or_insert(error);
                        }
                    }
                }
            }
        }
        if !assessment.blocked {
            if let Some(error) = first_error {
                return Err(error);
            }
        }
        Ok(assessment)
    }

    /// Record a failed login: persisted and announced, but never
    /// scored, looked up, or acted on. `identifier` is the login name
    /// as typed; pass the known account in `options` when the
    /// authentication provider exposes it.
    pub async fn record_failed(
        &self,
        identifier: &str,
        context: &LoginContext,
        options: LoginOptions,
    ) -> laravel::Result<LoginAttempt> {
        let observed_at = context.at.min(SystemTime::now());
        let user_agent = crate::suspicious_login::bound_user_agent(&context.user_agent);
        // A caller-built context may carry an IPv4-mapped IPv6
        // address; store and compare the canonical form.
        let ip = crate::suspicious_login::canonical_ip(context.ip);
        let stored = self
            .store
            .record(NewAttempt {
                user_id: options.user_id.as_deref().map(|id| bound_identifier(id)),
                identifier: bound_identifier(&normalize_identifier(identifier)),
                email: options
                    .email
                    .as_deref()
                    .map(|email| email.trim().to_string())
                    .filter(|email| {
                        email.chars().count() <= MAX_IDENTIFIER_CHARS
                            && crate::attempt::is_valid_email(email)
                    }),
                ip: ip.to_string(),
                user_agent: user_agent.clone(),
                device: context.device(),
                network: context.network(),
                country_code: None,
                city: None,
                latitude: None,
                longitude: None,
                success: false,
                blocked: false,
                device_cookie: false,
                risk_score: None,
                reasons: None,
                properties: if options.properties.is_empty() && options.guard.is_none() {
                    None
                } else {
                    let mut map = options.properties.clone();
                    if let Some(guard) = &options.guard {
                        map.insert("guard".to_string(), Value::String(bound_chars(guard, 64)));
                    }
                    bound_properties(Some(Value::Object(map)))
                },
                observed_at,
            })
            .await?;
        laravel::event::dispatch(LoginAttemptRecorded {
            attempt: stored.clone(),
        })
        .await?;
        Ok(stored)
    }

    /// Score a login without persisting it, firing events, resolving
    /// a location, or running actions. Reputation checks still use
    /// the configured backend. The attempt's location comes from the
    /// attempt itself (country, city, coordinates).
    pub async fn assess(&self, attempt: &LoginAttempt) -> laravel::Result<Assessment> {
        let history = match &attempt.user_id {
            Some(user_id) => self.store.history_for_user(user_id, HISTORY_LIMIT).await?,
            None => Vec::new(),
        };
        let reputation = if self.policy_uses_reputation() {
            match attempt.ip.parse() {
                Ok(ip) if is_public_ip(&ip) => self.reputation.lookup(ip).await?,
                _ => None,
            }
        } else {
            None
        };
        let ctx = CheckContext {
            attempt,
            history: &history,
            store: self.store.as_ref(),
            now_unix: unix_seconds(SystemTime::now()),
            reputation,
        };
        Ok(self.policy.assess(&ctx).await)
    }

    /// An account's most recent attempts, oldest first within the
    /// window.
    pub async fn attempts_for(
        &self,
        user_id: &str,
        limit: i64,
    ) -> laravel::Result<Vec<LoginAttempt>> {
        self.store
            .history_for_user(&bound_identifier(user_id), limit)
            .await
    }

    /// Forget everything known about a user. Returns attempts deleted.
    pub async fn forget_user(&self, user_id: &str) -> laravel::Result<u64> {
        self.store.forget_user(&bound_identifier(user_id)).await
    }

    /// Forget attempts recorded under an identifier, including
    /// failures that carried no user id. Pair with
    /// [`SuspiciousLoginMonitor::forget_user`] for a full erasure.
    pub async fn forget_identifier(&self, identifier: &str) -> laravel::Result<u64> {
        self.store
            .forget_identifier(&bound_identifier(&normalize_identifier(identifier)))
            .await
    }

    /// Delete attempts older than the configured retention. Returns
    /// rows deleted.
    pub async fn prune(&self) -> laravel::Result<u64> {
        let cutoff =
            unix_seconds(SystemTime::now()) - i64::from(self.config.prune_after_days) * 86_400;
        self.store.prune(cutoff).await
    }

    /// Check credentials through the guard and record the login. On a
    /// failed check the failure is recorded and the framework's own
    /// validation error is returned. On a blocked login the session is
    /// logged out and a 403 is returned.
    pub async fn attempt<U: LoginUser>(
        &self,
        auth: &Auth<U>,
        request: &Request,
        identifier: &str,
        password: &Password,
        remember: bool,
    ) -> laravel::Result<LoginOutcome<U>> {
        let context = LoginContext::from_request(request);
        match auth.validate(identifier, password).await? {
            Some(user) => {
                auth.login(&user).remember(remember).await?;
                self.success_path(auth, &user, &context).await
            }
            None => {
                self.record_failed(identifier, &context, LoginOptions::new())
                    .await?;
                // One credential check only: since Laravel Rust 0.6
                // `validate` and `attempt` each count toward the
                // five-per-minute login throttle, so re-running
                // through the guard would double-count failures.
                // Return the framework-shaped validation error.
                let _ = remember;
                Err(laravel::validation::InvalidInput::new()
                    .with(
                        U::LOGIN_FIELD,
                        "These credentials do not match our records.",
                    )
                    .into())
            }
        }
    }

    /// Record a login for an already-verified identity (social,
    /// passwordless, …). Never pass an unverified form identity here.
    /// The user is logged in through the guard, then assessed like any
    /// other login; a blocked login is logged out with a 403.
    pub async fn login<U: LoginUser>(
        &self,
        auth: &Auth<U>,
        request: &Request,
        user: &U,
        remember: bool,
    ) -> laravel::Result<LoginOutcome<U>> {
        let context = LoginContext::from_request(request);
        auth.login(user).remember(remember).await?;
        self.success_path(auth, user, &context).await
    }

    async fn success_path<U: LoginUser>(
        &self,
        auth: &Auth<U>,
        user: &U,
        context: &LoginContext,
    ) -> laravel::Result<LoginOutcome<U>> {
        // The success row carries the user's email as its identifier
        // when one is known, so failures recorded under the login
        // identifier (the email the attacker typed) match it in the
        // failed-attempts check. Without this the check never fired
        // through this helper: failures are keyed by email, successes
        // default to the user id, and neither side matched.
        let email = user.suspicious_login_email();
        let mut options = LoginOptions::new().maybe_email(email.clone());
        if let Some(email) = email {
            options = options.identifier(email);
        }
        let assessment = match self
            .record_success(&user.suspicious_login_id(), context, options)
            .await
        {
            Ok(assessment) => assessment,
            Err(error) => {
                // Fail closed: the session was already established,
                // so an assessment failure (store down, locator
                // down) must not leave a logged-in session behind
                // an error response.
                let _ = auth.logout().await;
                return Err(error);
            }
        };
        if assessment.blocked {
            // The helper owns the session here, so it logs the blocked
            // login out even if a blocked-event listener failed.
            // `record_success` callers do this step themselves. A
            // logout failure is ignored: the block already stands,
            // and the caller still gets the 403 below.
            let _ = auth.logout().await;
            return Err(laravel::abort_with(
                403,
                "We blocked this login because it looked suspicious. Please contact support if this was you.",
            ));
        }
        Ok(LoginOutcome {
            user: user.clone(),
            assessment,
        })
    }

    /// Where this login is, if anywhere: the context's pre-resolved
    /// location wins, otherwise the locator runs for public IPs only.
    async fn resolve_location(&self, context: &LoginContext) -> laravel::Result<Option<Location>> {
        if let Some(location) = &context.location {
            return Ok(Some(location.clone()));
        }
        let ip = crate::suspicious_login::canonical_ip(context.ip);
        if !is_public_ip(&ip) {
            return Ok(None);
        }
        self.locator.locate(ip).await
    }

    /// Reputation for this login, when a configured check needs it
    /// and the IP is public.
    async fn resolve_reputation(
        &self,
        context: &LoginContext,
    ) -> laravel::Result<Option<Reputation>> {
        let ip = crate::suspicious_login::canonical_ip(context.ip);
        if !self.policy_uses_reputation() || !is_public_ip(&ip) {
            return Ok(None);
        }
        self.reputation.lookup(ip).await
    }

    fn policy_uses_reputation(&self) -> bool {
        self.policy
            .checks
            .iter()
            .any(|check| check.needs_reputation())
    }
}

/// Parse a device string the way the checks compare it.
pub fn device_of(context: &LoginContext) -> String {
    parse_device(&context.user_agent)
}

/// Build a `Reason` for a legacy verdict, for the event payload.
pub fn legacy_reason(name: &str, detail: String) -> Reason {
    Reason::new(name, 0, detail)
}
