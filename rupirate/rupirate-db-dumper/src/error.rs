use thiserror::Error;

/// Errors that can occur while dumping a database.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DbDumperError {
    /// The dump binary could not be found or started.
    #[error("dump binary not found or not executable: {0}")]
    BinaryNotFound(String),
    /// The dump tool ran but exited with a non-zero status.
    #[error("dump failed with status {status}: {stderr}")]
    CommandFailed {
        /// The process exit status.
        status: std::process::ExitStatus,
        /// Anything the tool wrote to stderr.
        stderr: String,
    },
    /// A setting is invalid: an empty or option-like database or table
    /// name, a bad database URL, or two settings that conflict.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    /// The dump tool did not finish within the configured timeout
    /// and was killed.
    #[error("dump binary {binary} did not finish within {timeout:?} and was killed")]
    Timeout {
        /// The binary that timed out.
        binary: String,
        /// The timeout that was exceeded.
        timeout: std::time::Duration,
    },
    /// A plain I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
