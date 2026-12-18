//! SMTP — an SMTP mail transport for Laravel Rust.
//!
//! The framework sends mail through Resend, Amazon SES, the log, or
//! a transport of your own. This package is that transport for SMTP,
//! the driver Laravel PHP ships in core: register
//! [`SmtpServiceProvider`], set `MAIL_MAILER=smtp` and the `MAIL_*`
//! variables, and every `mail::to(..).send(..)` goes through your
//! SMTP server.
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate::smtp::SmtpServiceProvider);
//! })
//! ```
//!
//! ```text
//! MAIL_MAILER=smtp
//! MAIL_HOST=smtp.example.com
//! MAIL_PORT=587
//! MAIL_USERNAME=postmaster@example.com
//! MAIL_PASSWORD=secret
//! MAIL_ENCRYPTION=tls
//! ```
//!
//! The pieces, one concept per type:
//!
//! - [`SmtpServiceProvider`] — wires the package into an application.
//! - [`SmtpConfig`] — the `MAIL_*` environment section.
//! - [`SmtpSettings`] — one server's settings, for a mailer of its
//!   own; [`TlsMode`], [`AuthMechanism`], and [`Credentials`] are its
//!   parts.
//! - [`SmtpMailer`] — registration helpers for the `smtp` driver.
//! - [`SmtpTransport`] — the transport itself, including raw-MIME
//!   sending outside the framework mail flow.
//! - [`Envelope`] — who a message is from and delivered to, blind
//!   copies included.
//! - [`SmtpError`] — failures, with the stage they happened at and
//!   whether a retry is safe. Messages never contain the password.
//! - [`SmtpFake`] — a recording transport for tests.
//!
//! TLS is a requirement, never a preference: `MAIL_ENCRYPTION=tls`
//! fails when the server does not offer `STARTTLS`, and credentials
//! are refused over plaintext to a non-loopback host unless you
//! explicitly allow it. A downgrade attack gets an error, not your
//! password.

pub mod config;
pub mod envelope;
pub mod error;
pub mod fake;
pub mod mailer;
pub mod provider;
pub mod settings;
pub mod transport;

mod client;

pub use config::SmtpConfig;
pub use envelope::{Envelope, MAX_RECIPIENTS};
pub use error::{SmtpError, Stage};
pub use fake::{RecordedMessage, SmtpFake};
pub use mailer::SmtpMailer;
pub use provider::SmtpServiceProvider;
pub use settings::{AuthMechanism, Credentials, SmtpSettings, TlsMode};
pub use transport::SmtpTransport;
