//! HLS exports: adaptive streaming playlists and segments.
//!
//! One [`HlsStream`] job writes a master playlist plus one variant
//! directory per rendition. Each variant is encoded by its own
//! FFmpeg run with the same bounds as a transcode (timeout, output
//! cap, file-only input), and the master playlist is written by
//! this package from the validated variant list, never from caller
//! text.

use std::path::PathBuf;
use std::time::Instant;

use crate::error::{FfmpegError, Result};
use crate::ffmpeg::Ffmpeg;
use crate::paths::{remove_partial_dir, validate_input, validate_output_dir, MediaInput};
use crate::runner::{run, RunSpec};
use crate::transcode::format_seconds;

/// One HLS rendition: a height and its bitrates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HlsVariant {
    /// Picture height in pixels (even, 144 to 4320). The width
    /// follows the source aspect ratio.
    pub height: u32,
    /// Video bitrate in kilobits per second.
    pub video_bitrate_kbps: u32,
    /// Audio bitrate in kilobits per second.
    pub audio_bitrate_kbps: u32,
}

impl HlsVariant {
    /// A variant at `height` with the given bitrates.
    #[must_use]
    pub fn new(height: u32, video_bitrate_kbps: u32, audio_bitrate_kbps: u32) -> Self {
        Self {
            height,
            video_bitrate_kbps,
            audio_bitrate_kbps,
        }
    }

    /// The common ladder: 360p, 720p, and 1080p.
    #[must_use]
    pub fn standard_ladder() -> Vec<Self> {
        vec![
            Self::new(360, 800, 96),
            Self::new(720, 2800, 128),
            Self::new(1080, 5000, 160),
        ]
    }
}

/// One written variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlsVariantOutcome {
    /// The variant that was written.
    pub variant: HlsVariant,
    /// Its playlist, relative to the output directory in spirit but
    /// returned as an absolute path.
    pub playlist: PathBuf,
    /// How many segment files it has.
    pub segments: usize,
    /// Total bytes of the variant directory.
    pub bytes: u64,
}

/// A finished HLS export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlsOutcome {
    /// The master playlist (`index.m3u8` in the output directory).
    pub master_playlist: PathBuf,
    /// The variants, in the order they were requested.
    pub variants: Vec<HlsVariantOutcome>,
    /// How long the whole export took, in milliseconds.
    pub elapsed_ms: u64,
}

/// One HLS export job. Build it from
/// [`Ffmpeg::hls`](crate::Ffmpeg::hls).
pub struct HlsStream {
    ffmpeg: Ffmpeg,
    input: MediaInput,
    output_dir: PathBuf,
    variants: Vec<HlsVariant>,
    segment_seconds: u32,
    overwrite: bool,
}

impl HlsStream {
    pub(crate) fn new(ffmpeg: Ffmpeg, input: MediaInput, output_dir: PathBuf) -> Self {
        Self {
            ffmpeg,
            input,
            output_dir,
            variants: HlsVariant::standard_ladder(),
            segment_seconds: 6,
            overwrite: false,
        }
    }

    /// The rendition ladder. Default
    /// [`HlsVariant::standard_ladder`]. Between 1 and 8 variants,
    /// each height once.
    #[must_use]
    pub fn variants(mut self, variants: Vec<HlsVariant>) -> Self {
        self.variants = variants;
        self
    }

    /// Segment length in seconds, 1 to 60. Default 6.
    #[must_use]
    pub fn segment_seconds(mut self, seconds: u32) -> Self {
        self.segment_seconds = seconds;
        self
    }

    /// Write into a non-empty output directory, replacing variant
    /// directories and playlists this job owns. Off by default.
    #[must_use]
    pub fn overwrite(mut self, overwrite: bool) -> Self {
        self.overwrite = overwrite;
        self
    }

    fn validate(&self) -> Result<()> {
        if self.variants.is_empty() || self.variants.len() > 8 {
            return Err(FfmpegError::config(
                "an HLS export needs between 1 and 8 variants",
            ));
        }
        let mut heights: Vec<u32> = self.variants.iter().map(|v| v.height).collect();
        heights.sort_unstable();
        heights.dedup();
        if heights.len() != self.variants.len() {
            return Err(FfmpegError::config(
                "each HLS variant height may appear only once",
            ));
        }
        for variant in &self.variants {
            if !(144..=4320).contains(&variant.height) || variant.height % 2 != 0 {
                return Err(FfmpegError::config(
                    "HLS variant heights must be even and between 144 and 4320",
                ));
            }
            if !(100..=50_000).contains(&variant.video_bitrate_kbps) {
                return Err(FfmpegError::config(
                    "HLS video bitrates must be between 100 and 50000 kbps",
                ));
            }
            if !(32..=320).contains(&variant.audio_bitrate_kbps) {
                return Err(FfmpegError::config(
                    "HLS audio bitrates must be between 32 and 320 kbps",
                ));
            }
        }
        if !(1..=60).contains(&self.segment_seconds) {
            return Err(FfmpegError::config(
                "HLS segment length must be between 1 and 60 seconds",
            ));
        }
        Ok(())
    }

