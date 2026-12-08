use laravel::console::{clap, Console};
use laravel::container::Inject;

use crate::logger::ActivityLogger;

/// Delete activity entries older than the configured retention.
///
/// `--days` overrides the retention for this run only, like upstream's
/// `activitylog:clean --days`.
#[derive(clap::Parser)]
#[command(name = "activitylog:clean")]
pub struct CleanActivityLog {
    /// Delete entries older than this many days instead of the
    /// configured retention.
    #[arg(long)]
    days: Option<u32>,
}

#[laravel::console::command]
impl CleanActivityLog {
    async fn handle(
        self,
        console: &mut Console,
        logger: Inject<ActivityLogger>,
    ) -> laravel::Result<()> {
        let days = self.days.unwrap_or_else(|| logger.retention_days());
        let deleted = logger.clean_older_than(days).await?;
        console.line(format!(
            "Deleted {deleted} activity entries older than {days} days."
        ));
        Ok(())
    }
}
