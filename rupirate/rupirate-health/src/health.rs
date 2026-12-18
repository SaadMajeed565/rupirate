//! The registry and runner: [`Health`].

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::alerts::Alerts;
use crate::check::{is_valid_check_name, Check, CheckContext};
use crate::checks::{
    CacheCheck, DatabaseCheck, DiskCheck, EnvironmentCheck, HttpCheck, QueueCheck,
};
use crate::config::HealthConfig;
use crate::endpoint::EndpointAuth;
use crate::error::HealthError;
use crate::report::{CheckOutcome, CheckResult, HealthReport};
use crate::results::Results;

/// Most checks one registry holds. A bound, so configuration or a
/// registration loop cannot make a run unbounded.
pub const MAX_CHECKS: usize = 64;

struct Inner {
    config: HealthConfig,
    checks: Mutex<Vec<Arc<dyn Check>>>,
    context: Mutex<CheckContext>,
    alerts: Alerts,
    cached: Mutex<Option<(Instant, HealthReport)>>,
    run_lock: tokio::sync::Mutex<()>,
}

/// Health checks for one application: registry, runner, results,
/// and alerts, one accessor per concept.
///
/// Resolve it from the container after registering
/// [`HealthServiceProvider`](crate::HealthServiceProvider). The
/// provider registers the configured built-in checks; add custom
/// checks in a `booted` callback with [`Health::register`].
///
/// Every run is bounded three ways: each check has a timeout, the
/// registry is capped, and [`Health::report`] reuses a fresh
/// report for the configured cache window with concurrent callers
/// sharing one run, so polling the endpoint cannot stampede the
/// dependencies being checked.
#[derive(Clone)]
pub struct Health {
    inner: Arc<Inner>,
}

impl Health {
    /// Build from configuration, registering the built-in checks
    /// the configuration names. The provider does this for the
    /// container; construct it directly in tests.
    #[must_use]
    pub fn new(config: HealthConfig) -> Self {
        let health = Self {
            inner: Arc::new(Inner {
                alerts: Alerts::new(config.clone()),
                config,
                checks: Mutex::new(Vec::new()),
                context: Mutex::new(CheckContext::new()),
                cached: Mutex::new(None),
                run_lock: tokio::sync::Mutex::new(()),
            }),
        };
        health.register_builtins();
        health
    }

    fn register_builtins(&self) {
        let config = &self.inner.config;
        for name in config.check_names() {
            let check: Arc<dyn Check> = match name.as_str() {
                "database" => Arc::new(DatabaseCheck::new()),
                "cache" => Arc::new(CacheCheck::new()),
                "queue" => {
                    let (connection, queue) = config.watched_queue();
                    Arc::new(QueueCheck::new(
                        connection,
                        queue,
                        config.queue_max_pending,
                        config.queue_max_age_seconds,
                    ))
                }
                "disk" => Arc::new(DiskCheck::new(config.disk_path.clone())),
                "environment" => Arc::new(EnvironmentCheck::new(config.required_env_vars())),
                "http" => {
                    // One check per configured URL, named http,
                    // http-2, ... so each target reports alone.
                    for (index, url) in config.http_url_list().into_iter().enumerate() {
                        let check = HttpCheck::new(
                            url,
                            config.http_allowed_host_list(),
                            config.http_allow_private,
                            Duration::from_millis(config.check_timeout_ms),
                        );
                        let check = if index == 0 {
                            check
                        } else {
                            check.named(format!("http-{}", index + 1))
                        };
                        let _ = self.register(check);
                    }
                    continue;
                }
                _ => continue,
            };
            let _ = self.register_arc(check);
        }
    }

    /// The configuration every concept runs under. It holds the
    /// access token; never serialize or log it.
    #[must_use]
    pub fn config(&self) -> &HealthConfig {
        &self.inner.config
    }

    /// Register a custom check.
    ///
    /// # Errors
    ///
    /// Refuses a name that is not a plain identifier, a duplicate
    /// name, or a registry already at [`MAX_CHECKS`].
    pub fn register(&self, check: impl Check) -> Result<(), HealthError> {
        self.register_arc(Arc::new(check))
    }

    fn register_arc(&self, check: Arc<dyn Check>) -> Result<(), HealthError> {
        if !is_valid_check_name(check.name()) {
            return Err(HealthError::InvalidInput(
                "check names must be plain identifiers".to_owned(),
            ));
        }
        let mut checks = self
            .inner
            .checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if checks.len() >= MAX_CHECKS {
            return Err(HealthError::InvalidInput(format!(
                "at most {MAX_CHECKS} checks may be registered"
            )));
        }
        if checks
            .iter()
            .any(|existing| existing.name() == check.name())
        {
            return Err(HealthError::InvalidInput(format!(
                "a check named {} is already registered",
                check.name()
            )));
        }
        checks.push(check);
        Ok(())
    }

