# rupirate-ffmpeg

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Probing](#probing)
- [Transcoding](#transcoding)
  - [Containers and Codecs](#containers-and-codecs)
  - [Sizing and Quality](#sizing-and-quality)
  - [Trimming](#trimming)
  - [Audio](#audio)
  - [Metadata](#metadata)
  - [Progress](#progress)
  - [The Escape Hatch](#the-escape-hatch)
- [Thumbnails](#thumbnails)
- [HLS Streaming](#hls-streaming)
- [Remote Inputs](#remote-inputs)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Ffmpeg](#ffmpeg)
  - [Job Builders](#job-builders)
  - [Probe Results](#probe-results)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-ffmpeg` transcodes video and audio for Laravel Rust through the `ffmpeg` and `ffprobe` binaries. The framework stores uploads. This package turns an uploaded file into the renditions your application serves: a 720p MP4, a poster frame, an HLS ladder, an MP3.

Each job type is its own type. `Ffmpeg` is the entry point, `MediaProbe` is what probing returns, `Transcoder` is one transcode, `Thumbnails` extracts still frames, and `HlsStream` writes a streaming ladder. Codecs, containers, and presets are enums, so a job is built from typed options, never from an argument string you assemble. The entry point lives in `src/ffmpeg.rs`, probing in `src/probe.rs`, transcoding in `src/transcode.rs`, thumbnails in `src/thumbnail.rs`, and HLS in `src/hls.rs`.

This guide uses one example throughout: a course platform. A student uploads a lesson video to `storage/uploads/lesson.mp4`. The application probes the upload, stores a 720p rendition with a poster frame, exports an HLS ladder for the player, and keeps an MP3 for audio-only listening.

**Note:** Jobs block while FFmpeg runs. Call them from a queue job or `tokio::task::spawn_blocking`, never directly in a request handler.

Examples use the facade paths (`rupirate::ffmpeg::`). If you installed the crate directly, swap the prefix for `rupirate_ffmpeg::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["ffmpeg"] }
```

```bash
# Or with cargo:
cargo add rupirate --features ffmpeg
```

Or install the crate directly:

```toml
[dependencies]
rupirate-ffmpeg = "0.2.0"
```

Register the provider. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::ffmpeg::FfmpegServiceProvider;

fn register() {
    Application::configure().with_providers(|providers| {
        providers.add(FfmpegServiceProvider);
    });
}
```

The provider discovers the `FfmpegConfig` section from the environment and registers a ready `Ffmpeg` service, plus the config itself. Invalid settings fail the boot with the setting named. There are no migrations and no routes.

Install FFmpeg on the server as well. The package runs the `ffmpeg` and `ffprobe` binaries and does not bundle them. Set `FFMPEG_REQUIRE_BINARY=true` in production so a missing install fails the application boot with the binary named, instead of failing the first upload job.

## Getting Started

Resolve the `Ffmpeg` service in your job, probe the upload before you trust anything about it, then write the rendition and poster frame:

```rust
use laravel::resolve;
use rupirate::ffmpeg::{Ffmpeg, Result};

async fn process_lesson() -> laravel::Result<u64> {
    let ffmpeg = resolve::<Ffmpeg>().await?;
    let bytes = render_lesson(&ffmpeg).map_err(|error| error.into_laravel_error())?;
    Ok(bytes)
}

fn render_lesson(ffmpeg: &Ffmpeg) -> Result<u64> {
    let probe = ffmpeg.probe("storage/uploads/lesson.mp4")?;
    if !probe.has_video() {
        // Reject the upload in your handler: it is not a video.
        return Ok(0);
    }

    let outcome = ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
        .fit_height(720)
        .crf(23)
        .run()?;

    ffmpeg
        .thumbnails("storage/uploads/lesson.mp4")
        .width(640)
        .capture(3.0, "storage/videos/lesson-poster.jpg")?;

    Ok(outcome.output.bytes)
}
```

The output directory must exist. The output file must not exist yet, unless you enable `overwrite(true)`. On any failure the partial output is removed, so a half-written file is never mistaken for a finished rendition.

Outside an application, build the entry point directly. `Ffmpeg::new()` uses the default settings, and `Ffmpeg::from_settings(...)` validates custom settings at construction:

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn check_binaries() -> Result<(String, String)> {
    let ffmpeg = Ffmpeg::new();
    Ok((ffmpeg.version()?, ffmpeg.probe_version()?))
}
```

## Probing

Probing lives in `src/probe.rs`. `probe` runs FFprobe and returns a `MediaProbe`: the container (`format`) and the `streams` inside it.

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn lesson_facts(ffmpeg: &Ffmpeg) -> Result<(Option<u32>, Option<u32>, Option<f64>)> {
    let probe = ffmpeg.probe("storage/uploads/lesson.mp4")?;
    let video = probe.video_stream();
    let width = video.and_then(|stream| stream.width);
    let height = video.and_then(|stream| stream.height);
    let duration = probe.duration_seconds();
    assert_eq!(probe.has_audio(), probe.audio_stream().is_some());
    Ok((width, height, duration))
}
```

`StreamInfo` carries the codec name, dimensions, frame rate, sample rate, channels, duration, bitrate, and the `language` and `title` tags. `FormatInfo` carries the container name, duration, size, bitrate, and metadata tags. `duration_seconds()` prefers the container duration and falls back to the longest stream.

Metadata inside a media file is untrusted text when the file came from an upload. Probe results are bounded before you see them: at most 64 streams (`MAX_STREAMS`) and 32 tags (`MAX_TAGS`), strings stripped of control characters and truncated, numbers clamped to finite ranges. Treat tag values as display text to escape, never as markup or log lines.

## Transcoding

Transcoding lives in `src/transcode.rs`. `ffmpeg.transcoder(input, output)` starts a job. The defaults are MP4 with H.264 video and AAC audio, metadata stripped, and faststart on, which suits a web rendition.

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn lesson_rendition(ffmpeg: &Ffmpeg) -> Result<(u64, u64)> {
    let outcome = ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
        .fit_height(720)
        .crf(23)
        .run()?;
    Ok((outcome.output.bytes, outcome.elapsed_ms))
}
```

`run` returns a `TranscodeOutcome`: the output path and size in `outcome.output`, and the elapsed time in `outcome.elapsed_ms`.

### Containers and Codecs

Pick the container and codecs as enums. The output extension must match the container, and incompatible pairs fail before FFmpeg starts, with the combination named.

```rust
use rupirate::ffmpeg::{AudioCodec, Container, Ffmpeg, Result, VideoCodec};

fn lesson_variants(ffmpeg: &Ffmpeg) -> Result<()> {
    // WebM for browsers that prefer it.
    ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson.webm")
        .container(Container::WebM)
        .video_codec(VideoCodec::Vp9)
        .audio_codec(AudioCodec::Opus)
        .crf(32)
        .run()?;

    // A lossless remux: copy both streams into Matroska.
    ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson.mkv")
        .container(Container::Matroska)
        .video_codec(VideoCodec::Copy)
        .audio_codec(AudioCodec::Copy)
        .run()?;
    Ok(())
}
```

| Container | Video codecs | Audio codecs |
|---|---|---|
| `Mp4`, `Mov` | H.264, H.265, copy, none | AAC, copy, none |
| `WebM` | VP9, copy, none | Opus, copy, none |
| `Matroska` | any | any |
| `Mp3` | none | MP3, copy |
| `M4a` | none | AAC, copy |
| `Wav` | none | PCM, copy |
| `Ogg` | none | Opus, Vorbis, copy |
| `Gif` | any | none |

`VideoCodec::Copy` cannot resize, change frame rate, or set quality. The job says so instead of silently ignoring the option.

### Sizing and Quality

`fit_height(720)` scales to 720 pixels tall and keeps the aspect ratio. `fit_width` does the same by width, and `resize(width, height)` sets exact dimensions. Dimensions must be even and between 16 and 16384.

```rust
use rupirate::ffmpeg::{Ffmpeg, Preset, Result};

fn lesson_quality(ffmpeg: &Ffmpeg) -> Result<()> {
    ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
        .fit_height(720)
        .crf(23)
        .preset(Preset::Slow)
        .fps(30.0)
        .run()?;
    Ok(())
}
```

`crf` is constant quality: 0 to 51 for H.264 and H.265, 0 to 63 for VP9, lower is better. `video_bitrate_kbps` targets a bitrate instead. `preset` trades encode time for file size on H.264 and H.265, from `Preset::Ultrafast` to `Preset::Veryslow`.

### Trimming

`start_at` seeks into the input before decoding, so trimming a long lesson is fast. `duration` caps how much media is written.

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn lesson_preview(ffmpeg: &Ffmpeg) -> Result<()> {
    ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-preview.mp4")
        .start_at(30.0)
        .duration(15.0)
        .fit_height(360)
        .run()?;
    Ok(())
}
```

### Audio

Audio-only jobs use an audio container with `VideoCodec::None`:

```rust
use rupirate::ffmpeg::{AudioCodec, Container, Ffmpeg, Result, VideoCodec};

fn lesson_audio(ffmpeg: &Ffmpeg) -> Result<()> {
    ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/audio/lesson.mp3")
        .container(Container::Mp3)
        .video_codec(VideoCodec::None)
        .audio_codec(AudioCodec::Mp3)
        .audio_bitrate_kbps(128)
        .audio_channels(2)
        .audio_sample_rate(44_100)
        .run()?;
    Ok(())
}
```

To drop audio from a video, set `audio_codec(AudioCodec::None)` on a video container.

### Metadata

Input metadata is stripped by default. Uploads carry location and device tags you rarely want to republish. Set the tags you do want, or keep the input tags with `keep_metadata(true)`.

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn lesson_titled(ffmpeg: &Ffmpeg) -> Result<()> {
    ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
        .metadata("title", "Lesson 4: Ownership")
        .run()?;
    Ok(())
}
```

Metadata keys are lowercase letters, digits, and underscores. Values are plain text without control characters, at most 512 characters.

### Progress

`on_progress` receives updates while the job runs: media seconds written, frame count, frame rate, bitrate, bytes, and speed as a multiple of real time. The final update has `finished` set.

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn lesson_with_progress(ffmpeg: &Ffmpeg) -> Result<()> {
    ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
        .fit_height(720)
        .on_progress(|progress| {
            println!("{:.1}s written at {:?}x", progress.out_time_seconds, progress.speed);
        })
        .run()?;
    Ok(())
}
```

Divide `out_time_seconds` by the probed duration for a percentage.

### The Escape Hatch

`extra_args` passes extra FFmpeg output options for the encoder knob the builder does not model. It is an escape hatch, not the API.

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn lesson_tuned(ffmpeg: &Ffmpeg) -> Result<Vec<String>> {
    let job = ffmpeg
        .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
        .extra_args(vec!["-tune".into(), "animation".into()]);
    // Inspect the exact argument vector without spawning FFmpeg.
    let args = job.args()?;
    job.run()?;
    Ok(args)
}
```

**Warning:** Arguments that would undo this package's guarantees are refused: a second input (`-i`), protocol whitelist changes, overwrite control (`-y`, `-n`), script filters, a forced format (`-f`), and any URL. At most 32 arguments.

`args()` validates everything without spawning FFmpeg. That is useful in tests and logs.

## Thumbnails

Thumbnails live in `src/thumbnail.rs`. Capture one frame at a timestamp:

```rust
use rupirate::ffmpeg::{Ffmpeg, ImageFormat, Result};

fn lesson_poster(ffmpeg: &Ffmpeg) -> Result<u64> {
    let poster = ffmpeg
        .thumbnails("storage/uploads/lesson.mp4")
        .width(640)
        .format(ImageFormat::Jpeg)
        .quality(80)
        .capture(3.0, "storage/videos/lesson-poster.jpg")?;
    Ok(poster.bytes)
}
```

The format is `ImageFormat::Jpeg` by default, with `Png` and `WebP` as the other choices, and the output extension must match it. Without a width, frames keep the source size, capped at 1920 pixels wide. A timestamp past the end of the video is an error, not an empty file.

For a storyboard, capture a sequence. The pattern file name carries exactly one `%0Nd` placeholder, and the last argument caps how many frames are written:

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn lesson_storyboard(ffmpeg: &Ffmpeg) -> Result<usize> {
    let frames = ffmpeg
        .thumbnails("storage/uploads/lesson.mp4")
        .width(320)
        .sequence(10.0, "storage/videos/storyboard/frame-%04d.jpg", 60)?;
    Ok(frames.len())
}
```

The first argument to `sequence` is the interval in seconds between frames. Each returned `OutputFile` carries the frame path and its size.

## HLS Streaming

HLS exports live in `src/hls.rs`. One job writes a master playlist plus one variant directory per rendition, each with its own playlist and segments.

```rust
use rupirate::ffmpeg::{Ffmpeg, HlsVariant, Result};
use std::path::PathBuf;

fn lesson_stream(ffmpeg: &Ffmpeg) -> Result<PathBuf> {
    let outcome = ffmpeg
        .hls("storage/uploads/lesson.mp4", "storage/streams/lesson")
        .variants(vec![
            HlsVariant::new(360, 800, 96),
            HlsVariant::new(720, 2800, 128),
            HlsVariant::new(1080, 5000, 160),
        ])
        .segment_seconds(6)
        .run()?;
    for variant in &outcome.variants {
        println!("{}p: {} segments", variant.variant.height, variant.segments);
    }
    Ok(outcome.master_playlist)
}
```

`HlsVariant::new(height, video_bitrate_kbps, audio_bitrate_kbps)` is one rendition. `HlsVariant::standard_ladder()` is the 360p, 720p, and 1080p ladder above, and it is the default. A ladder holds between 1 and 8 variants, each height once, and segment length runs from 1 to 60 seconds.

Serve the output directory as static files and point the player at `index.m3u8`, the master playlist the outcome returns. Keyframes land on segment boundaries, so every segment starts cleanly. The output directory is created when missing. A non-empty directory needs `overwrite(true)`.

## Remote Inputs

Inputs are local files by default, and FFmpeg runs with a `file`-only protocol whitelist. A crafted container that references playlists or segments cannot turn a job into a network or extra-file reader.

Remote media is opt-in, because a media URL is a server-side request forgery vector:

```rust
use rupirate::ffmpeg::{Ffmpeg, MediaInput, Result};

fn lesson_from_cdn(ffmpeg: &Ffmpeg) -> Result<()> {
    ffmpeg
        .transcoder(
            MediaInput::remote("https://cdn.example.com/lesson.mp4"),
            "storage/videos/lesson-720p.mp4",
        )
        .run()?;
    Ok(())
}
```

That job only runs when `FFMPEG_ALLOW_REMOTE_INPUTS=true`. Even then, only `https` URLs without credentials and without a private, loopback, link-local, or local-name host are accepted, and the protocol whitelist widens only to what an `https` fetch needs.

**Warning:** Hostnames are not resolved by this package. A public name that resolves to a private address is not caught here. If remote inputs matter to you, put egress rules on the host as well.

A URL passed as a plain path is treated as a file path, never fetched. Remote input is always explicit through `MediaInput::remote`. `MediaInput::file(path)` names a local file explicitly, which is what a plain path argument becomes.

## Errors

Every failure is an `FfmpegError`, defined in `src/error.rs`. Match on it, or convert it with `into_laravel_error()` in a handler. The status is 422 for input the caller chose badly, 503 when the server is missing its FFmpeg install, 504 on timeout, and 500 for the rest.

| Variant | Meaning |
|---|---|
| `Configuration` | A setting or builder option is out of range; the message names it |
| `InvalidInput` | The input is missing, not a file, or a refused remote URL |
| `InvalidOutput` | The output is a symlink, a directory, the input itself, in a missing directory, has the wrong extension, or exists without overwrite |
| `BinaryNotFound` | The configured binary does not exist. Install FFmpeg or fix the setting |
| `BinaryNotExecutable` | The binary exists but cannot be executed |
| `Timeout` | The job ran past its timeout and was killed; partial output was removed |
| `OutputTooLarge` | The output crossed its byte cap mid-job; the job was killed and partial output removed |
| `Failed` | FFmpeg exited with a failure; the scrubbed stderr tail says why |
| `MalformedProbeOutput` | FFprobe's answer was not parseable or was oversized |
| `Io` | A filesystem operation outside the job failed |

`is_retryable()` is true for timeouts and output-cap breaches, which might pass with different limits. Error text never contains a remote input URL: FFmpeg echoes it on failure, so it is scrubbed before the stderr tail reaches you.

```rust
use rupirate::ffmpeg::{Ffmpeg, FfmpegError};

fn lesson_or_retry(ffmpeg: &Ffmpeg) -> Result<(), FfmpegError> {
    match ffmpeg.probe("storage/uploads/lesson.mp4") {
        Ok(probe) => {
            println!("{} streams", probe.streams.len());
            Ok(())
        }
        Err(error) if error.is_retryable() => Err(error),
        Err(error) => {
            eprintln!("lesson probe failed ({}): {error}", error.status());
            Err(error)
        }
    }
}
```

## Configuration

Configuration lives in `src/config.rs`. The provider discovers the `FfmpegConfig` section from the environment. Applications override it in `src/config/` like any other section. There is no config file to publish.

| Env var | Default | Description |
|---|---|---|
| `FFMPEG_BINARY` | `ffmpeg` | The `ffmpeg` binary: a name on `PATH` or a path |
| `FFPROBE_BINARY` | `ffprobe` | The `ffprobe` binary: a name on `PATH` or a path |
| `FFMPEG_TIMEOUT_SECONDS` | `1800` | Seconds one job may run before it is killed (1 to 86400) |
| `FFMPEG_MAX_OUTPUT_BYTES` | `2147483648` | Largest output one job may produce, checked while it runs (at least 1024) |
| `FFMPEG_THREADS` | `0` | Encoder threads, at most 256. `0` lets FFmpeg choose |
| `FFMPEG_ALLOW_REMOTE_INPUTS` | `false` | Allow `https://` media inputs through `MediaInput::remote` |
| `FFMPEG_REQUIRE_BINARY` | `false` | Fail the boot when the binaries cannot run |

For a second configuration, such as tighter limits for user uploads, build settings directly. Settings live in `src/settings.rs`:

```rust
use rupirate::ffmpeg::{Ffmpeg, FfmpegSettings, Result};
use std::time::Duration;

fn upload_limits() -> Result<Ffmpeg> {
    Ffmpeg::from_settings(
        FfmpegSettings::new()
            .timeout(Duration::from_secs(600))
            .max_output_bytes(500 * 1024 * 1024),
    )
}
```

Invalid settings fail at construction, with the setting named. Invalid environment configuration fails the application boot the same way. `FfmpegConfig::settings()` turns the environment section into validated `FfmpegSettings` when you need that conversion yourself.

## API Reference

### Ffmpeg

| Method | What it does |
|---|---|
| `Ffmpeg::new()` | Entry point with default settings |
| `Ffmpeg::from_settings(settings)` | Entry point with validated custom settings |
| `settings()` | The settings this instance runs with |
| `version()` / `probe_version()` | The `ffmpeg` / `ffprobe` version line, and the honest binary check |
| `probe(input)` | Probe a file or remote input into a `MediaProbe` |
| `transcoder(input, output)` | Start a `Transcoder` job |
| `thumbnails(input)` | Start a `Thumbnails` frame extraction |
| `hls(input, output_dir)` | Start an `HlsStream` export |

### Job Builders

| Builder | Methods |
|---|---|
| `Transcoder` | `container`, `video_codec`, `audio_codec`, `resize`, `fit_width`, `fit_height`, `video_bitrate_kbps`, `audio_bitrate_kbps`, `crf`, `preset`, `fps`, `start_at`, `duration`, `audio_channels`, `audio_sample_rate`, `overwrite`, `keep_metadata`, `faststart`, `metadata`, `extra_args`, `on_progress`, `args`, `run` |
| `Thumbnails` | `width`, `format`, `quality`, `overwrite`, `capture(at_seconds, output)`, `sequence(interval_seconds, pattern, max_frames)` |
| `HlsStream` | `variants`, `segment_seconds`, `overwrite`, `run` |
| `FfmpegSettings` | `new`, `ffmpeg_binary`, `ffprobe_binary`, `timeout`, `max_output_bytes`, `threads`, `allow_remote_inputs`, `validate` |

### Probe Results

| Type | Fields and methods |
|---|---|
| `MediaProbe` | `format`, `streams`, `duration_seconds()`, `video_stream()`, `audio_stream()`, `has_video()`, `has_audio()` |
| `StreamInfo` | `index`, `kind`, `codec`, `width`, `height`, `fps`, `sample_rate`, `channels`, `duration_seconds`, `bit_rate`, `language`, `title` |
| `FormatInfo` | `name`, `duration_seconds`, `size_bytes`, `bit_rate`, `tags` |
| `Progress` | `out_time_seconds`, `frame`, `fps`, `bitrate_kbps`, `total_size_bytes`, `speed`, `finished` |
| `OutputFile` | `path`, `bytes` |

## Limitations

- Jobs are blocking calls to an external binary. Run them from queue jobs or `spawn_blocking`.
- Storage disks are not abstracted. Pass local paths; download from object storage first, transcode, then upload the result.
- Remote input hostnames are not resolved by this package, as described under Remote Inputs.
- No watermarking, filters beyond scaling, or multi-input composition (concat, overlays). The guarded `extra_args` escape hatch covers single encoder knobs.
- A frame sequence's output cap is measured against its whole directory, so keep storyboard frames in a directory of their own.
- Encoder availability depends on your FFmpeg build. H.264, H.265, VP9, Opus, and WebP encoders are assumed; a build without one fails the job with FFmpeg's own message.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ffmpeg/LICENSE).
