//! CLI errors: a message for the user and the process exit code.
//!
//! Exit codes are part of the command contract: `0` success, `1` a
//! problem the user can fix (unknown package, malformed manifest,
//! doctor findings), `2` command-line usage errors (clap's default).

use std::fmt;

/// An error that ends the command with a message and an exit code.
#[derive(Debug)]
pub struct Error {
    pub message: String,
    pub code: i32,
}

impl Error {
    /// A user-fixable problem (exit 1).
    pub fn user(message: impl Into<String>) -> Self {
        Error {
            message: message.into(),
            code: 1,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::user(format!("{e}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
