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

    /// Confirm deleting the whole log. Required when the retention
    /// resolves to 0 days, which deletes every entry created
    /// before now.
    #[arg(long)]
    force: bool,
}

#[laravel::console::command]
impl CleanActivityLog {
    async fn handle(
        self,
        console: &mut Console,
        logger: Inject<ActivityLogger>,
    ) -> laravel::Result<()> {
        let days = self.days.unwrap_or_else(|| logger.retention_days());
        if days == 0 && !self.force {
            return Err(laravel::Error::msg(
                "refusing to delete the whole activity log without --force: a retention of 0 days deletes every entry",
            ));
        }
        let deleted = logger.cleaner().older_than(days).await?;
        console.line(format!(
            "Deleted {deleted} activity entries older than {days} days."
        ));
        Ok(())
    }
}
