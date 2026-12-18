//! The `pulse:` console commands.

use laravel::console::{clap, Console};
use laravel::container::Inject;

use crate::pulse::Pulse;

/// Delete aggregate and job-metric buckets older than the
/// configured retention.
///
/// Schedule it daily. Storage is already bounded by aggregation;
/// pruning bounds the history.
///
/// ```console
/// $ cargo run -- pulse:prune
/// Pruned 12 aggregate bucket(s) and 3 job-metric bucket(s) older than 7 day(s).
/// ```
#[derive(clap::Parser)]
#[command(
    name = "pulse:prune",
    about = "Delete old pulse aggregate and job-metric buckets"
)]
pub struct Prune;

#[laravel::console::command]
impl Prune {
    async fn handle(self, console: &mut Console, pulse: Inject<Pulse>) -> laravel::Result<()> {
        let pruned = pulse.aggregates().prune().await?;
        #[cfg(feature = "queues")]
        let pruned_metrics = pulse.job_metrics().prune().await?;
        #[cfg(not(feature = "queues"))]
        let pruned_metrics = 0;
        console.info(format!(
            "Pruned {pruned} aggregate bucket(s) and {pruned_metrics} job-metric bucket(s) older than {} day(s).",
            pulse.config().retention_days
        ));
        Ok(())
    }
}

/// Print the last hour of recorded signals.
///
/// ```console
/// $ cargo run -- pulse:summary
/// Last hour: 1200 request(s), 3 exception(s).
/// ```
#[derive(clap::Parser)]
#[command(name = "pulse:summary", about = "Print recent pulse signals")]
pub struct Summary {
    /// Window to summarize, in seconds.
    #[arg(long, default_value_t = 3600)]
    pub window: i64,
}

#[laravel::console::command]
impl Summary {
    async fn handle(self, console: &mut Console, pulse: Inject<Pulse>) -> laravel::Result<()> {
        let summary = pulse.summary(self.window).await?;
        console.info(format!(
            "Last {} second(s): {} request(s), {} exception(s).",
            self.window.clamp(60, 31 * 86_400),
            summary.total_requests,
            summary.total_exceptions
        ));
        for totals in &summary.slow_routes {
            console.info(format!(
                "  slow route {}: {} time(s), max {} ms",
                totals.key, totals.count, totals.max_duration_ms
            ));
        }
        for totals in &summary.slow_queries {
            console.info(format!(
                "  slow query {}: {} time(s), max {} ms",
                totals.key, totals.count, totals.max_duration_ms
            ));
        }
        for totals in &summary.exceptions {
            console.info(format!(
                "  exception {}: {} time(s)",
                totals.key, totals.count
            ));
        }
        #[cfg(feature = "queues")]
        {
            let queue_summary = pulse.job_metrics().summary(self.window).await?;
            console.info(format!(
                "Queues: {} attempt(s), {} succeeded, {} failed ({:.1}% failure rate), {:.0} ms average.",
                queue_summary.totals.attempts,
                queue_summary.totals.succeeded,
                queue_summary.totals.failed,
                queue_summary.totals.failure_rate * 100.0,
                queue_summary.totals.average_duration_ms,
            ));
            for (queue, totals) in &queue_summary.queues {
                console.info(format!(
                    "  {queue}: {} attempt(s), {} failed",
                    totals.attempts, totals.failed
                ));
            }
        }
        Ok(())
    }
}
