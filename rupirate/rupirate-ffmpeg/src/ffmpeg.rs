use std::path::PathBuf;
use std::time::Duration;

use crate::error::{FfmpegError, Result};
use crate::hls::HlsStream;
use crate::paths::MediaInput;
use crate::runner::{run, RunSpec};
use crate::settings::FfmpegSettings;
use crate::thumbnail::Thumbnails;
use crate::transcode::Transcoder;

/// The entry point: validated settings plus the job builders.
///
/// Register [`FfmpegServiceProvider`](crate::FfmpegServiceProvider)
/// and resolve this from the container, or build one directly with
/// [`Ffmpeg::new`] / [`Ffmpeg::from_settings`] outside an
/// application (a queue worker script, a test).
///
/// Jobs are blocking calls to the `ffmpeg` binary. Run them from
/// queue jobs or `tokio::task::spawn_blocking`.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    pub(crate) settings: FfmpegSettings,
}

impl Default for Ffmpeg {
    fn default() -> Self {
        Self::new()
    }
}

impl Ffmpeg {
    /// The default settings: binaries from `PATH`, local inputs
    /// only, bounded time and output.
    #[must_use]
    pub fn new() -> Self {
        Self {
            settings: FfmpegSettings::default(),
        }
    }

    /// Custom settings, validated now so a bad limit fails here
    /// rather than inside the first job.
    ///
    /// # Errors
    ///
    /// [`FfmpegError::Configuration`] for invalid settings.
    pub fn from_settings(settings: FfmpegSettings) -> Result<Self> {
        settings.validate()?;
        Ok(Self { settings })
    }

    /// The settings this instance runs with.
    #[must_use]
    pub fn settings(&self) -> &FfmpegSettings {
        &self.settings
    }

    /// The `ffmpeg` version line, such as `ffmpeg version 6.1.1`.
    /// This is also the honest binary check: a missing binary is
    /// [`FfmpegError::BinaryNotFound`], naming the configured name,
    /// never a vague spawn failure.
    ///
    /// # Errors
    ///
    /// [`FfmpegError::BinaryNotFound`] or
    /// [`FfmpegError::BinaryNotExecutable`] when the binary cannot
    /// run.
    pub fn version(&self) -> Result<String> {
        self.binary_version("ffmpeg", &self.settings.ffmpeg_binary)
    }

    /// The `ffprobe` version line. See [`version`](Ffmpeg::version).
    ///
    /// # Errors
    ///
    /// The same binary errors as [`version`](Ffmpeg::version).
    pub fn probe_version(&self) -> Result<String> {
        self.binary_version("ffprobe", &self.settings.ffprobe_binary)
    }

    fn binary_version(&self, program: &'static str, binary: &str) -> Result<String> {
        let output = run(
            RunSpec {
                program,
                binary,
                args: vec!["-version".to_string()],
                timeout: Duration::from_secs(10),
                capped_output: None,
                max_output_bytes: self.settings.max_output_bytes,
                secrets: Vec::new(),
            },
            None,
        )?;
        let text = String::from_utf8_lossy(&output.stdout);
        let first_line = text.lines().next().unwrap_or("").trim();
        if first_line.is_empty() {
            return Err(FfmpegError::Failed {
                program,
                exit_code: Some(0),
                stderr_tail: format!("`{binary} -version` printed nothing"),
            });
        }
        Ok(first_line
            .chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect())
    }

    /// Start a transcode job from `input` to `output`.
    pub fn transcoder(
        &self,
        input: impl Into<MediaInput>,
        output: impl Into<PathBuf>,
    ) -> Transcoder {
        Transcoder::new(self.clone(), input.into(), output.into())
    }

    /// Start frame extraction from `input`.
    pub fn thumbnails(&self, input: impl Into<MediaInput>) -> Thumbnails {
        Thumbnails::new(self.clone(), input.into())
    }

    /// Start an HLS export of `input` into `output_dir`.
    pub fn hls(&self, input: impl Into<MediaInput>, output_dir: impl Into<PathBuf>) -> HlsStream {
        HlsStream::new(self.clone(), input.into(), output_dir.into())
    }
}
