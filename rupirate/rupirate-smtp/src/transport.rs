use std::sync::Mutex;

use laravel::mail::{Email, SentMessage, Transport};

use crate::client::SmtpClient;
use crate::envelope::Envelope;
use crate::error::SmtpError;
use crate::settings::SmtpSettings;

/// Sends the framework's rendered email through an SMTP server.
///
/// This is the transport the `smtp` mail driver builds. You rarely
/// construct it yourself — register
/// [`SmtpServiceProvider`](crate::SmtpServiceProvider), set
/// `MAIL_MAILER=smtp` and the `MAIL_*` variables, and send mail the
/// usual way. Construct it directly to send raw MIME outside the
/// framework mail flow, or in tests against a local server.
///
/// One connection is kept and reused across sends when
/// [`SmtpSettings::reuse_connections`] is on. Before a reuse the
/// connection is validated with `RSET`; a stale connection is
/// replaced transparently, but only when the failure happened before
/// the message body was accepted, so a retry can never deliver a
/// message twice. Concurrent sends each open their own connection;
/// one idle connection is kept pooled between sends.
pub struct SmtpTransport {
    settings: SmtpSettings,
    connection: Mutex<Option<SmtpClient>>,
}

impl SmtpTransport {
    /// Build a transport, validating the settings now so a bad host,
    /// credential, or TLS combination fails at startup instead of on
    /// the first send. No connection is opened yet.
    pub fn new(settings: SmtpSettings) -> Result<Self, SmtpError> {
        settings.validate()?;
        Ok(Self {
            settings,
            connection: Mutex::new(None),
        })
    }

    /// The settings this transport sends with.
    #[must_use]
    pub const fn settings(&self) -> &SmtpSettings {
        &self.settings
    }

    /// Send raw MIME with an explicit envelope, outside the
    /// framework mail flow. The MIME must be a complete RFC 5322
    /// message; it is dot-stuffed and CRLF-normalized on the wire.
    /// Returns the server's queue id when its reply names one.
    pub async fn send_raw(
        &self,
        envelope: &Envelope,
        mime: &[u8],
    ) -> Result<Option<String>, SmtpError> {
        if mime.len() > self.settings.message_byte_cap() {
            return Err(crate::error::SmtpError::permanent(
                crate::Stage::Data,
                format!(
                    "message is {} bytes; the configured cap is {} bytes",
                    mime.len(),
                    self.settings.message_byte_cap()
                ),
            ));
        }
        // The lock is held across the send: one connection carries
        // one transaction at a time. A std Mutex guard is not Send,
        // so the connection is taken out, used, and put back.
        let pooled = {
            let mut guard = self.connection.lock().expect("connection lock poisoned");
            guard.take()
        };
        let (result, client) = self.deliver(pooled, envelope, mime).await;
        if let Some(client) = client {
            let mut guard = self.connection.lock().expect("connection lock poisoned");
            // Another send may have pooled a connection meanwhile;
            // keep the first and close this one.
            if guard.is_none() && self.settings.reuses_connections() {
                *guard = Some(client);
            }
            // Otherwise the extra connection is dropped, which closes
            // the socket; the server sees a disconnect, not a QUIT.
        }
        result
    }

    /// Close the pooled connection, if any, with a polite `QUIT`.
    /// The next send reconnects.
    pub async fn close(&self) {
        let pooled = {
            let mut guard = self.connection.lock().expect("connection lock poisoned");
            guard.take()
        };
        if let Some(mut client) = pooled {
            client.quit().await;
        }
    }

    async fn deliver(
        &self,
        pooled: Option<SmtpClient>,
        envelope: &Envelope,
        mime: &[u8],
    ) -> (Result<Option<String>, SmtpError>, Option<SmtpClient>) {
        let mut reused = pooled.is_some();
        let mut client = match pooled {
            Some(mut client) => match client.reset().await {
                Ok(()) => client,
                Err(_) => {
                    // Stale pooled connection: nothing was sent on
                    // it for this message, so reconnecting is safe.
                    reused = false;
                    match SmtpClient::connect(&self.settings).await {
                        Ok(fresh) => fresh,
                        Err(error) => return (Err(error), None),
                    }
                }
            },
            None => match SmtpClient::connect(&self.settings).await {
                Ok(fresh) => fresh,
                Err(error) => return (Err(error), None),
            },
        };

        match client.send(envelope, mime).await {
            Ok(queue_id) => (Ok(queue_id), Some(client)),
            Err(error) => {
                // A failure on a reused connection before the body
                // was accepted may be a connection the server closed
                // while idle. Retry once on a fresh connection; the
                // stage check makes a duplicate delivery impossible.
                if reused && error.is_transient() && !error.may_have_delivered() {
                    match SmtpClient::connect(&self.settings).await {
                        Ok(mut fresh) => match fresh.send(envelope, mime).await {
                            Ok(queue_id) => return (Ok(queue_id), Some(fresh)),
                            Err(retry_error) => return (Err(retry_error), None),
                        },
                        Err(connect_error) => return (Err(connect_error), None),
                    }
                }
                (Err(error), None)
            }
        }
    }
}

impl Transport for SmtpTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let envelope = Envelope::from_email(email).map_err(|e| e.into_laravel_error())?;
        let mime = email.to_mime().await?;
        let queue_id = self
            .send_raw(&envelope, &mime)
            .await
            .map_err(|e| e.into_laravel_error())?;
        Ok(match queue_id {
            Some(id) => SentMessage::new(id),
            None => SentMessage::default(),
        })
    }
}

impl std::fmt::Debug for SmtpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpTransport")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}
