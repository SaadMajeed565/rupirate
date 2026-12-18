//! The check contract and the context checks run with.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use laravel::cache::CacheManager;
use laravel::queue::QueueManager;

use crate::report::CheckOutcome;

/// Framework services a check may need, resolved once at boot.
///
/// The provider fills this from the container. A check whose
/// service is missing reports a warning that it could not run,
/// never a silent pass.
#[derive(Clone, Default)]
pub struct CheckContext {
    queue: Option<Arc<QueueManager>>,
    cache: Option<Arc<CacheManager>>,
}

impl CheckContext {
    /// An empty context, for checks that need no framework service.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Attach the queue manager for the queue check.
    #[must_use]
    pub fn with_queue(mut self, queue: Arc<QueueManager>) -> Self {
        self.queue = Some(queue);
        self
    }

    /// Attach the cache manager for the cache check.
    #[must_use]
    pub fn with_cache(mut self, cache: Arc<CacheManager>) -> Self {
        self.cache = Some(cache);
        self
    }

    /// The queue manager, when the provider resolved one.
    #[must_use]
    pub fn queue(&self) -> Option<&QueueManager> {
        self.queue.as_deref()
    }

    /// The cache manager, when the provider resolved one.
    #[must_use]
    pub fn cache(&self) -> Option<&CacheManager> {
        self.cache.as_deref()
    }
}

/// One health check: a name and an asynchronous verdict.
///
/// Implement this for a custom check, or use
/// [`CustomCheck`](crate::CustomCheck) with a closure. The runner
/// bounds every check with the configured timeout and sanitizes
/// its outcome, so a check only decides its verdict. A check must
/// not panic on a sick dependency; return
/// [`CheckOutcome::failed`] with a generic message instead of
/// formatting a raw error, which can carry credentials.
pub trait Check: Send + Sync + 'static {
    /// The registered name, shown in reports. Plain identifiers:
    /// letters, digits, `-`, `_`, `.`.
    fn name(&self) -> &str;

    /// Run the check. The future must be `Send`; the runner may
    /// drop it when the timeout expires, so cleanup belongs in
    /// `Drop` guards, not after an await that may never return.
    fn run<'a>(
        &'a self,
        context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>>;
}

/// Whether a check name is safe to register and display.
#[must_use]
pub fn is_valid_check_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// A check defined by a closure, for one-off application checks.
///
/// ```ignore
/// use rupirate::health::{CheckOutcome, CustomCheck};
///
/// let check = CustomCheck::new("search-index", |_context| async {
///     CheckOutcome::ok()
/// });
/// ```
pub struct CustomCheck<F> {
    name: String,
    run: F,
}

impl<F, Fut> CustomCheck<F>
where
    F: Fn(&CheckContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = CheckOutcome> + Send + 'static,
{
    /// Build a check from a name and an async closure.
    pub fn new(name: impl Into<String>, run: F) -> Self {
        Self {
            name: name.into(),
            run,
        }
    }
}

impl<F, Fut> Check for CustomCheck<F>
where
    F: Fn(&CheckContext) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = CheckOutcome> + Send + 'static,
{
    fn name(&self) -> &str {
        &self.name
    }

    fn run<'a>(
        &'a self,
        context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>> {
        Box::pin((self.run)(context))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_names_are_plain_identifiers() {
        assert!(is_valid_check_name("database"));
        assert!(is_valid_check_name("http.api-1"));
        assert!(!is_valid_check_name(""));
        assert!(!is_valid_check_name("<script>"));
        assert!(!is_valid_check_name("a b"));
    }
}
