//! Transcoding: one typed builder per job.
//!
//! Codecs, containers, and presets are enums, sizes and bitrates
//! are validated numbers, and the argument vector is built here,
//! never assembled from caller strings. The one escape hatch,
//! [`Transcoder::extra_args`], refuses the flags that would undo
//! this package's guarantees (a second input, a wider protocol
//! whitelist, script filters, overwrite control).

use std::path::PathBuf;
use std::time::Instant;

use crate::error::{FfmpegError, OutputFile, Result};
use crate::ffmpeg::Ffmpeg;
use crate::paths::{remove_partial, validate_input, validate_output, MediaInput};
use crate::runner::{run, Progress, RunSpec};

/// The output container. The output file extension must match it,
/// so a job cannot write MP4 bytes into a `.png` name by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// MP4: H.264/H.265 video, AAC audio. The web default.
    Mp4,
    /// WebM: VP9 video, Opus audio.
    WebM,
    /// Matroska: almost any codec pair.
    Matroska,
    /// MOV: H.264/H.265 video, AAC audio.
    Mov,
    /// MP3 audio only.
    Mp3,
    /// M4A audio only (AAC).
    M4a,
    /// WAV audio only (PCM).
    Wav,
    /// Ogg audio only (Opus or Vorbis).
    Ogg,
    /// Animated GIF, video only.
    Gif,
}

impl Container {
    pub(crate) fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Mp4 => &["mp4", "m4v"],
            Self::WebM => &["webm"],
            Self::Matroska => &["mkv"],
            Self::Mov => &["mov"],
            Self::Mp3 => &["mp3"],
            Self::M4a => &["m4a"],
            Self::Wav => &["wav"],
            Self::Ogg => &["ogg", "opus"],
            Self::Gif => &["gif"],
        }
    }

    pub(crate) fn is_audio_only(self) -> bool {
        matches!(self, Self::Mp3 | Self::M4a | Self::Wav | Self::Ogg)
    }
}

/// The video encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    /// H.264 (`libx264`). Plays everywhere.
    H264,
    /// H.265 (`libx265`). Smaller files, slower encodes.
    H265,
    /// VP9 (`libvpx-vp9`). The WebM codec.
    Vp9,
    /// Copy the video stream without re-encoding. Fast and lossless;
    /// resizing, frame-rate, and quality options do not apply.
    Copy,
    /// No video in the output.
    None,
}

impl VideoCodec {
    fn encoder(self) -> Option<&'static str> {
        match self {
            Self::H264 => Some("libx264"),
            Self::H265 => Some("libx265"),
            Self::Vp9 => Some("libvpx-vp9"),
            Self::Copy => Some("copy"),
            Self::None => None,
        }
    }
}

/// The audio encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    /// AAC. The MP4/MOV/M4A codec.
    Aac,
    /// Opus. The WebM/Ogg codec.
    Opus,
    /// MP3 (`libmp3lame`).
    Mp3,
    /// Vorbis (`libvorbis`), for Ogg.
    Vorbis,
    /// PCM 16-bit, for WAV.
    Pcm,
    /// Copy the audio stream without re-encoding.
    Copy,
    /// No audio in the output.
    None,
}

impl AudioCodec {
    fn encoder(self) -> Option<&'static str> {
        match self {
            Self::Aac => Some("aac"),
            Self::Opus => Some("libopus"),
            Self::Mp3 => Some("libmp3lame"),
            Self::Vorbis => Some("libvorbis"),
            Self::Pcm => Some("pcm_s16le"),
            Self::Copy => Some("copy"),
            Self::None => None,
        }
    }
}

/// The x264/x265 speed preset: slower is smaller at the same
/// quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// Fastest, largest files.
    Ultrafast,
    /// Very fast.
    Superfast,
    /// Fast.
    Veryfast,
    /// Faster.
    Faster,
    /// Fast-ish.
    Fast,
    /// The encoder default balance.
    Medium,
    /// Slow, smaller files.
    Slow,
    /// Slower.
    Slower,
    /// Slowest practical preset.
    Veryslow,
}

