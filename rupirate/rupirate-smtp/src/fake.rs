use std::sync::Mutex;

use laravel::mail::{Email, SentMessage, Transport};

use crate::envelope::Envelope;

/// One message a [`SmtpFake`] recorded instead of sending.
#[derive(Debug, Clone)]
pub struct RecordedMessage {
    envelope: Envelope,
    mime: Vec<u8>,
}

impl RecordedMessage {
    /// Who the message was from and delivered to, blind copies
    /// included.
    #[must_use]
    pub const fn envelope(&self) -> &Envelope {
        &self.envelope
    }

    /// The raw MIME that would have been sent, with no `Bcc` header.
    #[must_use]
    pub fn mime(&self) -> &[u8] {
        &self.mime
    }

    /// The MIME as text, lossily decoded, for assertions.
    #[must_use]
    pub fn mime_text(&self) -> String {
        String::from_utf8_lossy(&self.mime).into_owned()
    }
}

/// A transport that records instead of sending, for tests.
///
/// The framework's own `mail::fake` already records rendered email;
/// reach for this when a test needs the SMTP-level view — the
/// envelope with blind copies, and the exact MIME — or when code
/// under test takes an [`SmtpTransport`](crate::SmtpTransport)-shaped
/// sender directly. Register it as a driver the same way:
///
/// ```ignore
/// app.mail().extend("smtp", |_app, _definition| async { Ok(SmtpFake::new()) });
/// ```
#[derive(Debug, Default)]
pub struct SmtpFake {
    recorded: Mutex<Vec<RecordedMessage>>,
}

impl SmtpFake {
    /// An empty fake.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every recorded message, in send order.
    #[must_use]
    pub fn recorded(&self) -> Vec<RecordedMessage> {
        self.recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// How many messages were recorded.
    #[must_use]
    pub fn count(&self) -> usize {
        self.recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Forget every recorded message.
    pub fn clear(&self) {
        self.recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

impl Transport for SmtpFake {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let envelope = Envelope::from_email(email).map_err(|e| e.into_laravel_error())?;
        let mime = email.to_mime().await?;
        self.recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(RecordedMessage { envelope, mime });
        Ok(SentMessage::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_fake_lock_recovers_instead_of_panicking() {
        let fake = SmtpFake::new();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = fake.recorded.lock().unwrap();
            panic!("poison the lock");
        }));
        assert_eq!(fake.count(), 0);
        fake.clear();
        assert!(fake.recorded().is_empty());
    }
}
