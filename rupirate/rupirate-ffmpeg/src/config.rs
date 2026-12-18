use std::time::Duration;

use laravel::config::Section;

use crate::error::Result;
use crate::settings::FfmpegSettings;

/// Configuration for the FFmpeg package, read from the environment.
///
/// Applications override the section in `src/config/` like any other
/// section. The defaults are safe for user uploads: local files
/// only, bounded time, bounded output.
#[derive(Debug, Clone, Section)]
pub struct FfmpegConfig {
    /// The `ffmpeg` binary: a name on `PATH` or a path.
    #[env("FFMPEG_BINARY", default = "ffmpeg")]
    pub ffmpeg_binary: String,

    /// The `ffprobe` binary: a name on `PATH` or a path.
    #[env("FFPROBE_BINARY", default = "ffprobe")]
    pub ffprobe_binary: String,

    /// How long one job may run before it is killed, in seconds.
    #[env("FFMPEG_TIMEOUT_SECONDS", default = 1800)]
    pub timeout_seconds: u64,

    /// The largest output one job may produce, in bytes. Checked
    /// while the job runs.
    #[env("FFMPEG_MAX_OUTPUT_BYTES", default = 2147483648)]
    pub max_output_bytes: u64,

    /// Encoder threads. `0` lets FFmpeg choose.
    #[env("FFMPEG_THREADS", default = 0)]
    pub threads: u32,

    /// Allow `https://` media inputs. Off by default; see
    /// [`FfmpegSettings::allow_remote_inputs`].
    #[env("FFMPEG_ALLOW_REMOTE_INPUTS", default = false)]
    pub allow_remote_inputs: bool,

    /// Fail the application boot when the binaries cannot run,
    /// instead of failing the first job. Turn this on in
    /// production so a missing FFmpeg install is a deploy error,
    /// not a user-facing one.
    #[env("FFMPEG_REQUIRE_BINARY", default = false)]
    pub require_binary: bool,
}

impl FfmpegConfig {
    /// Turn the section into validated settings.
    ///
    /// # Errors
    ///
    /// [`FfmpegError::Configuration`](crate::FfmpegError::Configuration)
    /// naming the setting that is out of range.
    pub fn settings(&self) -> Result<FfmpegSettings> {
        let settings = FfmpegSettings::new()
            .ffmpeg_binary(self.ffmpeg_binary.clone())
            .ffprobe_binary(self.ffprobe_binary.clone())
            .timeout(Duration::from_secs(self.timeout_seconds))
            .max_output_bytes(self.max_output_bytes)
            .threads(self.threads)
            .allow_remote_inputs(self.allow_remote_inputs);
        settings.validate()?;
        Ok(settings)
    }
}