impl Preset {
    fn name(self) -> &'static str {
        match self {
            Self::Ultrafast => "ultrafast",
            Self::Superfast => "superfast",
            Self::Veryfast => "veryfast",
            Self::Faster => "faster",
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
            Self::Slower => "slower",
            Self::Veryslow => "veryslow",
        }
    }
}

/// A finished transcode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscodeOutcome {
    /// The file that was written.
    pub output: OutputFile,
    /// How long the job took, in milliseconds.
    pub elapsed_ms: u64,
}

/// One transcode job. Build it from
/// [`Ffmpeg::transcoder`](crate::Ffmpeg::transcoder), set the
/// options you need, then [`run`](Transcoder::run) it.
///
/// The defaults suit a web upload: MP4 with H.264 and AAC, metadata
/// stripped, faststart on. Every option is validated when the job
/// runs (and when you ask for [`args`](Transcoder::args)), so a bad
/// combination fails before FFmpeg starts, with the reason named.
pub struct Transcoder {
    pub(crate) ffmpeg: Ffmpeg,
    input: MediaInput,
    output: PathBuf,
    container: Container,
    video_codec: VideoCodec,
    audio_codec: AudioCodec,
    width: Option<u32>,
    height: Option<u32>,
    video_bitrate_kbps: Option<u32>,
    audio_bitrate_kbps: Option<u32>,
    crf: Option<u32>,
    preset: Option<Preset>,
    fps: Option<f64>,
    start_seconds: Option<f64>,
    duration_seconds: Option<f64>,
    audio_channels: Option<u32>,
    audio_sample_rate: Option<u32>,
    overwrite: bool,
    keep_metadata: bool,
    faststart: bool,
    metadata: Vec<(String, String)>,
    extra_args: Vec<String>,
    progress: Option<Box<dyn FnMut(Progress) + Send>>,
}

impl Transcoder {
    pub(crate) fn new(ffmpeg: Ffmpeg, input: MediaInput, output: PathBuf) -> Self {
        Self {
            ffmpeg,
            input,
            output,
            container: Container::Mp4,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            width: None,
            height: None,
            video_bitrate_kbps: None,
            audio_bitrate_kbps: None,
            crf: None,
            preset: None,
            fps: None,
            start_seconds: None,
            duration_seconds: None,
            audio_channels: None,
            audio_sample_rate: None,
            overwrite: false,
            keep_metadata: false,
            faststart: true,
            metadata: Vec::new(),
            extra_args: Vec::new(),
            progress: None,
        }
    }

    /// The output container. Default [`Container::Mp4`]. Changing
    /// the container does not change the codecs; pick a compatible
    /// pair (the job validates the combination).
    #[must_use]
    pub fn container(mut self, container: Container) -> Self {
        self.container = container;
        self
    }

    /// The video codec. Default [`VideoCodec::H264`].
    #[must_use]
    pub fn video_codec(mut self, codec: VideoCodec) -> Self {
        self.video_codec = codec;
        self
    }

    /// The audio codec. Default [`AudioCodec::Aac`].
    #[must_use]
    pub fn audio_codec(mut self, codec: AudioCodec) -> Self {
        self.audio_codec = codec;
        self
    }

    /// Resize to exactly `width` by `height`. Both must be even
    /// (the common codecs require it) and between 16 and 16384.
    /// Aspect ratio is not preserved; use
    /// [`fit_width`](Transcoder::fit_width) or
    /// [`fit_height`](Transcoder::fit_height) for that.
    #[must_use]
    pub fn resize(mut self, width: u32, height: u32) -> Self {
        self.width = Some(width);
        self.height = Some(height);
        self
    }

