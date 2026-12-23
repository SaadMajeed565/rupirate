//! Thumbnails: still frames out of a video.
//!
//! This is the general-purpose version of the first-frame preview
//! `rupirate-medialibrary` renders for its conversions. The two
//! compose: medialibrary owns attaching media to models, this
//! package owns the frame extraction when you want a chosen
//! timestamp, size, format, or a sequence of frames.

use std::path::PathBuf;

use crate::error::{FfmpegError, OutputFile, Result};
use crate::ffmpeg::Ffmpeg;
use crate::paths::{remove_partial, validate_input, validate_output, MediaInput};
use crate::runner::{run, RunSpec};
use crate::transcode::format_seconds;

/// The still image format a thumbnail is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    /// PNG: lossless, larger.
    Png,
    /// JPEG: small, lossy. The usual thumbnail choice.
    Jpeg,
    /// WebP: small, modern browsers.
    WebP,
}

impl ImageFormat {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
            Self::WebP => &["webp"],
        }
    }

    fn encoder(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "mjpeg",
            Self::WebP => "libwebp",
        }
    }
}

/// Frame extraction for one input. Build it from
/// [`Ffmpeg::thumbnails`](crate::Ffmpeg::thumbnails).
pub struct Thumbnails {
    ffmpeg: Ffmpeg,
    input: MediaInput,
    width: Option<u32>,
    format: ImageFormat,
    quality: Option<u32>,
    overwrite: bool,
}

impl Thumbnails {
    pub(crate) fn new(ffmpeg: Ffmpeg, input: MediaInput) -> Self {
        Self {
            ffmpeg,
            input,
            width: None,
            format: ImageFormat::Jpeg,
            quality: None,
            overwrite: false,
        }
    }

    /// Scale frames to this width, keeping the aspect ratio. Widths
    /// are capped at 8192: a thumbnail wider than that is a poster,
    /// and an uncapped width is a memory attack through a crafted
    /// dimension. Without a width, frames keep the source size,
    /// capped at 1920 pixels wide.
    #[must_use]
    pub fn width(mut self, width: u32) -> Self {
        self.width = Some(width);
        self
    }

    /// The image format. Default [`ImageFormat::Jpeg`].
    #[must_use]
    pub fn format(mut self, format: ImageFormat) -> Self {
        self.format = format;
        self
    }

    /// JPEG/WebP quality, 1 to 100. Ignored for PNG.
    #[must_use]
    pub fn quality(mut self, quality: u32) -> Self {
        self.quality = Some(quality);
        self
    }

    /// Replace existing output files. Off by default.
    #[must_use]
    pub fn overwrite(mut self, overwrite: bool) -> Self {
        self.overwrite = overwrite;
        self
    }

    fn validate(&self) -> Result<()> {
        if let Some(width) = self.width {
            if !(16..=8192).contains(&width) {
                return Err(FfmpegError::config(
                    "thumbnail width must be between 16 and 8192",
                ));
            }
        }
        if let Some(quality) = self.quality {
            if !(1..=100).contains(&quality) {
                return Err(FfmpegError::config(
                    "thumbnail quality must be between 1 and 100",
                ));
            }
        }
        Ok(())
    }

    fn scale_filter(&self) -> String {
        match self.width {
            // Cap the proportional side too: an extreme aspect
            // ratio must not allocate an unbounded frame.
            Some(width) => format!("scale={width}:'trunc(min(16384,ih*{width}/iw)/2)*2'"),
            None => "scale='min(1920,iw)':'trunc(min(16384,ih*min(1920,iw)/iw)/2)*2'".to_string(),
        }
    }

    fn quality_args(&self) -> Vec<String> {
        let Some(quality) = self.quality else {
            return Vec::new();
        };
        match self.format {
            // FFmpeg's JPEG qscale runs 2 (best) to 31 (worst).
            ImageFormat::Jpeg => {
                let qscale = 31 - (quality * 29 / 100);
                vec!["-q:v".into(), qscale.max(2).to_string()]
            }
            ImageFormat::WebP => vec!["-quality".into(), quality.to_string()],
            ImageFormat::Png => Vec::new(),
        }
    }

