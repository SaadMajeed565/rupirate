//! The cache check: a write, read-back, and delete probe.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use laravel::time::ToSpan;

use crate::check::{Check, CheckContext};
use crate::report::CheckOutcome;

static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Verify a cache store round-trips a value.
///
/// The probe key is unique per run and deleted afterwards, so
/// concurrent checks and application keys are never touched. A
/// store that accepts writes but returns the wrong value fails:
/// that is a cache that would serve wrong data.
#[derive(Debug, Clone, Default)]
pub struct CacheCheck {
    store: Option<String>,
}

impl CacheCheck {
    /// Probe the default store.
    #[must_use]
    pub fn new() -> Self {
        Self { store: None }
    }

    /// Probe a named store.
    #[must_use]
    pub fn store(name: impl Into<String>) -> Self {
        Self {
            store: Some(name.into()),
        }
    }
}

impl Check for CacheCheck {
    fn name(&self) -> &str {
        "cache"
    }

    fn run<'a>(
        &'a self,
        context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>> {
        Box::pin(async move {
            let Some(manager) = context.cache() else {
                return CheckOutcome::warning("cache manager is not available to the check");
            };
            let repository = match &self.store {
                Some(name) => manager.store(name),
                None => manager.default_store(),
            };
            let repository = match repository {
                Ok(repository) => repository,
                Err(error) => {
                    log::warn!("health cache check could not open the store: {error}");
                    return CheckOutcome::failed("cache store is not available");
                }
            };
            let nonce = format!(
                "{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos(),
                PROBE_COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let key = format!("rupirate-health-probe-{nonce}");
            let probe = async {
                repository.put(&key, &nonce, 60.seconds()).await?;
                let read: Option<String> = repository.get(&key).await?;
                repository.forget(&key).await?;
                Ok::<Option<String>, laravel::Error>(read)
            }
            .await;
            match probe {
                Ok(Some(value)) if value == nonce => {
                    CheckOutcome::ok_with("cache round-trip succeeded")
                }
                Ok(_) => CheckOutcome::failed("cache returned an unexpected value"),
                Err(error) => {
                    log::warn!("health cache check failed: {error}");
                    // Best effort: do not leave the probe behind.
                    let _ = repository.forget(&key).await;
                    CheckOutcome::failed("cache round-trip failed")
                }
            }
        })
    }
}
