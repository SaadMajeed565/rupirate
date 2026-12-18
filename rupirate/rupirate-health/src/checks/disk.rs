//! The disk check: a directory exists and accepts writes.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::check::{Check, CheckContext};
use crate::report::CheckOutcome;

static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Verify a directory exists and is writable, by writing and
/// removing a unique probe file.
///
/// The path itself is never reported: filesystem layout is
/// internal detail. Free-space reporting is deliberately absent;
/// the standard library exposes no portable statvfs, and this
/// package does not invent a number it cannot measure.
#[derive(Debug, Clone)]
pub struct DiskCheck {
    path: PathBuf,
}

impl DiskCheck {
    /// Probe `path`. An empty path probes the working directory.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self {
            path: if path.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                path
            },
        }
    }
}

impl Check for DiskCheck {
    fn name(&self) -> &str {
        "disk"
    }

    fn run<'a>(
        &'a self,
        _context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>> {
        Box::pin(async move {
            if !self.path.is_dir() {
                return CheckOutcome::failed("configured directory does not exist");
            }
            let probe = self.path.join(format!(
                ".rupirate-health-probe-{}-{}",
                std::process::id(),
                PROBE_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            // create_new: never truncate an existing file, even if
            // a probe name somehow collides.
            let created = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&probe);
            match created {
                Ok(file) => {
                    drop(file);
                    let _ = std::fs::remove_file(&probe);
                    CheckOutcome::ok_with("directory is writable")
                }
                Err(error) => {
                    log::warn!("health disk check could not write its probe: {error}");
                    CheckOutcome::failed("directory is not writable")
                }
            }
        })
    }
}
