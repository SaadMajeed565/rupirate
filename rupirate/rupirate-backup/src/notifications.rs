//! Notifications about backups: mail and Slack.
//!
//! Mirrors Spatie's notifications. Failures and unhealthy backups are
//! always notified when a channel is configured; successes and healthy
//! monitor runs only when `BACKUP_NOTIFY_ON_SUCCESS` is set.
//!
//! A notification never fails a backup: sending errors are logged and
//! swallowed. A mail server that is down must not turn a good backup
//! into a failed command.

use laravel::mail::{Mailable, Message};

use crate::backup::BackupResult;
use crate::config::BackupConfig;
use crate::monitor::HealthReport;
use crate::restore::RestoreResult;

/// What happened, for the notification subject and body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    BackupSucceeded,
    BackupFailed,
    RestoreSucceeded,
    RestoreFailed,
    CleanupSucceeded,
    CleanupFailed,
    HealthyBackup,
    UnhealthyBackup,
}

impl NotificationKind {
    /// Short subject line for mail and Slack.
    pub fn subject(&self) -> &'static str {
        match self {
            NotificationKind::BackupSucceeded => "Backup succeeded",
            NotificationKind::BackupFailed => "Backup failed",
            NotificationKind::RestoreSucceeded => "Backup restore succeeded",
            NotificationKind::RestoreFailed => "Backup restore failed",
            NotificationKind::CleanupSucceeded => "Backup cleanup succeeded",
            NotificationKind::CleanupFailed => "Backup cleanup failed",
            NotificationKind::HealthyBackup => "Backups are healthy",
            NotificationKind::UnhealthyBackup => "Unhealthy backup found",
        }
    }
}

/// The plain-text body for a notification. `detail` carries the facts:
/// the archive path for a backup, the error for a failure, the failed
/// checks for an unhealthy backup.
pub fn notification_body(kind: NotificationKind, detail: &str) -> String {
    let mut body = String::from(match kind {
        NotificationKind::BackupSucceeded => "A backup finished successfully.\n\n",
        NotificationKind::BackupFailed => "A backup failed.\n\n",
        NotificationKind::RestoreSucceeded => "A backup restore finished successfully.\n\n",
        NotificationKind::RestoreFailed => "A backup restore failed.\n\n",
        NotificationKind::CleanupSucceeded => "Old backups were cleaned up.\n\n",
        NotificationKind::CleanupFailed => "Cleaning up old backups failed.\n\n",
        NotificationKind::HealthyBackup => "The backup monitor found every backup healthy.\n\n",
        NotificationKind::UnhealthyBackup => "The backup monitor found an unhealthy backup.\n\n",
    });
    if !detail.is_empty() {
        body.push_str(detail);
        body.push('\n');
    }
    body
}

/// The mail sent for a backup notification.
#[derive(Debug, Clone)]
pub struct BackupMail {
    kind: NotificationKind,
    detail: String,
}

impl BackupMail {
    pub fn new(kind: NotificationKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }

    pub fn subject(&self) -> String {
        self.kind.subject().to_string()
    }

    pub fn body_text(&self) -> String {
        notification_body(self.kind, &self.detail)
    }
}

impl Mailable for BackupMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject(self.subject())
            .text(self.body_text()))
    }
}

/// The Slack message text for a backup notification. Detail
/// (error strings, archive paths) is escaped so it cannot ping
/// the channel (`<!channel>`, `<@U...>`) or forge links, and
/// capped so a huge error cannot produce a huge payload.
pub fn slack_text(kind: NotificationKind, detail: &str) -> String {
    const MAX_DETAIL_CHARS: usize = 2000;
    let capped: String = detail.chars().take(MAX_DETAIL_CHARS).collect();
    let escaped = capped
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let body = notification_body(kind, &escaped);
    format!("*{}*\n{}", kind.subject(), body.trim_end())
}

/// Sends backup notifications to the configured mail address and
/// Slack webhook. Built from the backup config; registered as a
/// singleton by the provider.
#[derive(Clone)]
pub struct Notifier {
    mail_to: String,
    slack_webhook_url: String,
    notify_on_success: bool,
}

impl std::fmt::Debug for Notifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The webhook URL is a secret: never print it.
        f.debug_struct("Notifier")
            .field("mail_to", &self.mail_to)
            .field("slack_webhook_url", &"[redacted]")
            .field("notify_on_success", &self.notify_on_success)
            .finish()
    }
}

impl Notifier {
    pub fn new(config: &BackupConfig) -> Self {
        Self {
            mail_to: config.notification_mail_to.clone(),
            slack_webhook_url: config.slack_webhook_url.clone(),
            notify_on_success: config.notify_on_success,
        }
    }

    /// Whether any channel is configured at all.
    pub fn enabled(&self) -> bool {
        !self.mail_to.is_empty() || !self.slack_webhook_url.is_empty()
    }

    /// Notify about a finished backup.
    pub async fn backup_finished(&self, result: &BackupResult) {
        if self.notify_on_success {
            self.notify(
                NotificationKind::BackupSucceeded,
                &format!(
                    "Archive: {}\nFiles: {}\nSize: {} bytes",
                    result.path.display(),
                    result.files,
                    result.size_bytes
                ),
            )
            .await;
        }
    }

    /// Notify about a failed backup.
    pub async fn backup_failed(&self, error: &str) {
        self.notify(NotificationKind::BackupFailed, error).await;
    }

    /// Notify about a finished restore.
    pub async fn restore_finished(&self, result: &RestoreResult) {
        if self.notify_on_success {
            self.notify(
                NotificationKind::RestoreSucceeded,
                &format!(
                    "Archive: {}\nTarget: {}\nFiles: {}\nSize: {} bytes",
                    result.archive.display(),
                    result.target.display(),
                    result.files,
                    result.bytes
                ),
            )
            .await;
        }
    }

