use std::fmt;

/// Why a code could not be generated.
///
/// Messages describe the rule that was broken, never the content
/// itself: a QR payload can be a Wi-Fi password or a signed URL, and
/// it does not belong in an error response or a log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodesError {
    message: String,
    status: u16,
}

impl CodesError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: 400,
        }
    }

    /// A failure of the package configuration, not of the request:
    /// the signed route answers `500`.
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: 500,
        }
    }

    /// A signature that does not match: the signed route answers
    /// `403`.
    pub(crate) fn forbidden(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: 403,
        }
    }

    /// The HTTP status this error maps to when the signed image
    /// route serves it: `400` for a bad request shape, `403` for a
    /// bad signature, `500` for a misconfigured package.
    pub fn status(&self) -> u16 {
        self.status
    }
}

impl fmt::Display for CodesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CodesError {}

pub(crate) type Result<T> = std::result::Result<T, CodesError>;