    /// Run the export. Blocking, like a transcode.
    ///
    /// The output directory is created when missing. Variants land
    /// in `v<height>/playlist.m3u8` with `seg_%05d.ts` segments,
    /// and the master playlist is `index.m3u8`. On failure the
    /// variant being written is removed; earlier variants and the
    /// master playlist are left as they were, so a retry with
    /// overwrite can finish the job.
    ///
    /// # Errors
    ///
    /// The usual validation, binary, timeout, output-cap, and
    /// FFmpeg failure errors.
    pub fn run(self) -> Result<HlsOutcome> {
        self.validate()?;
        let input = validate_input(&self.input, self.ffmpeg.settings.allow_remote_inputs)?;
        let output_dir = validate_output_dir(&self.output_dir, self.overwrite)?;
        let started = Instant::now();
        let mut outcomes = Vec::new();

        for variant in &self.variants {
            let variant_dir = output_dir.join(format!("v{}", variant.height));
            if variant_dir.exists() {
                if !self.overwrite {
                    return Err(FfmpegError::output(format!(
                        "HLS variant directory `{}` already exists; enable overwrite to replace it",
                        variant_dir.display()
                    )));
                }
                remove_partial_dir(&variant_dir);
            }
            std::fs::create_dir(&variant_dir)
                .map_err(|e| FfmpegError::io("creating the HLS variant directory", &e))?;
            let playlist = variant_dir.join("playlist.m3u8");
            let segment_pattern = variant_dir
                .join("seg_%05d.ts")
                .to_string_lossy()
                .into_owned();
            let args: Vec<String> = vec![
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
                    "scale='trunc(min(16384,iw*{}/ih)/2)*2':{}",
                    variant.height, variant.height
                ),
                "-c:v".into(),
                "libx264".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-b:v".into(),
                format!("{}k", variant.video_bitrate_kbps),
                "-maxrate".into(),
                format!("{}k", variant.video_bitrate_kbps),
                "-bufsize".into(),
                format!("{}k", variant.video_bitrate_kbps * 2),
                // Keyframes on segment boundaries, so every segment
                // starts cleanly.
                "-force_key_frames".into(),
                format!(
                    "expr:gte(t,n_forced*{})",
                    format_seconds(f64::from(self.segment_seconds))
                ),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                format!("{}k", variant.audio_bitrate_kbps),
                "-ac".into(),
                "2".into(),
                "-f".into(),
                "hls".into(),
                "-hls_time".into(),
                self.segment_seconds.to_string(),
                "-hls_playlist_type".into(),
                "vod".into(),
                "-hls_flags".into(),
                "independent_segments".into(),
                "-hls_segment_filename".into(),
                segment_pattern,
                "-y".into(),
                playlist.to_string_lossy().into_owned(),
            ];
            let result = run(
                RunSpec {
                    program: "ffmpeg",
                    binary: &self.ffmpeg.settings.ffmpeg_binary,
                    args,
                    timeout: self.ffmpeg.settings.timeout,
                    capped_output: Some(&output_dir),
                    max_output_bytes: self.ffmpeg.settings.max_output_bytes,
                    secrets: input.secrets(),
                },
                None,
            );
            if let Err(error) = result {
                remove_partial_dir(&variant_dir);
                return Err(error);
            }
            let (segments, bytes) = count_segments(&variant_dir);
            if segments == 0 {
                remove_partial_dir(&variant_dir);
                return Err(FfmpegError::Failed {
                    program: "ffmpeg",
                    exit_code: Some(0),
                    stderr_tail: "ffmpeg reported success but wrote no HLS segments".to_string(),
                });
            }
            outcomes.push(HlsVariantOutcome {
                variant: *variant,
                playlist,
                segments,
                bytes,
            });
        }

        let master = output_dir.join("index.m3u8");
        if master
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(FfmpegError::output(
                "the master playlist path is a symlink; refusing to write through it",
            ));
        }
        std::fs::write(&master, master_playlist(&self.variants))
            .map_err(|e| FfmpegError::io("writing the HLS master playlist", &e))?;

        Ok(HlsOutcome {
            master_playlist: master,
            variants: outcomes,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

fn count_segments(dir: &std::path::Path) -> (usize, u64) {
    let mut segments = 0usize;
    let mut bytes = 0u64;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if let Ok(metadata) = entry.metadata() {
                bytes = bytes.saturating_add(metadata.len());
                if entry
                    .path()
                    .extension()
                    .map(|ext| ext == "ts")
                    .unwrap_or(false)
                {
                    segments += 1;
                }
            }
        }
    }
    (segments, bytes)
}

/// The master playlist, built only from validated variant numbers.
fn master_playlist(variants: &[HlsVariant]) -> String {
    let mut text = String::from("#EXTM3U\n#EXT-X-VERSION:3\n");
    for variant in variants {
        let bandwidth =
            (u64::from(variant.video_bitrate_kbps) + u64::from(variant.audio_bitrate_kbps)) * 1000;
        // Width follows the source aspect ratio, which the master
        // playlist does not know; RESOLUTION is optional in HLS and
        // players read the real size from the stream.
        text.push_str(&format!(
            "#EXT-X-STREAM-INF:BANDWIDTH={bandwidth},CODECS=\"avc1.640028,mp4a.40.2\"\nv{}/playlist.m3u8\n",
            variant.height
        ));
    }
    text
}