    /// Notify about a failed restore.
    pub async fn restore_failed(&self, error: &str) {
        self.notify(NotificationKind::RestoreFailed, error).await;
    }

    /// Notify about a finished cleanup.
    pub async fn cleanup_finished(&self, removed: usize) {
        if self.notify_on_success {
            self.notify(
                NotificationKind::CleanupSucceeded,
                &format!("Deleted {removed} old backup(s)."),
            )
            .await;
        }
    }

    /// Notify about a failed cleanup.
    pub async fn cleanup_failed(&self, error: &str) {
        self.notify(NotificationKind::CleanupFailed, error).await;
    }

    /// Notify about a monitor run.
    pub async fn monitor_finished(&self, report: &HealthReport) {
        if report.healthy {
            if self.notify_on_success {
                self.notify(
                    NotificationKind::HealthyBackup,
                    &format!(
                        "{} backup(s), {} bytes total.",
                        report.total_count, report.total_size_bytes
                    ),
                )
                .await;
            }
        } else {
            self.notify(
                NotificationKind::UnhealthyBackup,
                &report.failures.join("\n"),
            )
            .await;
        }
    }

    /// Send one notification to every configured channel. Errors are
    /// logged, never returned: a notification must not fail a backup.
    async fn notify(&self, kind: NotificationKind, detail: &str) {
        if !self.mail_to.is_empty() {
            if let Err(error) = laravel::mail::to(self.mail_to.clone())
                .queue(BackupMail::new(kind, detail))
                .await
            {
                log::warn!("backup notification mail failed: {error}");
            }
        }
        if !self.slack_webhook_url.is_empty() {
            if let Err(error) = post_slack_webhook(&self.slack_webhook_url, kind, detail).await {
                log::warn!("backup Slack notification failed: {error}");
            }
        }
    }
}

/// Post a plain-text message to a Slack incoming webhook. The URL must
/// be `https://` and is never logged.
async fn post_slack_webhook(
    url: &str,
    kind: NotificationKind,
    detail: &str,
) -> laravel::Result<()> {
    if !url.starts_with("https://") {
        return Err(laravel::Error::msg(
            "Slack webhook URL must start with https://",
        ));
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        // A webhook endpoint must not redirect the secret-bearing
        // request somewhere else; a 3xx is reported as a failure.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| laravel::Error::msg(format!("Slack client failed: {e}")))?;
    let body = serde_json::json!({ "text": slack_text(kind, detail) }).to_string();
    let response = client
        .post(url)
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await
        // without_url: reqwest errors embed the request URL, and the
        // webhook URL is a secret that must never reach a log line.
        .map_err(|e| {
            laravel::Error::msg(format!("Slack webhook request failed: {}", e.without_url()))
        })?;
    if !response.status().is_success() {
        return Err(laravel::Error::msg(format!(
            "Slack webhook returned HTTP {}",
            response.status()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_subjects_and_bodies() {
        assert_eq!(NotificationKind::BackupFailed.subject(), "Backup failed");
        let body = notification_body(NotificationKind::BackupFailed, "disk full");
        assert!(body.contains("A backup failed."));
        assert!(body.contains("disk full"));
        let slack = slack_text(NotificationKind::UnhealthyBackup, "no backups found");
        assert!(slack.starts_with("*Unhealthy backup found*"));
        assert!(slack.contains("no backups found"));
    }

    #[test]
    fn slack_detail_cannot_ping_or_flood_the_channel() {
        let slack = slack_text(
            NotificationKind::BackupFailed,
            "<!channel> <@U123> & <https://evil.example|click>",
        );
        assert!(!slack.contains("<!channel>"), "{slack}");
        assert!(!slack.contains("<@U123>"), "{slack}");
        assert!(slack.contains("&lt;!channel&gt;"), "{slack}");
        let huge = slack_text(NotificationKind::BackupFailed, &"x".repeat(100_000));
        assert!(huge.len() < 3000, "{}", huge.len());
    }

    #[test]
    fn mail_builds_subject_and_body() {
        let mail = BackupMail::new(NotificationKind::BackupSucceeded, "Archive: x.zip");
        assert_eq!(mail.subject(), "Backup succeeded");
        assert!(mail.body_text().contains("A backup finished successfully."));
        assert!(mail.body_text().contains("Archive: x.zip"));
        assert!(mail.build().is_ok());
    }

    #[test]
    fn notifier_with_no_channels_is_disabled() {
        let notifier = Notifier::new(&BackupConfig {
            ..Default::default()
        });
        assert!(!notifier.enabled());
    }

    #[tokio::test]
    async fn slack_webhook_rejects_plain_http() {
        let err = post_slack_webhook(
            "http://hooks.slack.com/services/T0/B0/XXXX",
            NotificationKind::BackupFailed,
            "boom",
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("must start with https://"));
    }

    #[tokio::test]
    async fn slack_webhook_failure_is_an_error_not_a_panic() {
        // Nothing listens on this port: the request fails, and the
        // caller (Notifier::notify) logs it instead of failing.
        let err = post_slack_webhook(
            "https://127.0.0.1:1/hooks",
            NotificationKind::BackupFailed,
            "boom",
        )
        .await
        .unwrap_err();
        assert!(!err.to_string().is_empty());
    }

    #[tokio::test]
    async fn slack_error_never_contains_the_webhook_url() {
        let err = post_slack_webhook(
            "https://127.0.0.1:1/hooks/TOPSECRETTOKEN",
            NotificationKind::BackupFailed,
            "boom",
        )
        .await
        .unwrap_err();
        assert!(!err.to_string().contains("TOPSECRETTOKEN"), "got: {err}");
    }
}