    /// Capture one frame at `at_seconds` into `output`.
    ///
    /// Seeking happens before decoding, so capturing from a long
    /// video is fast. A timestamp past the end of the video is an
    /// error naming that, not an empty file.
    ///
    /// # Errors
    ///
    /// The usual validation, binary, timeout, and FFmpeg failure
    /// errors. Partial output is removed on failure.
    pub fn capture(&self, at_seconds: f64, output: impl Into<PathBuf>) -> Result<OutputFile> {
        self.validate()?;
        if !at_seconds.is_finite() || at_seconds < 0.0 || at_seconds > 604_800.0 {
            return Err(FfmpegError::config(
                "the thumbnail timestamp must be between 0 and 604800 seconds",
            ));
        }
        let input = validate_input(&self.input, self.ffmpeg.settings.allow_remote_inputs)?;
        let output = validate_output(
            &output.into(),
            self.format.extensions(),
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
            "-max_pixels".into(),
            "268435456".into(),
            "-ss".into(),
            format_seconds(at_seconds),
            "-i".into(),
            input.argument(),
            "-frames:v".into(),
            "1".into(),
            "-vf".into(),
            self.scale_filter(),
            "-c:v".into(),
            self.format.encoder().into(),
        ];
        args.extend(self.quality_args());
        args.push(if self.overwrite {
            "-y".into()
        } else {
            "-n".into()
        });
        args.push(output.to_string_lossy().into_owned());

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
            None,
        );
        match result {
            Ok(_) => {
                let bytes = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
                if bytes == 0 {
                    remove_partial(&output);
                    return Err(FfmpegError::input(format!(
                        "no frame at {at_seconds} seconds; the timestamp is past the end of the video"
                    )));
                }
                Ok(OutputFile {
                    path: output,
                    bytes,
                })
            }
            Err(error) => {
                remove_partial(&output);
                Err(error)
            }
        }
    }

    /// Capture a sequence of frames, one every `every_seconds`,
    /// into files named by `pattern`.
    ///
    /// The pattern is a path whose file name contains exactly one
    /// `%0Nd` placeholder (N from 1 to 6), such as
    /// `frames/frame-%04d.jpg`. At most `max_frames` frames are
    /// written (1 to 10000), so a long video cannot fill the disk
    /// one frame at a time. The frames written are returned in
    /// order.
    ///
    /// # Errors
    ///
    /// The usual errors, plus a configuration error for a pattern
    /// without exactly one valid placeholder.
    pub fn sequence(
        &self,
        every_seconds: f64,
        pattern: impl Into<PathBuf>,
        max_frames: u32,
    ) -> Result<Vec<OutputFile>> {
        self.validate()?;
        if !every_seconds.is_finite() || every_seconds <= 0.0 || every_seconds > 86_400.0 {
            return Err(FfmpegError::config(
                "the frame interval must be above 0 and at most 86400 seconds",
            ));
        }
        if !(1..=10_000).contains(&max_frames) {
            return Err(FfmpegError::config(
                "max_frames must be between 1 and 10000",
            ));
        }
        let pattern = pattern.into();
        let (prefix, digits, suffix) = split_pattern(&pattern)?;
        let input = validate_input(&self.input, self.ffmpeg.settings.allow_remote_inputs)?;
        // Validate the directory and the first frame's name through
        // the same output rules as a single capture. The pattern
        // itself is rebuilt from the validated parent, so the
        // placeholder cannot smuggle a path segment.
        let first = pattern.with_file_name(format!("{prefix}{:0digits$}{suffix}", 1));
        let first = validate_output(&first, self.format.extensions(), self.overwrite, &input)?;
        let parent = first
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        // Refuse up front when any frame slot is taken, so a failed
        // run never deletes frames that existed before it.
        let pre_existing = existing_frame_paths(&parent, &prefix, digits, &suffix, max_frames);
        if !self.overwrite {
            if let Some(frame) = pre_existing.first() {
                return Err(FfmpegError::output(format!(
                    "frame `{}` already exists; enable overwrite to replace it",
                    frame.display()
                )));
            }
        }
        let pattern_arg = parent
            .join(format!("{prefix}%0{digits}d{suffix}"))
            .to_string_lossy()
            .into_owned();

        let mut args: Vec<String> = vec![
            "-hide_banner".into(),
            "-v".into(),
            "error".into(),
            "-nostdin".into(),
            "-protocol_whitelist".into(),
            input.protocol_whitelist().into(),
            "-max_pixels".into(),
            "268435456".into(),
            "-i".into(),
            input.argument(),
            "-vf".into(),
            format!(
                "fps=1/{},{}",
                format_seconds(every_seconds),
                self.scale_filter()
            ),
            "-frames:v".into(),
            max_frames.to_string(),
            "-c:v".into(),
            self.format.encoder().into(),
        ];
        args.extend(self.quality_args());
        args.push(if self.overwrite {
            "-y".into()
        } else {
            "-n".into()
        });
        args.push(pattern_arg);

        let result = run(
            RunSpec {
                program: "ffmpeg",
                binary: &self.ffmpeg.settings.ffmpeg_binary,
                args,
                timeout: self.ffmpeg.settings.timeout,
                capped_output: Some(&parent),
                max_output_bytes: self.ffmpeg.settings.max_output_bytes,
                secrets: input.secrets(),
            },
            None,
        );
        if let Err(error) = result {
            // Remove the frames this run wrote; frames that existed
            // before it (only possible with overwrite) and files
            // with other names are untouched.
            for frame in collect_frames(&parent, &prefix, digits, &suffix, max_frames) {
                if !pre_existing.contains(&frame.path) {
                    remove_partial(&frame.path);
                }
            }
            return Err(error);
        }
        let frames = collect_frames(&parent, &prefix, digits, &suffix, max_frames);
        if frames.is_empty() {
            return Err(FfmpegError::input(
                "no frames were captured; the input may have no video stream",
            ));
        }
        Ok(frames)
    }
}

