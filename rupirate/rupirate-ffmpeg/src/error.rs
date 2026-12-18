use std::fmt;
use std::path::PathBuf;

/// Everything that can go wrong in this package.
///
/// Messages name the setting, path, or limit that failed. They never
/// contain credentials: a remote input URL is reported without its
/// userinfo and query, and FFmpeg's own stderr is scrubbed of the
/// input URL before it is attached to [`FfmpegError::Failed`].
#[derive(Debug, Clone, PartialEq)]
pub enum FfmpegError {
    /// A setting or builder option is invalid. The message says which
    /// one and what range it accepts.
    Configuration(String),
    /// The input file does not exist, is not a regular file, or a
    /// remote input was refused by policy.
    InvalidInput(String),
    /// The output path is unsafe or unusable: a symlink, a directory,
    /// the same file as the input, a missing parent, an extension
    /// that does not match the container, or an existing file without
    /// overwrite enabled.
    InvalidOutput(String),
    /// The configured binary could not be found. Install FFmpeg or
    /// point `FFMPEG_BINARY` / `FFPROBE_BINARY` at it.
    BinaryNotFound { binary: String },
    /// The configured binary exists but cannot be executed.
    BinaryNotExecutable { binary: String },
    /// The binary ran past the configured timeout and was killed.
    /// Any partial output was removed.
    Timeout { seconds: u64 },
    /// The output grew past the configured byte cap and the job was
    /// killed. Any partial output was removed.
    OutputTooLarge { limit_bytes: u64 },
    /// FFmpeg or FFprobe exited with a failure. `stderr_tail` is the
    /// last part of its stderr, control characters stripped and the
    /// input URL scrubbed.
    Failed {
        program: &'static str,
        exit_code: Option<i32>,
        stderr_tail: String,
    },
    /// FFprobe answered, but its output was not the JSON shape this
    /// package parses, or it was larger than the probe cap.
    MalformedProbeOutput,
    /// A filesystem operation outside the media job failed.
    Io {
        context: &'static str,
        message: String,
    },
}

impl FfmpegError {
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self::Configuration(message.into())
    }

    pub(crate) fn input(message: impl Into<String>) -> Self {
        Self::InvalidInput(message.into())
    }

    pub(crate) fn output(message: impl Into<String>) -> Self {
        Self::InvalidOutput(message.into())
    }

    pub(crate) fn io(context: &'static str, error: &std::io::Error) -> Self {
        Self::Io {
            context,
            message: error.to_string(),
        }
    }

    /// Whether retrying the same job could plausibly succeed: a
    /// timeout or an oversized output might pass with different
    /// limits, a missing binary or a bad path will not fix itself.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Timeout { .. } | Self::OutputTooLarge { .. })
    }

    /// The HTTP status this error maps to when it reaches a handler:
    /// 422 for input the caller chose badly, 503 when the server is
    /// missing its FFmpeg install, 500 for the rest.
    #[must_use]
    pub fn status(&self) -> u16 {
        match self {
            Self::Configuration(_)
            | Self::InvalidInput(_)
            | Self::InvalidOutput(_)
            | Self::OutputTooLarge { .. } => 422,
            Self::BinaryNotFound { .. } | Self::BinaryNotExecutable { .. } => 503,
            Self::Timeout { .. } => 504,
            Self::Failed { .. } | Self::MalformedProbeOutput | Self::Io { .. } => 500,
        }
    }

    /// Turn this error into the framework error type, keeping the
    /// status from [`status`](Self::status).
    pub fn into_laravel_error(self) -> laravel::Error {
        let status = self.status();
        laravel::Error::new(status, self)
    }
}

impl fmt::Display for FfmpegError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(message)
            | Self::InvalidInput(message)
            | Self::InvalidOutput(message) => write!(f, "{message}"),
            Self::BinaryNotFound { binary } => write!(
                f,
                "the `{binary}` binary was not found; install FFmpeg or set FFMPEG_BINARY/FFPROBE_BINARY"
            ),
            Self::BinaryNotExecutable { binary } => {
                write!(f, "the `{binary}` binary exists but cannot be executed")
            }
            Self::Timeout { seconds } => {
                write!(f, "the media job ran past its {seconds} second timeout and was killed")
            }
            Self::OutputTooLarge { limit_bytes } => write!(
                f,
                "the media job output grew past the {limit_bytes} byte limit and was killed"
            ),
            Self::Failed {
                program,
                exit_code,
                stderr_tail,
            } => {
                let code = exit_code.map_or_else(
                    || "a signal".to_string(),
                    |code| format!("exit code {code}"),
                );
                if stderr_tail.is_empty() {
                    write!(f, "{program} failed with {code}")
                } else {
                    write!(f, "{program} failed with {code}: {stderr_tail}")
                }
            }
            Self::MalformedProbeOutput => {
                write!(f, "ffprobe returned output this package cannot parse")
            }
            Self::Io { context, message } => write!(f, "{context}: {message}"),
        }
    }
}

impl std::error::Error for FfmpegError {}

/// Shorthand used across the crate.
pub type Result<T> = std::result::Result<T, FfmpegError>;

/// A finished job's output file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    /// The absolute path that was written.
    pub path: PathBuf,
    /// Its size in bytes when the job finished.
    pub bytes: u64,
}
