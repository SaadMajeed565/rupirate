//! The policy: which checks run, how their scores map to a risk
//! level, and which actions run at each level. Upstream calls this a
//! preset; the shape is the same.
//!
//! The default policy matches upstream's `DefaultPreset` exactly: new
//! device 25, new IP 10, new country 30, impossible travel 60, failed
//! attempts 30, credential stuffing 40, suspicious user agent 20;
//! medium from 40, high from 70; scores cap at 100. Medium and high
//! both notify; the default never blocks.

use std::sync::Arc;

use crate::actions::Action;
use crate::attempt::Reason;
use crate::checks::{
    Check, CheckContext, CredentialStuffingCheck, FailedAttemptsCheck, ImpossibleTravelCheck,
    NewCountryCheck, NewDeviceCheck, NewIpCheck, SuspiciousUserAgentCheck,
};
use crate::config::SuspiciousLoginConfig;

/// Risk level of an assessed login.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskLevel {
    /// Below the medium threshold.
    Low,
    /// At or above the medium threshold, below high.
    Medium,
    /// At or above the high threshold.
    High,
}

/// What an assessment found.
#[derive(Clone, Debug)]
pub struct Assessment {
    /// The attempt id, when the login was persisted.
    pub attempt_id: Option<i64>,
    /// Total risk score, capped at 100. Zero when the login was not
    /// assessed (the `none` policy).
    pub score: u32,
    /// Risk level for the score. `None` when the login was not
    /// assessed.
    pub level: Option<RiskLevel>,
    /// Why the score is what it is, in check order.
    pub reasons: Vec<Reason>,
    /// Whether a block action ran for this login.
    pub blocked: bool,
    /// Whether the policy assessed this login at all.
    pub assessed: bool,
}

impl Assessment {
    /// A login that was not assessed (the `none` policy).
    pub fn unassessed() -> Self {
        Self {
            attempt_id: None,
            score: 0,
            level: None,
            reasons: Vec::new(),
            blocked: false,
            assessed: false,
        }
    }

    /// Whether the login reached at least medium risk.
    pub fn is_suspicious(&self) -> bool {
        self.level.is_some_and(|level| level >= RiskLevel::Medium)
    }
}

/// A policy: checks, thresholds, and the actions per risk level.
#[derive(Clone)]
pub struct Policy {
    /// Checks, run in order; every flagging check adds its score.
    pub checks: Vec<Arc<dyn Check>>,
    /// Score at which a login counts as medium risk.
    pub medium_threshold: u32,
    /// Score at which a login counts as high risk. Must stay above
    /// `medium_threshold`.
    pub high_threshold: u32,
    /// Actions for medium-risk logins, run in order.
    pub on_medium: Vec<Action>,
    /// Actions for high-risk logins, run in order. Only these run at
    /// high risk, not the medium ones, so list Notify in both when a
    /// high-risk login should also notify.
    pub on_high: Vec<Action>,
    /// When false, the policy records logins but skips location
    /// lookups, scoring, and actions, and leaves score and level
    /// unset. Only `Policy::none` sets this.
    pub assess: bool,
}

impl Policy {
    /// The policy for a preset name, or an error for an unknown name.
    /// Prefer this where the name comes from configuration: a typo
    /// such as `monitor-only` must not silently enable notifications.
    pub fn try_from_preset(preset: &str) -> Result<Self, String> {
        match preset {
            "default" => Ok(Policy::default()),
            "monitor_only" => Ok(Policy::monitor_only()),
            "none" => Ok(Policy::none()),
            other => Err(format!(
                "unknown suspicious-login preset {other:?} (expected default, monitor_only, or none)"
            )),
        }
    }

    /// Add a check to this policy.
    pub fn with_check(mut self, check: Arc<dyn Check>) -> Self {
        self.checks.push(check);
        self
    }

    /// Replace the medium-risk actions.
    pub fn on_medium(mut self, actions: Vec<Action>) -> Self {
        self.on_medium = actions;
        self
    }

    /// Replace the high-risk actions.
    pub fn on_high(mut self, actions: Vec<Action>) -> Self {
        self.on_high = actions;
        self
    }

    /// Set both thresholds.
    pub fn thresholds(mut self, medium: u32, high: u32) -> Self {
        self.medium_threshold = medium;
        self.high_threshold = high;
        self
    }

    /// The policy for a preset name: `default`, `monitor_only`, or
    /// `none`. Anything else falls back to `default`; use
    /// [`Policy::try_from_preset`] to reject typos instead.
    pub fn from_preset(preset: &str) -> Self {
        match preset {
            "monitor_only" => Policy::monitor_only(),
            "none" => Policy::none(),
            _ => Policy::default(),
        }
    }

