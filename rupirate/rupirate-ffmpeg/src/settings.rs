use std::time::Duration;

use crate::error::{FfmpegError, Result};

/// How this package runs the FFmpeg binaries.
///
/// Build one directly when you want a second configuration (a
/// different binary, tighter limits for user uploads), or let
/// [`FfmpegConfig`](crate::FfmpegConfig) build the application's
/// default from the environment.
///
/// The defaults are chosen for safety over convenience: inputs are
/// local files only, every job has a timeout, and output size is
/// capped while the job runs, not after it fills the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegSettings {
    pub(crate) ffmpeg_binary: String,
    pub(crate) ffprobe_binary: String,
    pub(crate) timeout: Duration,
    pub(crate) max_output_bytes: u64,
    pub(crate) threads: u32,
    pub(crate) allow_remote_inputs: bool,
}

impl Default for FfmpegSettings {
    fn default() -> Self {
        Self {
            ffmpeg_binary: "ffmpeg".to_string(),
            ffprobe_binary: "ffprobe".to_string(),
            timeout: Duration::from_secs(1800),
            max_output_bytes: 2 * 1024 * 1024 * 1024,
            threads: 0,
            allow_remote_inputs: false,
        }
    }
}

impl FfmpegSettings {
    /// The defaults: `ffmpeg` and `ffprobe` from `PATH`, a 30 minute
    /// timeout, a 2 GiB output cap, automatic thread count, and
    /// local-file inputs only.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The `ffmpeg` binary: a name looked up on `PATH`, or a path.
    /// The value is executed directly, never through a shell, so
    /// shell metacharacters in it are inert; control characters are
    /// refused by [`validate`](Self::validate).
    #[must_use]
    pub fn ffmpeg_binary(mut self, binary: impl Into<String>) -> Self {
        self.ffmpeg_binary = binary.into();
        self
    }

    /// The `ffprobe` binary. See
    /// [`ffmpeg_binary`](Self::ffmpeg_binary).
    #[must_use]
    pub fn ffprobe_binary(mut self, binary: impl Into<String>) -> Self {
        self.ffprobe_binary = binary.into();
        self
    }

    /// How long one job may run before it is killed. Between 1
    /// second and 24 hours.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The largest output one job may produce, in bytes. Checked
    /// while the job runs; a job that crosses the cap is killed and
    /// its partial output removed. At least 1024.
    #[must_use]
    pub fn max_output_bytes(mut self, bytes: u64) -> Self {
        self.max_output_bytes = bytes;
        self
    }

    /// Encoder threads passed as `-threads`. `0` lets FFmpeg choose.
    /// At most 256.
    #[must_use]
    pub fn threads(mut self, threads: u32) -> Self {
        self.threads = threads;
        self
    }

    /// Allow `https://` inputs through
    /// [`MediaInput::remote`](crate::MediaInput::remote). Off by
    /// default: a media URL is a server-side request forgery vector,
    /// so turning this on is a deliberate decision. Even when on,
    /// only `https` URLs without credentials and without a private,
    /// loopback, or link-local host are accepted, and FFmpeg's
    /// protocol whitelist is widened only to the protocols an
    /// `https` fetch needs. Hostnames are not resolved by this
    /// package, so a public name that resolves to a private address
    /// is not caught here; put egress rules on the host if that
    /// matters to you.
    #[must_use]
    pub fn allow_remote_inputs(mut self, allow: bool) -> Self {
        self.allow_remote_inputs = allow;
        self
    }

    /// Check every setting, naming the first one that is wrong.
    ///
    /// # Errors
    ///
    /// [`FfmpegError::Configuration`] for an empty or
    /// control-character binary name, a timeout outside 1 second to
    /// 24 hours, an output cap under 1024 bytes, or more than 256
    /// threads.
    pub fn validate(&self) -> Result<()> {
        for (name, binary) in [
            ("ffmpeg_binary", &self.ffmpeg_binary),
            ("ffprobe_binary", &self.ffprobe_binary),
        ] {
            if binary.trim().is_empty() {
                return Err(FfmpegError::config(format!("{name} must not be empty")));
            }
            if binary.chars().any(char::is_control) {
                return Err(FfmpegError::config(format!(
                    "{name} must not contain control characters"
                )));
            }
        }
        if self.timeout < Duration::from_secs(1) || self.timeout > Duration::from_secs(86_400) {
            return Err(FfmpegError::config(
                "timeout must be between 1 second and 24 hours",
            ));
        }
        if self.max_output_bytes < 1024 {
            return Err(FfmpegError::config(
                "max_output_bytes must be at least 1024",
            ));
        }
        if self.threads > 256 {
            return Err(FfmpegError::config("threads must be at most 256"));
        }
        Ok(())
    }
}