    /// Scale to this width, keeping the aspect ratio. The height is
    /// rounded to an even number.
    #[must_use]
    pub fn fit_width(mut self, width: u32) -> Self {
        self.width = Some(width);
        self.height = None;
        self
    }

    /// Scale to this height, keeping the aspect ratio. The width is
    /// rounded to an even number. This is the usual "720p" knob.
    #[must_use]
    pub fn fit_height(mut self, height: u32) -> Self {
        self.height = Some(height);
        self.width = None;
        self
    }

    /// Target video bitrate in kilobits per second, 8 to 200000.
    /// Mutually exclusive with [`crf`](Transcoder::crf) in practice;
    /// when both are set, both are passed and the encoder treats
    /// the bitrate as a cap.
    #[must_use]
    pub fn video_bitrate_kbps(mut self, kbps: u32) -> Self {
        self.video_bitrate_kbps = Some(kbps);
        self
    }

    /// Target audio bitrate in kilobits per second, 8 to 512.
    #[must_use]
    pub fn audio_bitrate_kbps(mut self, kbps: u32) -> Self {
        self.audio_bitrate_kbps = Some(kbps);
        self
    }

    /// Constant quality (CRF): 0 to 51 for H.264/H.265, 0 to 63 for
    /// VP9. Lower is better quality and larger files. 23 is a sane
    /// H.264 default when you set one.
    #[must_use]
    pub fn crf(mut self, crf: u32) -> Self {
        self.crf = Some(crf);
        self
    }

    /// The x264/x265 speed preset.
    #[must_use]
    pub fn preset(mut self, preset: Preset) -> Self {
        self.preset = Some(preset);
        self
    }

    /// Output frame rate, 1 to 240.
    #[must_use]
    pub fn fps(mut self, fps: f64) -> Self {
        self.fps = Some(fps);
        self
    }

    /// Start this many seconds into the input (input seeking, so it
    /// is fast and lands on a keyframe boundary the decoder seeks
    /// from). At least 0.
    #[must_use]
    pub fn start_at(mut self, seconds: f64) -> Self {
        self.start_seconds = Some(seconds);
        self
    }

    /// Write at most this many seconds of media. Above 0.
    #[must_use]
    pub fn duration(mut self, seconds: f64) -> Self {
        self.duration_seconds = Some(seconds);
        self
    }

    /// Output audio channel count, 1 to 8.
    #[must_use]
    pub fn audio_channels(mut self, channels: u32) -> Self {
        self.audio_channels = Some(channels);
        self
    }

    /// Output audio sample rate in hertz, 8000 to 192000.
    #[must_use]
    pub fn audio_sample_rate(mut self, rate: u32) -> Self {
        self.audio_sample_rate = Some(rate);
        self
    }

    /// Replace the output file when it exists. Off by default: an
    /// existing file is an error, not a silent overwrite. A symlink
    /// at the output is refused either way.
    #[must_use]
    pub fn overwrite(mut self, overwrite: bool) -> Self {
        self.overwrite = overwrite;
        self
    }

    /// Keep the input's metadata tags. Off by default: uploads carry
    /// location and device tags you rarely want to republish.
    #[must_use]
    pub fn keep_metadata(mut self, keep: bool) -> Self {
        self.keep_metadata = keep;
        self
    }

    /// Move the MP4 index to the front of the file so playback can
    /// start before the download finishes. On by default; only
    /// applies to MP4 and MOV.
    #[must_use]
    pub fn faststart(mut self, faststart: bool) -> Self {
        self.faststart = faststart;
        self
    }

