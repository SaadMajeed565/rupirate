//! Probing: what is inside a media file, from FFprobe.
//!
//! Metadata inside a media file is attacker-controlled when the
//! file came from an upload, so parsing is defensive: the JSON is
//! size-capped before it is parsed, stream and tag counts are
//! capped, strings are stripped of control characters and truncated,
//! and numbers are clamped to finite, sane ranges. A hostile file
//! gets a bounded [`MediaProbe`], never a memory or log flood.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::error::{FfmpegError, Result};
use crate::ffmpeg::Ffmpeg;
use crate::paths::{validate_input, MediaInput};
use crate::runner::{run, RunSpec};

/// The most streams a probe reports. Real files have a handful; a
/// crafted file claiming thousands is truncated, not trusted.
pub const MAX_STREAMS: usize = 64;

/// The most metadata tags a probe reports.
pub const MAX_TAGS: usize = 32;

/// What a stream carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    /// Moving pictures.
    Video,
    /// Sound.
    Audio,
    /// Subtitles or captions.
    Subtitle,
    /// Anything else FFprobe names.
    Other,
}

/// One stream inside a media file.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamInfo {
    /// The stream index inside the container.
    pub index: u32,
    /// Video, audio, subtitle, or other.
    pub kind: StreamKind,
    /// The codec name FFprobe reports, such as `h264` or `aac`.
    pub codec: String,
    /// Picture width in pixels, for video streams.
    pub width: Option<u32>,
    /// Picture height in pixels, for video streams.
    pub height: Option<u32>,
    /// Frames per second, for video streams.
    pub fps: Option<f64>,
    /// Sample rate in hertz, for audio streams.
    pub sample_rate: Option<u32>,
    /// Channel count, for audio streams.
    pub channels: Option<u32>,
    /// Stream duration in seconds, when the container states it.
    pub duration_seconds: Option<f64>,
    /// Stream bitrate in bits per second, when stated.
    pub bit_rate: Option<u64>,
    /// The `language` tag, when present.
    pub language: Option<String>,
    /// The `title` tag, when present. Sanitized: control characters
    /// stripped, truncated.
    pub title: Option<String>,
}

/// The container-level facts about a media file.
#[derive(Debug, Clone, PartialEq)]
pub struct FormatInfo {
    /// The container format name, such as `mov,mp4,m4a,3gp`.
    pub name: String,
    /// Duration in seconds, when stated.
    pub duration_seconds: Option<f64>,
    /// File size in bytes, when stated.
    pub size_bytes: Option<u64>,
    /// Overall bitrate in bits per second, when stated.
    pub bit_rate: Option<u64>,
    /// Container metadata tags, sanitized and capped. Treat values
    /// as untrusted text: they came from the file.
    pub tags: BTreeMap<String, String>,
}

/// What FFprobe found inside one media file.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaProbe {
    /// Container facts.
    pub format: FormatInfo,
    /// The streams, in container order.
    pub streams: Vec<StreamInfo>,
}

impl MediaProbe {
    /// Duration in seconds: the container's, or the longest
    /// stream's when the container does not state one.
    #[must_use]
    pub fn duration_seconds(&self) -> Option<f64> {
        self.format.duration_seconds.or_else(|| {
            self.streams
                .iter()
                .filter_map(|stream| stream.duration_seconds)
                .reduce(f64::max)
        })
    }

    /// The first video stream, when there is one.
    #[must_use]
    pub fn video_stream(&self) -> Option<&StreamInfo> {
        self.streams
            .iter()
            .find(|stream| stream.kind == StreamKind::Video)
    }

    /// The first audio stream, when there is one.
    #[must_use]
    pub fn audio_stream(&self) -> Option<&StreamInfo> {
        self.streams
            .iter()
            .find(|stream| stream.kind == StreamKind::Audio)
    }

    /// Whether the file carries video.
    #[must_use]
    pub fn has_video(&self) -> bool {
        self.video_stream().is_some()
    }

    /// Whether the file carries audio.
    #[must_use]
    pub fn has_audio(&self) -> bool {
        self.audio_stream().is_some()
    }
}

impl Ffmpeg {
    /// Probe a media file: container, streams, duration, dimensions.
    ///
    /// This is the check to run on an upload before you trust
    /// anything about it. The result is bounded and sanitized as
    /// described in the module docs.
    ///
    /// # Errors
    ///
    /// [`FfmpegError::InvalidInput`] for a missing file or a refused
    /// remote input, [`FfmpegError::BinaryNotFound`] when `ffprobe`
    /// is not installed, [`FfmpegError::Failed`] when FFprobe
    /// cannot read the file, and
    /// [`FfmpegError::MalformedProbeOutput`] when its answer is not
    /// parseable.
    pub fn probe(&self, input: impl Into<MediaInput>) -> Result<MediaProbe> {
        let input = validate_input(&input.into(), self.settings.allow_remote_inputs)?;
        let args = vec![
            "-v".to_string(),
            "error".to_string(),
            "-protocol_whitelist".to_string(),
            input.protocol_whitelist().to_string(),
            "-show_format".to_string(),
            "-show_streams".to_string(),
            "-of".to_string(),
            "json".to_string(),
            input.argument(),
        ];
        let output = run(
            RunSpec {
                program: "ffprobe",
                binary: &self.settings.ffprobe_binary,
                args,
                timeout: self.settings.timeout,
                capped_output: None,
                max_output_bytes: self.settings.max_output_bytes,
                secrets: input.secrets(),
            },
            None,
        )?;
        parse_probe(&output.stdout)
    }
}

