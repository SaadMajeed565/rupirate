//! The warning mail: a plain-text message with the time, IP,
//! location, device, and reasons of the suspicious login. Queued by
//! the `Notify` action, so a queue worker (or the sync connection)
//! delivers it.

use laravel::mail::{Mailable, Message};
use laravel::time::{Dates, Timestamp};

use crate::attempt::{sanitize_text, LoginAttempt};
use crate::policy::Assessment;

/// The suspicious-login warning mail.
#[derive(Clone, Debug)]
pub struct SuspiciousLoginMail {
    /// The login the mail warns about.
    pub attempt: LoginAttempt,
    /// Its assessment (score and reasons).
    pub assessment: Assessment,
}

impl SuspiciousLoginMail {
    pub fn new(attempt: LoginAttempt, assessment: Assessment) -> Self {
        Self {
            attempt,
            assessment,
        }
    }

    /// Subject line.
    pub fn subject(&self) -> String {
        "Suspicious login to your account".to_string()
    }

    /// Plain-text body. The time is UTC; the reasons are the same
    /// strings stored on the attempt.
    pub fn body_text(&self) -> String {
        let when = Timestamp::from_second(self.attempt.observed_at)
            .map(|time| time.format("%Y-%m-%d %H:%M:%S UTC"))
            .unwrap_or_else(|_| format!("{} (Unix seconds)", self.attempt.observed_at));
        let mut body =
            String::from("We noticed a login to your account that looked suspicious.\n\n");
        body.push_str(&format!("When: {when}\n"));
        body.push_str(&format!(
            "IP address: {}\n",
            sanitize_text(&self.attempt.ip, 64)
        ));
        body.push_str(&format!(
            "Location: {}\n",
            sanitize_text(&self.attempt.place(), 120)
        ));
        body.push_str(&format!(
            "Device: {}\n",
            sanitize_text(&self.attempt.device, 120)
        ));
        body.push_str(&format!("Risk score: {}/100\n", self.assessment.score));
        if self.assessment.reasons.is_empty() {
            body.push_str("Why: no reasons recorded.\n");
        } else {
            body.push_str("Why:\n");
            for reason in &self.assessment.reasons {
                body.push_str(&format!("- {}\n", sanitize_text(&reason.detail, 300)));
            }
        }
        body.push_str(
            "\nIf this was you, you can ignore this message. If it was not \
             you, change your password and review your account right away.\n",
        );
        body
    }
}

impl Mailable for SuspiciousLoginMail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject(self.subject())
            .text(self.body_text()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attempt::minimal_attempt_with;
    use crate::policy::{Assessment, RiskLevel};

    #[test]
    fn mail_body_lists_time_ip_location_device_and_reasons() {
        let mut attempt = minimal_attempt_with("user-1", "Chrome on macOS", "203.0.113.10");
        attempt.city = Some("Antwerp".to_string());
        attempt.country_code = Some("BE".to_string());
        let assessment = Assessment {
            attempt_id: Some(1),
            score: 65,
            level: Some(RiskLevel::Medium),
            reasons: vec![crate::attempt::Reason::new(
                "new_device",
                25,
                "new device: Chrome on macOS",
            )],
            blocked: false,
            assessed: true,
        };
        let mail = SuspiciousLoginMail::new(attempt, assessment);
        assert_eq!(mail.subject(), "Suspicious login to your account");
        let body = mail.body_text();
        assert!(body.contains("203.0.113.10"));
        assert!(body.contains("Antwerp, BE"));
        assert!(body.contains("Chrome on macOS"));
        assert!(body.contains("65/100"));
        assert!(body.contains("new device: Chrome on macOS"));
        assert!(body.contains("change your password"));
    }
}