    /// The policy for a config section: the named preset, with its
    /// thresholds and check windows taken from the config.
    pub fn from_config(config: &SuspiciousLoginConfig) -> Self {
        let mut policy = Self::from_preset(&config.preset);
        policy.medium_threshold = config.medium_threshold;
        policy.high_threshold = config.high_threshold;
        if policy.assess {
            policy.checks = vec![
                Arc::new(NewDeviceCheck::new()),
                Arc::new(NewIpCheck::new()),
                Arc::new(NewCountryCheck::new()),
                Arc::new(
                    ImpossibleTravelCheck::new()
                        .max_speed_kmh(config.impossible_travel_max_speed_kmh)
                        .min_distance_km(config.impossible_travel_min_distance_km),
                ),
                Arc::new(
                    FailedAttemptsCheck::new()
                        .threshold(config.failed_attempt_threshold)
                        .window_minutes(config.failed_attempt_window_minutes),
                ),
                Arc::new(
                    CredentialStuffingCheck::new()
                        .threshold(config.credential_stuffing_threshold)
                        .window_minutes(config.credential_stuffing_window_minutes),
                ),
                Arc::new(SuspiciousUserAgentCheck::new()),
            ];
        }
        policy
    }

    /// Score and fire events, but never notify or block. For rolling
    /// the package out on an existing application and watching the
    /// scores before acting on them.
    pub fn monitor_only() -> Self {
        Self {
            on_medium: Vec::new(),
            on_high: Vec::new(),
            ..Self::default()
        }
    }

    /// Record logins and fire the recorded event, but skip location
    /// lookups, scoring, and actions. The assessment stays unset.
    pub fn none() -> Self {
        Self {
            checks: Vec::new(),
            medium_threshold: 40,
            high_threshold: 70,
            on_medium: Vec::new(),
            on_high: Vec::new(),
            assess: false,
        }
    }

    /// Check the policy makes sense: thresholds ordered, and medium
    /// at least 1 (medium at 0 would run medium actions, including
    /// warning mail, on every login).
    pub fn validate(&self) -> Result<(), String> {
        if self.medium_threshold == 0 {
            return Err("medium threshold must be at least 1".to_string());
        }
        if self.high_threshold > 100 {
            return Err(format!(
                "high threshold ({}) must not exceed 100, the maximum score",
                self.high_threshold
            ));
        }
        if self.medium_threshold >= self.high_threshold {
            return Err(format!(
                "medium threshold ({}) must be below high threshold ({})",
                self.medium_threshold, self.high_threshold
            ));
        }
        Ok(())
    }

    /// Run the checks against a login and total the score, capped at
    /// 100. Does not persist anything, fire events, or run actions.
    pub async fn assess(&self, ctx: &CheckContext<'_>) -> Assessment {
        if !self.assess {
            return Assessment::unassessed();
        }
        let mut reasons = Vec::new();
        for check in &self.checks {
            if let Some(reason) = check.evaluate(ctx).await {
                reasons.push(reason);
            }
        }
        // Saturating: a custom check returning a huge score must not
        // overflow the total.
        let score: u32 = reasons
            .iter()
            .fold(0u32, |total, reason| total.saturating_add(reason.score))
            .min(100);
        let level = if score >= self.high_threshold {
            RiskLevel::High
        } else if score >= self.medium_threshold {
            RiskLevel::Medium
        } else {
            RiskLevel::Low
        };
        Assessment {
            attempt_id: None,
            score,
            level: Some(level),
            reasons,
            blocked: false,
            assessed: true,
        }
    }

    /// The actions for a risk level, in order. Low risk runs nothing.
    pub fn actions_for(&self, level: RiskLevel) -> &[Action] {
        match level {
            RiskLevel::Low => &[],
            RiskLevel::Medium => &self.on_medium,
            RiskLevel::High => &self.on_high,
        }
    }
}

impl Default for Policy {
    /// The default policy: upstream's `DefaultPreset`. Notifies on
    /// medium and high risk, never blocks.
    fn default() -> Self {
        Self {
            checks: vec![
                Arc::new(NewDeviceCheck::new()),
                Arc::new(NewIpCheck::new()),
                Arc::new(NewCountryCheck::new()),
                Arc::new(ImpossibleTravelCheck::new()),
                Arc::new(FailedAttemptsCheck::new()),
                Arc::new(CredentialStuffingCheck::new()),
                Arc::new(SuspiciousUserAgentCheck::new()),
            ],
            medium_threshold: 40,
            high_threshold: 70,
            on_medium: vec![Action::Notify],
            on_high: vec![Action::Notify],
            assess: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attempt::{minimal_attempt_with, unix_seconds};
    use crate::checks::CheckContext;
    use crate::store::InMemoryAttemptStore;
    use std::time::SystemTime;

    fn check_ctx<'a>(
        attempt: &'a crate::attempt::LoginAttempt,
        history: &'a [crate::attempt::LoginAttempt],
        store: &'a dyn crate::store::AttemptStore,
    ) -> CheckContext<'a> {
        CheckContext {
            attempt,
            history,
            store,
            now_unix: unix_seconds(SystemTime::now()),
            reputation: None,
        }
    }

