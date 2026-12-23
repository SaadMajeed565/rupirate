//! The heartbeat check: a scheduled job touched a file recently.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::{Duration, SystemTime};

use crate::check::{Check, CheckContext};
use crate::report::CheckOutcome;

/// Verify a heartbeat file was modified recently.
///
/// Point a scheduled job at the file (`touch` after each run) and
/// this check fails when the job stops running, which is the
/// failure mode a scheduler otherwise hides. The path is never
/// reported.
#[derive(Debug, Clone)]
pub struct HeartbeatCheck {
    name: String,
    path: PathBuf,
    max_age: Duration,
}

impl HeartbeatCheck {
    /// The check `name` fails when `path` is missing or older
    /// than `max_age_seconds`.
    #[must_use]
    pub fn new(name: impl Into<String>, path: impl Into<PathBuf>, max_age_seconds: u64) -> Self {
        Self {
            name: name.into(),
            path: path.into(),
            max_age: Duration::from_secs(max_age_seconds),
        }
    }
}

impl Check for HeartbeatCheck {
    fn name(&self) -> &str {
        &self.name
    }

    fn run<'a>(
        &'a self,
        _context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>> {
        Box::pin(async move {
            let modified = std::fs::metadata(&self.path).and_then(|meta| meta.modified());
            match modified {
                Ok(at) => {
                    // A heartbeat stamped in the future is not
                    // fresh forever: clock skew or a forged touch
                    // must not mask a dead scheduler.
                    let Ok(age) = SystemTime::now().duration_since(at) else {
                        return CheckOutcome::failed("heartbeat timestamp is in the future");
                    };
                    if age <= self.max_age {
                        CheckOutcome::ok_with("heartbeat is fresh")
                            .meta("age_seconds", age.as_secs())
                    } else {
                        CheckOutcome::failed("heartbeat is stale")
                            .meta("age_seconds", age.as_secs())
                            .meta("max_age_seconds", self.max_age.as_secs())
                    }
                }
                Err(_) => CheckOutcome::failed("heartbeat file is missing"),
            }
        })
    }
}
