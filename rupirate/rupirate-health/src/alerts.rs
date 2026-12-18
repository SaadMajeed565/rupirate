//! Failure alerting: who hears about a bad report, and how often.
//!
//! Upstream sends mail and Slack notifications. This package
//! defines the seam instead of picking a channel: register a
//! [`Notifier`] (mail, Slack, PagerDuty, a webhook) and alerts
//! call it. The default notifier logs. Alerting is
//! transition-based with a cooldown, so a check that stays failed
//! does not page on every run.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::config::HealthConfig;
use crate::report::{HealthReport, Status};

/// Receives alerting reports. Implement this over your channel;
/// the report it receives is already sanitized.
pub trait Notifier: Send + Sync + 'static {
    /// Deliver one alert. Errors are logged by the caller, never
    /// propagated into the check run.
    fn notify<'a>(
        &'a self,
        report: &'a HealthReport,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>>;
}

/// A notifier defined by a closure.
pub struct FnNotifier<F> {
    notify: F,
}

impl<F, Fut> FnNotifier<F>
where
    F: Fn(&HealthReport) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = laravel::Result<()>> + Send + 'static,
{
    /// Build a notifier from an async closure.
    pub fn new(notify: F) -> Self {
        Self { notify }
    }
}

impl<F, Fut> Notifier for FnNotifier<F>
where
    F: Fn(&HealthReport) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = laravel::Result<()>> + Send + 'static,
{
    fn notify<'a>(
        &'a self,
        report: &'a HealthReport,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>> {
        Box::pin((self.notify)(report))
    }
}

/// The default notifier: one log line per alert, statuses and
/// check names only.
#[derive(Debug, Clone, Default)]
pub struct LogNotifier;

impl Notifier for LogNotifier {
    fn notify<'a>(
        &'a self,
        report: &'a HealthReport,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>> {
        Box::pin(async move {
            let failing: Vec<&str> = report
                .results
                .iter()
                .filter(|result| result.status != Status::Ok)
                .map(|result| result.name.as_str())
                .collect();
            log::warn!(
                "health report is {} (not ok: {})",
                report.status,
                failing.join(", ")
            );
            Ok(())
        })
    }
}

struct State {
    notifier: Arc<dyn Notifier>,
    cooldown: Duration,
    last_alert_status: Option<Status>,
    last_alert_at: Option<Instant>,
}

/// Alert dispatch with transition and cooldown policy.
///
/// An alert fires when a report becomes alerting (failed, or
/// warning when configured) and either the previous alerted
/// status was different or the cooldown has elapsed. Recovery to
/// `Ok` resets the policy, so the next failure alerts again.
/// The default cooldown is one hour.
#[derive(Clone)]
pub struct Alerts {
    config: HealthConfig,
    state: Arc<Mutex<State>>,
}

impl Alerts {
    /// Build from configuration, logging by default.
    #[must_use]
    pub fn new(config: HealthConfig) -> Self {
        Self {
            config,
            state: Arc::new(Mutex::new(State {
                notifier: Arc::new(LogNotifier),
                cooldown: Duration::from_secs(3600),
                last_alert_status: None,
                last_alert_at: None,
            })),
        }
    }

    /// Replace the notifier. Call once at boot.
    pub fn set_notifier(&self, notifier: impl Notifier) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .notifier = Arc::new(notifier);
    }

    /// Set the repeat-alert cooldown for a status that stays bad.
    pub fn set_cooldown(&self, cooldown: Duration) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cooldown = cooldown;
    }

    /// Offer a report to the alert policy. Returns whether an
    /// alert was sent. Notifier failures are logged and swallowed:
    /// alerting must never fail the check run.
    pub async fn offer(&self, report: &HealthReport) -> bool {
        let notifier = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if !report.status.is_alerting(self.config.alert_on_warning) {
                state.last_alert_status = None;
                state.last_alert_at = None;
                return false;
            }
            let cooled = state
                .last_alert_at
                .is_none_or(|at| at.elapsed() >= state.cooldown);
            let transitioned = state.last_alert_status != Some(report.status);
            if !transitioned && !cooled {
                return false;
            }
            state.last_alert_status = Some(report.status);
            state.last_alert_at = Some(Instant::now());
            Arc::clone(&state.notifier)
        };
        match notifier.notify(report).await {
            Ok(()) => true,
            Err(error) => {
                log::warn!("health alert could not be delivered: {error}");
                // A failed delivery does not consume the cooldown:
                // the next offer retries instead of staying silent
                // for an hour after a transient channel failure.
                let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                if state.last_alert_status == Some(report.status) {
                    state.last_alert_status = None;
                    state.last_alert_at = None;
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::CheckResult;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn report(status: Status) -> HealthReport {
        HealthReport::new(vec![CheckResult {
            name: "database".to_owned(),
            status,
            message: None,
            meta: Default::default(),
            duration_ms: 1,
        }])
    }

    #[tokio::test]
    async fn alerts_fire_on_transition_not_on_repeat() {
        let alerts = Alerts::new(HealthConfig::default());
        let sent = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&sent);
        alerts.set_notifier(FnNotifier::new(move |_report| {
            let counter = Arc::clone(&counter);
            async move {
                counter.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        }));
        assert!(!alerts.offer(&report(Status::Ok)).await);
        assert!(alerts.offer(&report(Status::Failed)).await);
        assert!(!alerts.offer(&report(Status::Failed)).await);
        assert!(!alerts.offer(&report(Status::Ok)).await);
        assert!(alerts.offer(&report(Status::Failed)).await);
        assert_eq!(sent.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn a_failed_delivery_does_not_consume_the_cooldown() {
        let alerts = Alerts::new(HealthConfig::default());
        let attempts = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&attempts);
        alerts.set_notifier(FnNotifier::new(move |_report| {
            let counter = Arc::clone(&counter);
            async move {
                if counter.fetch_add(1, Ordering::Relaxed) == 0 {
                    Err(laravel::Error::msg("channel down"))
                } else {
                    Ok(())
                }
            }
        }));
        assert!(!alerts.offer(&report(Status::Failed)).await);
        assert!(alerts.offer(&report(Status::Failed)).await);
        assert_eq!(attempts.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn warnings_alert_only_when_configured() {
        let alerts = Alerts::new(HealthConfig::default());
        assert!(!alerts.offer(&report(Status::Warning)).await);
        let alerts = Alerts::new(HealthConfig {
            alert_on_warning: true,
            ..HealthConfig::default()
        });
        assert!(alerts.offer(&report(Status::Warning)).await);
    }
}