/// Split `frame-%04d.jpg` into (`frame-`, 4, `.jpg`), refusing
/// anything that is not exactly one `%0Nd` placeholder in the file
/// name. A `%` anywhere else, or a placeholder in a directory
/// segment, is refused: FFmpeg's pattern language must not become a
/// path language.
fn split_pattern(pattern: &std::path::Path) -> Result<(String, usize, String)> {
    let bad = || {
        FfmpegError::config(
            "the frame pattern file name must contain exactly one %0Nd placeholder, such as frame-%04d.jpg",
        )
    };
    let file_name = pattern
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(bad)?;
    if pattern
        .parent()
        .map(|parent| parent.to_string_lossy().contains('%'))
        .unwrap_or(false)
    {
        return Err(bad());
    }
    let Some(start) = file_name.find('%') else {
        return Err(bad());
    };
    let rest = &file_name[start + 1..];
    let Some(after_zero) = rest.strip_prefix('0') else {
        return Err(bad());
    };
    let digit_len = after_zero
        .chars()
        .take_while(char::is_ascii_digit)
        .map(char::len_utf8)
        .sum::<usize>();
    let digit_text = &after_zero[..digit_len];
    if digit_text.is_empty() || !after_zero[digit_len..].starts_with('d') {
        return Err(bad());
    }
    let digits: usize = digit_text.parse().map_err(|_| bad())?;
    if !(1..=6).contains(&digits) {
        return Err(bad());
    }
    let suffix = &rest[1 + digit_text.len() + 1..];
    if suffix.contains('%') || file_name[..start].contains('%') {
        return Err(bad());
    }
    Ok((file_name[..start].to_string(), digits, suffix.to_string()))
}

/// Every frame slot that already holds a file, contiguous or not.
fn existing_frame_paths(
    parent: &std::path::Path,
    prefix: &str,
    digits: usize,
    suffix: &str,
    max_frames: u32,
) -> Vec<PathBuf> {
    (1..=max_frames)
        .map(|index| parent.join(format!("{prefix}{index:0digits$}{suffix}")))
        .filter(|path| path.symlink_metadata().is_ok())
        .collect()
}

fn collect_frames(
    parent: &std::path::Path,
    prefix: &str,
    digits: usize,
    suffix: &str,
    max_frames: u32,
) -> Vec<OutputFile> {
    let mut frames = Vec::new();
    for index in 1..=max_frames {
        let path = parent.join(format!("{prefix}{index:0digits$}{suffix}"));
        match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() && metadata.len() > 0 => {
                frames.push(OutputFile {
                    path,
                    bytes: metadata.len(),
                });
            }
            _ => break,
        }
    }
    frames
}
