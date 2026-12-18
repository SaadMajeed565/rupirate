//! The database check: a real query on the default connection.

use std::future::Future;
use std::pin::Pin;

use laravel::db;

use crate::check::{Check, CheckContext};
use crate::report::CheckOutcome;

/// Verify the default database connection answers a trivial query.
///
/// This is the check the framework liveness route deliberately
/// does not do: `/up` proves the application boots, this proves
/// the database it depends on is reachable.
#[derive(Debug, Clone, Default)]
pub struct DatabaseCheck;

impl DatabaseCheck {
    /// Build the check.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl Check for DatabaseCheck {
    fn name(&self) -> &str {
        "database"
    }

    fn run<'a>(
        &'a self,
        _context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>> {
        Box::pin(async {
            match db::query!("SELECT 1").statement().await {
                Ok(_) => CheckOutcome::ok_with("database query succeeded"),
                Err(error) => {
                    log::warn!("health database check failed: {error}");
                    CheckOutcome::failed("database query failed")
                }
            }
        })
    }
}