    /// Set one output metadata tag, such as `title`. Keys are
    /// lowercase letters, digits, and underscores; values are plain
    /// text without control characters, at most 512 characters.
    #[must_use]
    pub fn metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.push((key.into(), value.into()));
        self
    }

    /// Extra FFmpeg output options, for the encoder knob this
    /// builder does not model. This is an escape hatch, not the
    /// API: prefer the typed options.
    ///
    /// Refused, because they would undo this package's guarantees:
    /// `-i` (a second input), `-protocol_whitelist` and
    /// `-protocol_blacklist`, `-y` and `-n` (overwrite control),
    /// `-filter_script`, `-filter_complex_script`, and `-lavfi`
    /// (script-driven filters), `-f` (the container is typed), and
    /// any argument containing a URL or a control character. At most
    /// 32 arguments.
    #[must_use]
    pub fn extra_args(mut self, args: Vec<String>) -> Self {
        self.extra_args = args;
        self
    }

    /// Receive progress updates while the job runs. The callback
    /// runs on the calling thread between output polls.
    #[must_use]
    pub fn on_progress(mut self, callback: impl FnMut(Progress) + Send + 'static) -> Self {
        self.progress = Some(Box::new(callback));
        self
    }

    /// The validated argument vector this job will run, without the
    /// binary name. Useful for logging and for tests. Building it
    /// validates the input, the output, and every option.
    ///
    /// # Errors
    ///
    /// The same validation errors [`run`](Transcoder::run) returns
    /// before spawning FFmpeg.
    pub fn args(&self) -> Result<Vec<String>> {
        let (args, _) = self.build()?;
        Ok(args)
    }

    fn build(&self) -> Result<(Vec<String>, PathBuf)> {
        self.validate_options()?;
        let input = validate_input(&self.input, self.ffmpeg.settings.allow_remote_inputs)?;
        let output = validate_output(
            &self.output,
            self.container.extensions(),
            self.overwrite,
            &input,
        )?;

        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-v".into(),
            "error".into(),
            "-nostdin".into(),
            "-protocol_whitelist".into(),
            input.protocol_whitelist().into(),
        ];
        if self.ffmpeg.settings.threads > 0 {
            args.push("-threads".into());
            args.push(self.ffmpeg.settings.threads.to_string());
        }
        if let Some(start) = self.start_seconds {
            args.push("-ss".into());
            args.push(format_seconds(start));
        }
        args.push("-i".into());
        args.push(input.argument());
        if let Some(duration) = self.duration_seconds {
            args.push("-t".into());
            args.push(format_seconds(duration));
        }
        if !self.keep_metadata {
            args.push("-map_metadata".into());
            args.push("-1".into());
        }
        for (key, value) in &self.metadata {
            args.push("-metadata".into());
            args.push(format!("{key}={value}"));
        }

        match self.video_codec {
            VideoCodec::None => args.push("-vn".into()),
            codec => {
                args.push("-c:v".into());
                args.push(codec.encoder().unwrap_or("copy").into());
                if codec != VideoCodec::Copy {
                    if let Some(filter) = self.scale_filter() {
                        args.push("-vf".into());
                        args.push(filter);
                    }
                    if let Some(fps) = self.fps {
                        args.push("-r".into());
                        args.push(format_seconds(fps));
                    }
                    if let Some(kbps) = self.video_bitrate_kbps {
                        args.push("-b:v".into());
                        args.push(format!("{kbps}k"));
                    }
                    if let Some(crf) = self.crf {
                        args.push("-crf".into());
                        args.push(crf.to_string());
                        if codec == VideoCodec::Vp9 {
                            // VP9 constant quality needs a zero
                            // bitrate target alongside CRF.
                            args.push("-b:v".into());
                            args.push("0".into());
                        }
                    }
                    if let Some(preset) = self.preset {
                        if matches!(codec, VideoCodec::H264 | VideoCodec::H265) {
                            args.push("-preset".into());
                            args.push(preset.name().into());
                        }
                    }
                    if codec == VideoCodec::H264 {
                        // Broad player compatibility.
                        args.push("-pix_fmt".into());
                        args.push("yuv420p".into());
                    }
                }
            }
        }

        match self.audio_codec {
            AudioCodec::None => args.push("-an".into()),
            codec => {
                args.push("-c:a".into());
                args.push(codec.encoder().unwrap_or("copy").into());
                if codec != AudioCodec::Copy {
                    if let Some(kbps) = self.audio_bitrate_kbps {
                        args.push("-b:a".into());
                        args.push(format!("{kbps}k"));
                    }
                    if let Some(channels) = self.audio_channels {
                        args.push("-ac".into());
                        args.push(channels.to_string());
                    }
                    if let Some(rate) = self.audio_sample_rate {
                        args.push("-ar".into());
                        args.push(rate.to_string());
                    }
                }
            }
        }

        if self.faststart && matches!(self.container, Container::Mp4 | Container::Mov) {
            args.push("-movflags".into());
            args.push("+faststart".into());
        }
        args.extend(self.extra_args.iter().cloned());
        args.push("-progress".into());
        args.push("pipe:1".into());
        args.push(if self.overwrite {
            "-y".into()
        } else {
            "-n".into()
        });
        args.push(output.to_string_lossy().into_owned());
        Ok((args, output))
    }

    fn scale_filter(&self) -> Option<String> {
        match (self.width, self.height) {
            (Some(width), Some(height)) => Some(format!("scale={width}:{height}")),
            (Some(width), None) => Some(format!("scale={width}:-2")),
            (None, Some(height)) => Some(format!("scale=-2:{height}")),
            (None, None) => None,
        }
    }

    fn validate_options(&self) -> Result<()> {
        let bad = |message: &str| FfmpegError::config(message.to_string());
        // Container and codec compatibility, checked up front so the
        // error names the combination instead of FFmpeg's muxer.
        let video_ok = match self.container {
            Container::Mp4 | Container::Mov => {
                matches!(
                    self.video_codec,
                    VideoCodec::H264 | VideoCodec::H265 | VideoCodec::Copy | VideoCodec::None
                )
            }
            Container::WebM => matches!(
                self.video_codec,
                VideoCodec::Vp9 | VideoCodec::Copy | VideoCodec::None
            ),
            Container::Matroska | Container::Gif => true,
            Container::Mp3 | Container::M4a | Container::Wav | Container::Ogg => {
                self.video_codec == VideoCodec::None
            }
        };
        if !video_ok {
            return Err(bad(
                "the video codec does not fit the container; audio containers need VideoCodec::None, WebM needs VP9, MP4/MOV need H.264 or H.265",
            ));
        }
        let audio_ok = match self.container {
            Container::Mp4 | Container::Mov | Container::M4a => {
                matches!(
                    self.audio_codec,
                    AudioCodec::Aac | AudioCodec::Copy | AudioCodec::None
                )
            }
            Container::WebM => matches!(
                self.audio_codec,
                AudioCodec::Opus | AudioCodec::Copy | AudioCodec::None
            ),
            Container::Mp3 => matches!(
                self.audio_codec,
                AudioCodec::Mp3 | AudioCodec::Copy | AudioCodec::None
            ),
            Container::Wav => matches!(
                self.audio_codec,
                AudioCodec::Pcm | AudioCodec::Copy | AudioCodec::None
            ),
            Container::Ogg => matches!(
                self.audio_codec,
                AudioCodec::Opus | AudioCodec::Vorbis | AudioCodec::Copy | AudioCodec::None
            ),
            Container::Matroska => true,
            Container::Gif => self.audio_codec == AudioCodec::None,
        };
        if !audio_ok {
            return Err(bad(
                "the audio codec does not fit the container; GIF needs AudioCodec::None, MP4/MOV/M4A need AAC, WebM needs Opus",
            ));
        }
        if self.video_codec == VideoCodec::None && self.audio_codec == AudioCodec::None {
            return Err(bad("the job would write neither video nor audio"));
        }
        if self.container.is_audio_only() && self.audio_codec == AudioCodec::None {
            return Err(bad("an audio container needs an audio codec"));
        }
        for (name, dimension) in [("width", self.width), ("height", self.height)] {
            if let Some(dimension) = dimension {
                if !(16..=16_384).contains(&dimension) {
                    return Err(bad(&format!("{name} must be between 16 and 16384")));
                }
                if dimension % 2 != 0 {
                    return Err(bad(&format!("{name} must be even")));
                }
            }
        }
        if self.video_codec == VideoCodec::Copy
            && (self.width.is_some()
                || self.height.is_some()
                || self.crf.is_some()
                || self.video_bitrate_kbps.is_some()
                || self.fps.is_some())
        {
            return Err(bad(
                "VideoCodec::Copy cannot resize, change frame rate, or set quality; pick an encoder",
            ));
        }
        if let Some(kbps) = self.video_bitrate_kbps {
            if !(8..=200_000).contains(&kbps) {
                return Err(bad("video_bitrate_kbps must be between 8 and 200000"));
            }
        }
        if let Some(kbps) = self.audio_bitrate_kbps {
            if !(8..=512).contains(&kbps) {
                return Err(bad("audio_bitrate_kbps must be between 8 and 512"));
            }
        }
        if let Some(crf) = self.crf {
            let max = if self.video_codec == VideoCodec::Vp9 {
                63
            } else {
                51
            };
            if crf > max {
                return Err(bad(&format!(
                    "crf must be between 0 and {max} for this codec"
                )));
            }
            if !matches!(
                self.video_codec,
                VideoCodec::H264 | VideoCodec::H265 | VideoCodec::Vp9
            ) {
                return Err(bad("crf needs an H.264, H.265, or VP9 video codec"));
            }
            if self.video_codec == VideoCodec::Vp9 && self.video_bitrate_kbps.is_some() {
                return Err(bad(
                    "VP9 constant quality and a video bitrate conflict; set one of crf or video_bitrate_kbps",
                ));
            }
        }
        if let Some(fps) = self.fps {
            if !fps.is_finite() || !(1.0..=240.0).contains(&fps) {
                return Err(bad("fps must be between 1 and 240"));
            }
        }
        if let Some(start) = self.start_seconds {
            if !start.is_finite() || start < 0.0 || start > 604_800.0 {
                return Err(bad("start_at must be between 0 and 604800 seconds"));
            }
        }
        if let Some(duration) = self.duration_seconds {
            if !duration.is_finite() || duration <= 0.0 || duration > 604_800.0 {
                return Err(bad("duration must be above 0 and at most 604800 seconds"));
            }
        }
        if let Some(channels) = self.audio_channels {
            if !(1..=8).contains(&channels) {
                return Err(bad("audio_channels must be between 1 and 8"));
            }
        }
        if let Some(rate) = self.audio_sample_rate {
            if !(8_000..=192_000).contains(&rate) {
                return Err(bad("audio_sample_rate must be between 8000 and 192000"));
            }
        }
        for (key, value) in &self.metadata {
            if key.is_empty()
                || key.len() > 64
                || !key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            {
                return Err(bad(
                    "metadata keys must be lowercase letters, digits, and underscores",
                ));
            }
            if value.chars().count() > 512 || value.chars().any(char::is_control) {
                return Err(bad(
                    "metadata values must be plain text of at most 512 characters",
                ));
            }
        }
        validate_extra_args(&self.extra_args)?;
        Ok(())
    }

    /// Run the job. Blocking: call it from a queue job or
    /// `tokio::task::spawn_blocking`, not directly in a request
    /// handler.
    ///
    /// On failure, timeout, or output-cap breach, any partial output
    /// is removed, so a half-written file is never mistaken for a
    /// finished one.
    ///
    /// # Errors
    ///
    /// Validation errors before FFmpeg starts, then
    /// [`FfmpegError::BinaryNotFound`], [`FfmpegError::Timeout`],
    /// [`FfmpegError::OutputTooLarge`], or [`FfmpegError::Failed`]
    /// with FFmpeg's scrubbed stderr tail.
    pub fn run(mut self) -> Result<TranscodeOutcome> {
        let (args, output) = self.build()?;
        let input = validate_input(&self.input, self.ffmpeg.settings.allow_remote_inputs)?;
        let started = Instant::now();
        let result = run(
            RunSpec {
                program: "ffmpeg",
                binary: &self.ffmpeg.settings.ffmpeg_binary,
                args,
                timeout: self.ffmpeg.settings.timeout,
                capped_output: Some(&output),
                max_output_bytes: self.ffmpeg.settings.max_output_bytes,
                secrets: input.secrets(),
            },
            self.progress
                .as_deref_mut()
                .map(|callback| callback as &mut dyn FnMut(Progress)),
        );
        match result {
            Ok(_) => {
                let bytes = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                if bytes == 0 {
                    remove_partial(&output);
                    return Err(FfmpegError::Failed {
                        program: "ffmpeg",
                        exit_code: Some(0),
                        stderr_tail: "ffmpeg reported success but wrote no output".to_string(),
                    });
                }
                Ok(TranscodeOutcome {
                    output: OutputFile {
                        path: output,
                        bytes,
                    },
                    elapsed_ms: started.elapsed().as_millis() as u64,
                })
            }
            Err(error) => {
                remove_partial(&output);
                Err(error)
            }
        }
    }
}

