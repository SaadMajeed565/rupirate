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
        self.recorded.lock().expect("fake lock poisoned").clone()
    }

    /// How many messages were recorded.
    #[must_use]
    pub fn count(&self) -> usize {
        self.recorded.lock().expect("fake lock poisoned").len()
    }

    /// Forget every recorded message.
    pub fn clear(&self) {
        self.recorded.lock().expect("fake lock poisoned").clear();
    }
}

impl Transport for SmtpFake {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let envelope = Envelope::from_email(email).map_err(|e| e.into_laravel_error())?;
        let mime = email.to_mime().await?;
        self.recorded
            .lock()
            .expect("fake lock poisoned")
            .push(RecordedMessage { envelope, mime });
        Ok(SentMessage::default())
    }
}
