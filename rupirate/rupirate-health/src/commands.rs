//! The `health:` console commands.

use laravel::console::{clap, Console};
use laravel::container::Inject;

use crate::health::Health;
use crate::report::Status;

/// Run every check now, store the report, and alert on failure.
///
/// Schedule it every minute for history and alerting. The command
/// exits non-zero when the report failed, so a scheduler or CI
/// step can gate on it.
///
/// ```console
/// $ cargo run -- health:check
/// database: ok (3 ms)
/// cache: ok (1 ms)
/// Overall: ok
/// ```
#[derive(clap::Parser)]
#[command(name = "health:check", about = "Run health checks, store and alert")]
pub struct Check;

#[laravel::console::command]
impl Check {
    async fn handle(self, console: &mut Console, health: Inject<Health>) -> laravel::Result<()> {
        let report = health.run().await;
        for result in &report.results {
            console.info(format!(
                "{}: {} ({} ms)",
                result.name, result.status, result.duration_ms
            ));
        }
        console.info(format!("Overall: {}", report.status));
        if let Err(error) = health.results().record(&report).await {
            // History is secondary to the verdict; a storage
            // failure is reported, not hidden, and does not mask
            // the check outcome below.
            console.info(format!("Could not store the report: {error}"));
        }
        health.alerts().offer(&report).await;
        if report.status == Status::Failed {
            return Err(laravel::Error::msg("health checks failed"));
        }
        Ok(())
    }
}

/// Delete stored results older than the configured retention.
///
/// ```console
/// $ cargo run -- health:prune
/// Pruned 12 result(s) older than 30 day(s).
/// ```
#[derive(clap::Parser)]
#[command(name = "health:prune", about = "Delete old stored health results")]
pub struct Prune;

#[laravel::console::command]
impl Prune {
    async fn handle(self, console: &mut Console, health: Inject<Health>) -> laravel::Result<()> {
        let pruned = health.results().prune().await?;
        console.info(format!(
            "Pruned {pruned} result(s) older than {} day(s).",
            health.config().retention_days
        ));
        Ok(())
    }
}