/// Parse FFprobe JSON defensively. Also used directly by the tests
/// with hostile fixtures.
pub(crate) fn parse_probe(stdout: &[u8]) -> Result<MediaProbe> {
    let value: Value =
        serde_json::from_slice(stdout).map_err(|_| FfmpegError::MalformedProbeOutput)?;
    let format_value = value.get("format").cloned().unwrap_or(Value::Null);
    let format = FormatInfo {
        name: sanitize(
            format_value
                .get("format_name")
                .and_then(Value::as_str)
                .unwrap_or(""),
        ),
        duration_seconds: parse_seconds(format_value.get("duration")),
        size_bytes: parse_u64(format_value.get("size")),
        bit_rate: parse_u64(format_value.get("bit_rate")),
        tags: parse_tags(format_value.get("tags")),
    };
    let mut streams = Vec::new();
    if let Some(list) = value.get("streams").and_then(Value::as_array) {
        for stream in list.iter().take(MAX_STREAMS) {
            streams.push(parse_stream(stream));
        }
    }
    Ok(MediaProbe { format, streams })
}

fn parse_stream(stream: &Value) -> StreamInfo {
    let kind = match stream.get("codec_type").and_then(Value::as_str) {
        Some("video") => StreamKind::Video,
        Some("audio") => StreamKind::Audio,
        Some("subtitle") => StreamKind::Subtitle,
        _ => StreamKind::Other,
    };
    let tags = parse_tags(stream.get("tags"));
    StreamInfo {
        index: parse_u32(stream.get("index")).unwrap_or(0),
        kind,
        codec: sanitize(
            stream
                .get("codec_name")
                .and_then(Value::as_str)
                .unwrap_or(""),
        ),
        width: parse_u32(stream.get("width")).filter(|w| *w > 0 && *w <= 65_536),
        height: parse_u32(stream.get("height")).filter(|h| *h > 0 && *h <= 65_536),
        fps: parse_frame_rate(
            stream
                .get("avg_frame_rate")
                .and_then(Value::as_str)
                .or_else(|| stream.get("r_frame_rate").and_then(Value::as_str)),
        ),
        sample_rate: parse_u32(stream.get("sample_rate")).filter(|r| *r > 0 && *r <= 768_000),
        channels: parse_u32(stream.get("channels")).filter(|c| *c > 0 && *c <= 64),
        duration_seconds: parse_seconds(stream.get("duration")),
        bit_rate: parse_u64(stream.get("bit_rate")),
        language: tags.get("language").cloned(),
        title: tags.get("title").cloned(),
    }
}

fn parse_tags(value: Option<&Value>) -> BTreeMap<String, String> {
    let mut tags = BTreeMap::new();
    if let Some(object) = value.and_then(Value::as_object) {
        for (key, value) in object.iter().take(MAX_TAGS) {
            if let Some(text) = value.as_str() {
                tags.insert(sanitize_key(key), sanitize(text));
            }
        }
    }
    tags
}

/// Strip control characters and truncate. Metadata is untrusted
/// text; it should never be able to forge log lines or flood a
/// page.
fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect::<String>()
        .trim()
        .to_string()
}

fn sanitize_key(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn parse_seconds(value: Option<&Value>) -> Option<f64> {
    let seconds = match value? {
        Value::String(text) => text.parse::<f64>().ok()?,
        Value::Number(number) => number.as_f64()?,
        _ => return None,
    };
    if seconds.is_finite() && (0.0..=31_536_000.0).contains(&seconds) {
        Some(seconds)
    } else {
        None
    }
}

fn parse_u64(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::String(text) => text.parse::<u64>().ok(),
        Value::Number(number) => number.as_u64(),
        _ => None,
    }
}

fn parse_u32(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::String(text) => text.parse::<u32>().ok(),
        Value::Number(number) => number.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    }
}

/// `30000/1001` becomes `29.97`. A zero denominator, a non-finite
/// result, or an absurd rate becomes `None`.
fn parse_frame_rate(value: Option<&str>) -> Option<f64> {
    let (numerator, denominator) = value?.split_once('/')?;
    let numerator: f64 = numerator.trim().parse().ok()?;
    let denominator: f64 = denominator.trim().parse().ok()?;
    if denominator == 0.0 {
        return None;
    }
    let fps = numerator / denominator;
    if fps.is_finite() && fps > 0.0 && fps <= 1000.0 {
        Some(fps)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_probe_json_is_bounded_and_sanitized() {
        let mut streams = String::new();
        for index in 0..500 {
            streams.push_str(&format!(
                r#"{{"index":{index},"codec_type":"video","codec_name":"h264","width":999999,"height":-5,"avg_frame_rate":"1/0","tags":{{"title":"evil\nline\u0007{}"}}}} ,"#,
                "x".repeat(5000)
            ));
        }
        let json = format!(
            r#"{{"format":{{"format_name":"mov","duration":"NaN","size":"-1","tags":{{"location":"+51.5-0.12/"}}}},"streams":[{}]}}"#,
            streams.trim_end_matches(',')
        );
        let probe = parse_probe(json.as_bytes()).unwrap();
        assert_eq!(probe.streams.len(), MAX_STREAMS);
        assert_eq!(probe.format.duration_seconds, None);
        let first = &probe.streams[0];
        assert_eq!(first.width, None);
        assert_eq!(first.fps, None);
        let title = first.title.as_ref().unwrap();
        assert!(!title.contains('\n'));
        assert!(title.chars().count() <= 256);
    }

    #[test]
    fn garbage_probe_output_is_malformed() {
        assert!(matches!(
            parse_probe(b"not json"),
            Err(FfmpegError::MalformedProbeOutput)
        ));
    }
}