    /// The registered check names, in registration order.
    #[must_use]
    pub fn check_names(&self) -> Vec<String> {
        self.inner
            .checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|check| check.name().to_owned())
            .collect()
    }

    /// Attach the framework services checks run with. The provider
    /// calls this at boot with the resolved managers.
    pub fn set_context(&self, context: CheckContext) {
        *self
            .inner
            .context
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = context;
    }

    /// Run every check now, concurrently, each bounded by the
    /// configured timeout. A check that times out or panics counts
    /// as failed with a generic message; one sick check never
    /// hides the others.
    pub async fn run(&self) -> HealthReport {
        let checks: Vec<Arc<dyn Check>> = self
            .inner
            .checks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let context = self
            .inner
            .context
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let timeout = Duration::from_millis(self.inner.config.check_timeout_ms.clamp(100, 60_000));
        // Concurrent inside the calling task, not spawned: a tokio
        // spawn loses the framework application context, and
        // checks use it (the database and cache checks resolve
        // through it). Panics are caught per check, so one sick
        // check never hides the others and its payload is never
        // reported.
        use futures_util::FutureExt as _;
        let runs = checks.iter().map(|check| {
            let context = &context;
            async move {
                let started = Instant::now();
                let outcome = tokio::time::timeout(
                    timeout,
                    std::panic::AssertUnwindSafe(check.run(context)).catch_unwind(),
                )
                .await;
                let outcome = match outcome {
                    Ok(Ok(outcome)) => outcome,
                    Ok(Err(_panic)) => {
                        log::warn!("health check {} panicked", check.name());
                        CheckOutcome::failed("check did not complete")
                    }
                    Err(_) => CheckOutcome::failed("check timed out"),
                }
                .sanitized();
                CheckResult {
                    name: check.name().to_owned(),
                    status: outcome.status,
                    message: outcome.message,
                    meta: outcome.meta,
                    duration_ms: started.elapsed().as_millis() as i64,
                }
            }
        });
        let results = futures_util::future::join_all(runs).await;
        HealthReport::new(results)
    }

    /// The current report, reusing a fresh one for the configured
    /// cache window. Concurrent callers share a single run
    /// (single-flight), so a polling burst costs one set of
    /// checks, not one per request.
    pub async fn report(&self) -> HealthReport {
        let cache = Duration::from_secs(self.inner.config.cache_seconds);
        if !cache.is_zero() {
            if let Some(report) = self.fresh_cached(cache) {
                return report;
            }
        }
        let _guard = self.inner.run_lock.lock().await;
        // Another caller may have run the checks while this one
        // waited for the lock.
        if !cache.is_zero() {
            if let Some(report) = self.fresh_cached(cache) {
                return report;
            }
        }
        let report = self.run().await;
        *self
            .inner
            .cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), report.clone()));
        report
    }

    fn fresh_cached(&self, cache: Duration) -> Option<HealthReport> {
        let cached = self
            .inner
            .cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match &*cached {
            Some((at, report)) if at.elapsed() < cache => Some(report.clone()),
            _ => None,
        }
    }

    /// Stored result history.
    #[must_use]
    pub fn results(&self) -> Results {
        Results::new(self.inner.config.clone())
    }

    /// Failure alerting.
    #[must_use]
    pub fn alerts(&self) -> Alerts {
        self.inner.alerts.clone()
    }

    /// Endpoint detailed-view authorization, for mounting your
    /// own handler with the same check.
    #[must_use]
    pub fn endpoint_auth(&self) -> EndpointAuth {
        EndpointAuth::new(self.inner.config.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::CustomCheck;
    use crate::report::Status;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn health() -> Health {
        Health::new(HealthConfig {
            checks: String::new(),
            cache_seconds: 60,
            check_timeout_ms: 200,
            ..HealthConfig::default()
        })
    }

    #[tokio::test]
    async fn run_aggregates_and_sanitizes() {
        let health = health();
        health
            .register(CustomCheck::new("fine", |_| async { CheckOutcome::ok() }))
            .unwrap();
        health
            .register(CustomCheck::new("sick", |_| async {
                CheckOutcome::failed("password=hunter2")
            }))
            .unwrap();
        let report = health.run().await;
        assert_eq!(report.status, Status::Failed);
        assert!(!report
            .result("sick")
            .unwrap()
            .message
            .clone()
            .unwrap()
            .contains("hunter2"));
    }

    #[tokio::test]
    async fn a_hung_check_times_out_as_failed() {
        let health = health();
        health
            .register(CustomCheck::new("hung", |_| async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                CheckOutcome::ok()
            }))
            .unwrap();
        let report = health.run().await;
        assert_eq!(report.status, Status::Failed);
        assert_eq!(
            report.result("hung").unwrap().message.as_deref(),
            Some("check timed out")
        );
    }

    #[tokio::test]
    async fn report_is_single_flight_and_cached() {
        let health = health();
        let runs = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&runs);
        health
            .register(CustomCheck::new("counted", move |_| {
                let counter = Arc::clone(&counter);
                async move {
                    counter.fetch_add(1, Ordering::Relaxed);
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    CheckOutcome::ok()
                }
            }))
            .unwrap();
        let (a, b, c) = tokio::join!(health.report(), health.report(), health.report());
        assert_eq!(a.status, Status::Ok);
        assert_eq!(b.status, Status::Ok);
        assert_eq!(c.status, Status::Ok);
        assert_eq!(runs.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn registry_refuses_duplicates_and_bad_names() {
        let health = health();
        health
            .register(CustomCheck::new("fine", |_| async { CheckOutcome::ok() }))
            .unwrap();
        assert!(health
            .register(CustomCheck::new("fine", |_| async { CheckOutcome::ok() }))
            .is_err());
        assert!(health
            .register(CustomCheck::new("<script>", |_| async {
                CheckOutcome::ok()
            }))
            .is_err());
    }
}
