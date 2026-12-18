//! FFmpeg for Laravel Rust: probing, transcoding, thumbnails, and
//! HLS exports through the `ffmpeg` and `ffprobe` binaries.
//!
//! The framework stores uploads; it does not transcode them. This
//! package is that step, modeled on pbmedia/laravel-ffmpeg but
//! split into one concept per type instead of one fluent
//! god-builder. It composes with `rupirate-medialibrary`:
//! medialibrary attaches media to models and renders its own
//! first-frame previews, this package does the deliberate media
//! work (a 720p rendition, a thumbnail at 12 seconds, an HLS
//! ladder) on files wherever they live.
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate::ffmpeg::FfmpegServiceProvider);
//! })
//! ```
//!
//! ```ignore
//! let ffmpeg = laravel::resolve::<rupirate::ffmpeg::Ffmpeg>().await?;
//! let probe = ffmpeg.probe("storage/uploads/intro.mp4")?;
//! ffmpeg
//!     .transcoder("storage/uploads/intro.mp4", "storage/videos/intro-720p.mp4")
//!     .fit_height(720)
//!     .crf(23)
//!     .run()?;
//! ```
//!
//! Jobs are blocking: run them from queue jobs or
//! `tokio::task::spawn_blocking`.
//!
//! The pieces, one concept per type:
//!
//! - [`FfmpegServiceProvider`] wires the package into an
//!   application.
//! - [`FfmpegConfig`] is the `FFMPEG_*` environment section.
//! - [`Ffmpeg`] is the entry point; [`FfmpegSettings`] carries its
//!   limits.
//! - [`MediaProbe`] is what probing returns; [`StreamInfo`] and
//!   [`FormatInfo`] are its parts.
//! - [`Transcoder`] is one transcode job, with [`Container`],
//!   [`VideoCodec`], [`AudioCodec`], and [`Preset`] as its typed
//!   options and [`Progress`] updates while it runs.
//! - [`Thumbnails`] extracts still frames, singly or in sequence.
//! - [`HlsStream`] writes an adaptive streaming ladder;
//!   [`HlsVariant`] is one rendition.
//! - [`MediaInput`] says where media comes from: a local file, or
//!   an explicitly remote `https` URL when the settings allow it.
//! - [`FfmpegError`] names what failed and whether a retry could
//!   help.
//!
//! Safety is the default, not an option: no shell, argument vectors
//! only, local-file inputs with a `file`-only protocol whitelist
//! (a crafted playlist cannot turn a job into a network reader),
//! canonicalized input paths, outputs that refuse symlinks and
//! traversal, a timeout and an output-size cap enforced while the
//! job runs, metadata stripped unless you keep it, and hostile
//! metadata in probe results sanitized and capped.

pub mod config;
pub mod error;
pub mod ffmpeg;
pub mod hls;
pub mod paths;
pub mod probe;
pub mod provider;
pub mod settings;
pub mod thumbnail;
pub mod transcode;

mod runner;

pub use config::FfmpegConfig;
pub use error::{FfmpegError, OutputFile, Result};
pub use ffmpeg::Ffmpeg;
pub use hls::{HlsOutcome, HlsStream, HlsVariant, HlsVariantOutcome};
pub use paths::MediaInput;
pub use probe::{FormatInfo, MediaProbe, StreamInfo, StreamKind, MAX_STREAMS, MAX_TAGS};
pub use provider::FfmpegServiceProvider;
pub use runner::Progress;
pub use settings::FfmpegSettings;
pub use thumbnail::{ImageFormat, Thumbnails};
pub use transcode::{AudioCodec, Container, Preset, TranscodeOutcome, Transcoder, VideoCodec};
