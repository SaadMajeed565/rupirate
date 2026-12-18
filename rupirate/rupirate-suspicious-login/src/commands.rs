use laravel::console::Console;
use laravel::container::Inject;
use laravel::time::{Dates, Timestamp};

use crate::monitor::SuspiciousLoginMonitor;

/// List the recorded login attempts for a user, newest first: device,
/// network, IP, risk score, and whether the attempt was blocked.
#[laravel::console::command("suspicious-login:list")]
pub async fn list(
    /// The user id to list attempts for.
    user_id: String,
    console: &mut Console,
    monitor: Inject<SuspiciousLoginMonitor>,
) -> laravel::Result<()> {
    let attempts = monitor.attempts_for(&user_id, 20).await?;
    if attempts.is_empty() {
        console.line(format!(
            "No recorded logins for {}.",
            crate::attempt::sanitize_text(&user_id, 80)
        ));
        return Ok(());
    }
    let rows: Vec<[String; 6]> = attempts
        .iter()
        .rev()
        .map(|attempt| {
            [
                crate::attempt::sanitize_text(&attempt.device, 80),
                crate::attempt::sanitize_text(&attempt.network, 64),
                crate::attempt::sanitize_text(&attempt.ip, 64),
                match attempt.risk_score {
                    Some(score) => score.to_string(),
                    None => "-".to_string(),
                },
                if attempt.blocked {
                    "blocked".to_string()
                } else if attempt.success {
                    String::new()
                } else {
                    "failed".to_string()
                },
                Timestamp::from_second(attempt.observed_at)
                    .map(|time| time.format("%Y-%m-%d %H:%M:%S UTC"))
                    .unwrap_or_else(|_| attempt.observed_at.to_string()),
            ]
        })
        .collect();
    console.table(["Device", "Network", "IP", "Score", "Status", "When"], rows);
    Ok(())
}

/// Forget everything known about a user (their next login is the
/// baseline again).
#[laravel::console::command("suspicious-login:forget")]
pub async fn forget(
    /// The user id to forget.
    user_id: String,
    console: &mut Console,
    monitor: Inject<SuspiciousLoginMonitor>,
) -> laravel::Result<()> {
    let deleted = monitor.forget_user(&user_id).await?;
    console.success(format!(
        "Forgot {deleted} recorded login(s) for {}.",
        crate::attempt::sanitize_text(&user_id, 80)
    ));
    Ok(())
}

/// Delete login attempts older than the configured retention
/// (`prune_after_days`, 365 by default).
#[laravel::console::command("suspicious-login:prune")]
pub async fn prune(
    console: &mut Console,
    monitor: Inject<SuspiciousLoginMonitor>,
) -> laravel::Result<()> {
    let deleted = monitor.prune().await?;
    console.success(format!("Pruned {deleted} old login attempt(s)."));
    Ok(())
}