    #[tokio::test]
    async fn default_policy_scores_the_upstream_example() {
        // Anna always logs in from Antwerp on her MacBook. Someone
        // signs in from a new device in New York: 25 + 10 + 30 = 65,
        // medium risk.
        let store = InMemoryAttemptStore::new();
        let mut known = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        known.country_code = Some("BE".to_string());
        let history = vec![known];
        let mut attempt = minimal_attempt_with("user-1", "Safari on macOS", "198.51.100.7");
        attempt.country_code = Some("US".to_string());
        let policy = Policy::default();
        let assessment = policy.assess(&check_ctx(&attempt, &history, &store)).await;
        assert_eq!(assessment.score, 65);
        assert_eq!(assessment.level, Some(RiskLevel::Medium));
        assert!(assessment.is_suspicious());
        assert_eq!(assessment.reasons.len(), 3);
        assert_eq!(assessment.reasons[0].name, "new_device");
        assert_eq!(assessment.reasons[1].name, "new_ip");
        assert_eq!(assessment.reasons[2].name, "new_country");
    }

    #[tokio::test]
    async fn scores_cap_at_100_and_high_starts_at_70() {
        let store = InMemoryAttemptStore::new();
        let mut known = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        known.country_code = Some("BE".to_string());
        known.latitude = Some(51.2194);
        known.longitude = Some(4.4025);
        known.observed_at = unix_seconds(SystemTime::now()) - 3600;
        let history = vec![known];
        // New device + new IP + new country + impossible travel +
        // automation UA = 25 + 10 + 30 + 60 + 20 = 145, capped at 100.
        let mut attempt = minimal_attempt_with("user-1", "Firefox on Windows", "198.51.100.7");
        attempt.country_code = Some("US".to_string());
        attempt.latitude = Some(40.7128);
        attempt.longitude = Some(-74.0060);
        attempt.user_agent = "curl/8.5.0".to_string();
        let policy = Policy::default();
        let assessment = policy.assess(&check_ctx(&attempt, &history, &store)).await;
        assert_eq!(assessment.score, 100);
        assert_eq!(assessment.level, Some(RiskLevel::High));
    }

    #[tokio::test]
    async fn monitor_only_assesses_but_runs_no_actions() {
        let store = InMemoryAttemptStore::new();
        let mut known = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        known.country_code = Some("BE".to_string());
        let history = vec![known];
        let mut attempt = minimal_attempt_with("user-1", "Safari on macOS", "198.51.100.7");
        attempt.country_code = Some("US".to_string());
        let policy = Policy::monitor_only();
        let assessment = policy.assess(&check_ctx(&attempt, &history, &store)).await;
        assert_eq!(assessment.score, 65);
        assert!(policy.actions_for(RiskLevel::Medium).is_empty());
        assert!(policy.actions_for(RiskLevel::High).is_empty());
    }

    #[tokio::test]
    async fn none_policy_leaves_score_and_level_unset() {
        let store = InMemoryAttemptStore::new();
        let attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        let history: Vec<crate::attempt::LoginAttempt> = vec![];
        let policy = Policy::none();
        let assessment = policy.assess(&check_ctx(&attempt, &history, &store)).await;
        assert!(!assessment.assessed);
        assert_eq!(assessment.score, 0);
        assert_eq!(assessment.level, None);
        assert!(!assessment.is_suspicious());
    }

    #[test]
    fn thresholds_must_be_ordered() {
        let policy = Policy::default();
        assert!(policy.validate().is_ok());
        let policy = Policy {
            medium_threshold: 70,
            ..policy
        };
        assert!(policy.validate().is_err());
        let policy = Policy {
            medium_threshold: 0,
            high_threshold: 1,
            ..policy
        };
        assert!(policy.validate().is_err());
    }

    #[test]
    fn high_risk_runs_only_high_actions() {
        let policy = Policy::default();
        assert_eq!(policy.actions_for(RiskLevel::Low).len(), 0);
        assert_eq!(policy.actions_for(RiskLevel::Medium).len(), 1);
        assert_eq!(policy.actions_for(RiskLevel::High).len(), 1);
    }
}
