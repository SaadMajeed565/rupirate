use std::fmt;

/// Where in the SMTP conversation a failure happened.
///
/// The stage decides whether a retry is safe: anything before the
/// message body is accepted can be retried on a fresh connection,
/// while a failure after the terminating `.` may mean the server
/// accepted the message and the reply was lost, so it is never
/// retried automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The settings themselves are invalid; nothing was attempted.
    Config,
    /// Connecting, the greeting, `EHLO`, or the TLS upgrade.
    Connect,
    /// The `AUTH` exchange.
    Auth,
    /// `MAIL FROM` or `RCPT TO`.
    Envelope,
    /// The `DATA` command, before the body was sent.
    Data,
    /// After the body and its terminating `.` were sent. The server
    /// may have accepted the message.
    Accepted,
}

/// What went wrong sending through SMTP.
///
/// Messages never contain the password: server replies are scrubbed
/// of the credentials (and their base64 forms) before they can reach
/// an error, because a hostile or broken server could echo them.
#[derive(Debug, Clone)]
pub struct SmtpError {
    message: String,
    stage: Stage,
    /// The SMTP reply code, when the server sent one.
    code: Option<u16>,
    /// Whether retrying the same message later could succeed
    /// (a 4xx reply, a timeout, a dropped connection before `DATA`).
    transient: bool,
}

impl SmtpError {
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            stage: Stage::Config,
            code: None,
            transient: false,
        }
    }

    pub(crate) fn new(stage: Stage, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            stage,
            code: None,
            transient: true,
        }
    }

    pub(crate) fn reply(stage: Stage, code: u16, text: &str, context: &str) -> Self {
        Self {
            message: format!("{context}: server replied {code} {text}"),
            stage,
            code: Some(code),
            // 4xx is "try again later" in SMTP; 5xx is permanent.
            transient: (400..500).contains(&code),
        }
    }

    pub(crate) fn permanent(stage: Stage, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            stage,
            code: None,
            transient: false,
        }
    }

    /// Where in the conversation the failure happened.
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.stage
    }

    /// The SMTP reply code, when the server sent one.
    #[must_use]
    pub const fn code(&self) -> Option<u16> {
        self.code
    }

    /// Whether retrying later could succeed. A queued email whose
    /// send fails transiently is worth another attempt; a permanent
    /// failure (bad credentials, rejected recipient) is not.
    #[must_use]
    pub const fn is_transient(&self) -> bool {
        self.transient
    }

    /// Whether the server may already have accepted the message, so
    /// an automatic retry could deliver it twice. True only when
    /// the reply after the message body was lost; an explicit
    /// refusal reply means the message was not delivered.
    #[must_use]
    pub const fn may_have_delivered(&self) -> bool {
        matches!(self.stage, Stage::Accepted) && self.code.is_none()
    }

    /// The HTTP status this error carries when it reaches the
    /// framework: 503 for a transient failure, 502 for a permanent
    /// one, so logs and queue handling can tell them apart.
    #[must_use]
    pub const fn status(&self) -> u16 {
        if self.transient {
            503
        } else {
            502
        }
    }
}

impl fmt::Display for SmtpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SmtpError {}

impl SmtpError {
    /// Carry this error into the framework, keeping its status:
    /// 503 when transient, 502 when permanent. The framework's
    /// blanket conversion would flatten both to 500.
    pub fn into_laravel_error(self) -> laravel::Error {
        let status = self.status();
        laravel::Error::new(status, self)
    }
}