/// The escape-hatch guard shared by the job builders.
pub(crate) fn validate_extra_args(args: &[String]) -> Result<()> {
    if args.len() > 32 {
        return Err(FfmpegError::config(
            "extra_args accepts at most 32 arguments",
        ));
    }
    const REFUSED: &[&str] = &[
        "-i",
        "-protocol_whitelist",
        "-protocol_blacklist",
        "-y",
        "-n",
        "-filter_script",
        "-filter_complex_script",
        "-lavfi",
        "-f",
        "-progress",
        "-nostdin",
        "-attach",
        "-dump_attachment",
    ];
    // Filters that read files named inside the filter graph. The
    // typed API scales; anything that opens a path is a second
    // input by another name.
    const FILE_FILTERS: &[&str] = &[
        "movie=",
        "amovie=",
        "subtitles=",
        "ass=",
        "textfile=",
        "lut3d=",
        "haldclut",
        "sendcmd=",
        "zmq=",
        "dnn_",
        "sr=",
        "ocr=",
    ];
    for arg in args {
        if arg.chars().any(char::is_control) {
            return Err(FfmpegError::config(
                "extra_args must not contain control characters",
            ));
        }
        if arg.contains("://") {
            return Err(FfmpegError::config(
                "extra_args must not contain URLs; remote media goes through MediaInput::remote",
            ));
        }
        // A bare path argument is a second output file as far as
        // FFmpeg is concerned, outside the validated output and its
        // size cap.
        if arg.starts_with('/') || arg.starts_with("./") || arg.starts_with("../") {
            return Err(FfmpegError::config(
                "extra_args must not contain file paths; the output is the typed argument",
            ));
        }
        if FILE_FILTERS.iter().any(|filter| arg.contains(filter)) {
            return Err(FfmpegError::config(
                "extra_args must not use filters that read files",
            ));
        }
        let flag = arg.split('=').next().unwrap_or("");
        if REFUSED.contains(&flag) {
            return Err(FfmpegError::config(format!(
                "extra_args must not contain {flag}; it would undo this package's input, protocol, or overwrite guarantees"
            )));
        }
    }
    Ok(())
}

/// Seconds for an FFmpeg argument, without scientific notation or
/// trailing noise.
pub(crate) fn format_seconds(seconds: f64) -> String {
    let text = format!("{seconds:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-0" {
        "0".to_string()
    } else {
        text.to_string()
    }
}
