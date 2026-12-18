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
- [Limitations](#limitations)
- [License](#license)

## Introduction

rupirate-ffmpeg transcodes video and audio for Laravel Rust through the `ffmpeg` and `ffprobe` binaries. The framework stores uploads; this package turns an uploaded file into the renditions your application serves: a 720p MP4, a poster frame, an HLS ladder, an MP3.

The running example in this guide is a course platform. Students upload lesson videos, and the application probes each upload, stores a 720p rendition with a poster frame, and exports an HLS ladder for the player.

Each job type is its own type. `Ffmpeg` is the entry point, `MediaProbe` is what probing returns, `Transcoder` is one transcode, `Thumbnails` extracts still frames, and `HlsStream` writes a streaming ladder. Codecs, containers, and presets are enums, so a job is built from typed options, never from an argument string you assemble.

> [!NOTE]
> Jobs block while FFmpeg runs. Call them from a queue job or `tokio::task::spawn_blocking`, never directly in a request handler.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["ffmpeg"] }
```

```bash
# Or with cargo:
cargo add rupirate --features ffmpeg
```

Examples use the facade paths (`rupirate::ffmpeg::`). If you installed the crate directly, use `rupirate_ffmpeg::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-ffmpeg = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-ffmpeg = { path = "../rupirate-ffmpeg" }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::ffmpeg::FfmpegServiceProvider);
})
```

Install FFmpeg on the server as well; the package runs the `ffmpeg` and `ffprobe` binaries and does not bundle them. Set `FFMPEG_REQUIRE_BINARY=true` in production so a missing install fails the application boot with the binary named, instead of failing the first upload job.

## Getting Started

Resolve the `Ffmpeg` service and probe the upload before you trust anything about it:

```rust
use rupirate::ffmpeg::Ffmpeg;

let ffmpeg = laravel::resolve::<Ffmpeg>().await?;
let probe = ffmpeg.probe("storage/uploads/lesson.mp4")?;

if !probe.has_video() {
    // Reject the upload: it is not a video.
}
let duration = probe.duration_seconds();
```

Then queue the rendition work. Inside the queue job, the transcode is one builder chain:

```rust
ffmpeg
    .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
    .fit_height(720)
    .crf(23)
    .run()?;
```

The output directory must exist. The output file must not exist yet, unless you enable `overwrite(true)`.

## Probing

Probing lives in `src/probe.rs`. `probe` runs FFprobe and returns a `MediaProbe`: the container (`format`) and the `streams` inside it.

```rust
let probe = ffmpeg.probe("storage/uploads/lesson.mp4")?;
let video = probe.video_stream().expect("checked has_video");
let (width, height) = (video.width, video.height);
let fps = video.fps;
let audio = probe.audio_stream();
```

`StreamInfo` carries the codec name, dimensions, frame rate, sample rate, channels, duration, bitrate, and the `language` and `title` tags. `FormatInfo` carries the container name, duration, size, bitrate, and metadata tags.

Metadata inside a media file is untrusted text when the file came from an upload. Probe results are bounded before you see them: at most 64 streams and 32 tags, strings stripped of control characters and truncated, numbers clamped to finite ranges. Treat tag values as display text to escape, never as markup or log lines.

## Transcoding

Transcoding lives in `src/transcode.rs`. `ffmpeg.transcoder(input, output)` starts a job; the defaults are MP4 with H.264 video and AAC audio, metadata stripped, and faststart on, which suits a web rendition.

```rust
let outcome = ffmpeg
    .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
    .fit_height(720)
    .crf(23)
    .run()?;
let bytes = outcome.output.bytes;
```

`run` returns the output path, its size, and the elapsed time. On any failure the partial output is removed, so a half-written file is never mistaken for a finished rendition.

### Containers and Codecs

Pick the container and codecs as enums. The output extension must match the container, and incompatible pairs fail before FFmpeg starts, with the combination named.

```rust
use rupirate::ffmpeg::{AudioCodec, Container, VideoCodec};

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
```

| Container | Video codecs | Audio codecs |
| --- | --- | --- |
| `Mp4`, `Mov` | H.264, H.265, copy, none | AAC, copy, none |
| `WebM` | VP9, copy, none | Opus, copy, none |
| `Matroska` | any | any |
| `Mp3` | none | MP3, copy |
| `M4a` | none | AAC, copy |
| `Wav` | none | PCM, copy |
| `Ogg` | none | Opus, Vorbis, copy |
| `Gif` | any | none |

`VideoCodec::Copy` cannot resize, change frame rate, or set quality; the job says so instead of silently ignoring the option.

### Sizing and Quality

`fit_height(720)` scales to 720 pixels tall and keeps the aspect ratio. `fit_width` does the same by width, and `resize(width, height)` sets exact dimensions. Dimensions must be even and between 16 and 16384.

```rust
use rupirate::ffmpeg::Preset;

ffmpeg
    .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
    .fit_height(720)
    .crf(23)
    .preset(Preset::Slow)
    .fps(30.0)
    .run()?;
```

`crf` is constant quality: 0 to 51 for H.264 and H.265, 0 to 63 for VP9, lower is better. `video_bitrate_kbps` targets a bitrate instead. `preset` trades encode time for file size on H.264 and H.265.

### Trimming

`start_at` seeks into the input before decoding, so trimming a long lesson is fast. `duration` caps how much media is written.

```rust
ffmpeg
    .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-preview.mp4")
    .start_at(30.0)
    .duration(15.0)
    .fit_height(360)
    .run()?;
```

### Audio

Audio-only jobs use an audio container with `VideoCodec::None`:

```rust
use rupirate::ffmpeg::{AudioCodec, Container, VideoCodec};

ffmpeg
    .transcoder("storage/uploads/lesson.mp4", "storage/audio/lesson.mp3")
    .container(Container::Mp3)
    .video_codec(VideoCodec::None)
    .audio_codec(AudioCodec::Mp3)
    .audio_bitrate_kbps(128)
    .audio_channels(2)
    .audio_sample_rate(44_100)
    .run()?;
```

To drop audio from a video, set `audio_codec(AudioCodec::None)`.

### Metadata

Input metadata is stripped by default. Uploads carry location and device tags you rarely want to republish. Set the tags you do want, or keep the input's with `keep_metadata(true)`.

```rust
ffmpeg
    .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
    .metadata("title", "Lesson 4: Ownership")
    .run()?;
```

Metadata keys are lowercase letters, digits, and underscores. Values are plain text without control characters, at most 512 characters.

### Progress

`on_progress` receives updates while the job runs: media seconds written, frame count, frame rate, bitrate, bytes, and speed as a multiple of real time. The final update has `finished` set.

```rust
ffmpeg
    .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
    .on_progress(|progress| {
        println!("{:.1}s written at {:?}x", progress.out_time_seconds, progress.speed);
    })
    .run()?;
```

Divide `out_time_seconds` by the probed duration for a percentage.

### The Escape Hatch

`extra_args` passes extra FFmpeg output options for the encoder knob the builder does not model. It is an escape hatch, not the API.

```rust
ffmpeg
    .transcoder("storage/uploads/lesson.mp4", "storage/videos/lesson-720p.mp4")
    .extra_args(vec!["-tune".into(), "animation".into()])
    .run()?;
```

> [!WARNING]
> Arguments that would undo this package's guarantees are refused: a second input (`-i`), protocol whitelist changes, overwrite control (`-y`, `-n`), script filters, a forced format (`-f`), and any URL. At most 32 arguments.

You can inspect the exact argument vector a job will run with `args()`, which validates everything without spawning FFmpeg. That is useful in tests and logs.

## Thumbnails

Thumbnails live in `src/thumbnail.rs`. Capture one frame at a timestamp:

```rust
use rupirate::ffmpeg::ImageFormat;

ffmpeg
    .thumbnails("storage/uploads/lesson.mp4")
    .width(640)
    .format(ImageFormat::Jpeg)
    .quality(80)
    .capture(3.0, "storage/videos/lesson-poster.jpg")?;
```

Without a width, frames keep the source size, capped at 1920 pixels wide. A timestamp past the end of the video is an error, not an empty file.

For a storyboard, capture a sequence. The pattern file name carries exactly one `%0Nd` placeholder, and `max_frames` caps how many frames are written.

```rust
let frames = ffmpeg
    .thumbnails("storage/uploads/lesson.mp4")
    .width(320)
    .sequence(10.0, "storage/videos/storyboard/frame-%04d.jpg", 60)?;
```

## HLS Streaming

HLS exports live in `src/hls.rs`. One job writes a master playlist plus one variant directory per rendition, each with its own playlist and segments.

```rust
use rupirate::ffmpeg::HlsVariant;

let outcome = ffmpeg
    .hls("storage/uploads/lesson.mp4", "storage/streams/lesson")
    .variants(vec![
        HlsVariant::new(360, 800, 96),
        HlsVariant::new(720, 2800, 128),
        HlsVariant::new(1080, 5000, 160),
    ])
    .segment_seconds(6)
    .run()?;
let master = outcome.master_playlist; // storage/streams/lesson/index.m3u8
```

`HlsVariant::standard_ladder()` is the 360p, 720p, and 1080p ladder above, and it is the default. Serve the output directory as static files and point the player at `index.m3u8`. Keyframes land on segment boundaries, so every segment starts cleanly.

The output directory is created when missing. A non-empty directory needs `overwrite(true)`.

## Remote Inputs

Inputs are local files by default, and FFmpeg runs with a `file`-only protocol whitelist. A crafted container that references playlists or segments cannot turn a job into a network or extra-file reader.

Remote media is opt-in, because a media URL is a server-side request forgery vector:

```rust
use rupirate::ffmpeg::MediaInput;

ffmpeg
    .transcoder(
        MediaInput::remote("https://cdn.example.com/lesson.mp4"),
        "storage/videos/lesson-720p.mp4",
    )
    .run()?;
```

That job only runs when `FFMPEG_ALLOW_REMOTE_INPUTS=true`. Even then, only `https` URLs without credentials and without a private, loopback, link-local, or local-name host are accepted, and the protocol whitelist widens only to what an `https` fetch needs.

> [!WARNING]
> Hostnames are not resolved by this package. A public name that resolves to a private address is not caught here. If remote inputs matter to you, put egress rules on the host as well.

A URL passed as a plain path is treated as a file path, never fetched. Remote input is always explicit through `MediaInput::remote`.

## Errors

Every failure is an `FfmpegError`. Match on it, or convert it with `into_laravel_error()` in a handler; the status is 422 for input the caller chose badly, 503 when the server is missing its FFmpeg install, and 504 on timeout.

| Variant | Meaning |
| --- | --- |
| `Configuration` | A setting or builder option is out of range; the message names it. |
| `InvalidInput` | The input is missing, not a file, or a refused remote URL. |
| `InvalidOutput` | The output is a symlink, a directory, the input itself, in a missing directory, has the wrong extension, or exists without overwrite. |
| `BinaryNotFound` | The configured binary does not exist. Install FFmpeg or fix the setting. |
| `BinaryNotExecutable` | The binary exists but cannot be executed. |
| `Timeout` | The job ran past its timeout and was killed; partial output was removed. |
| `OutputTooLarge` | The output crossed its byte cap mid-job; the job was killed and partial output removed. |
| `Failed` | FFmpeg exited with a failure; the scrubbed stderr tail says why. |
| `MalformedProbeOutput` | FFprobe's answer was not parseable or was oversized. |
| `Io` | A filesystem operation outside the job failed. |

`is_retryable()` is true for timeouts and output-cap breaches, which might pass with different limits. Error text never contains a remote input URL: FFmpeg echoes it on failure, so it is scrubbed before the stderr tail reaches you.

## Configuration

Configuration lives in `src/config.rs`. The provider discovers the `FfmpegConfig` section from the environment; applications override it in `src/config/` like any other section.

| Variable | Default | Meaning |
| --- | --- | --- |
| `FFMPEG_BINARY` | `ffmpeg` | The `ffmpeg` binary: a name on `PATH` or a path. |
| `FFPROBE_BINARY` | `ffprobe` | The `ffprobe` binary: a name on `PATH` or a path. |
| `FFMPEG_TIMEOUT_SECONDS` | `1800` | Seconds one job may run before it is killed (1 to 86400). |
| `FFMPEG_MAX_OUTPUT_BYTES` | `2147483648` | Largest output one job may produce, checked while it runs. |
| `FFMPEG_THREADS` | `0` | Encoder threads, at most 256. `0` lets FFmpeg choose. |
| `FFMPEG_ALLOW_REMOTE_INPUTS` | `false` | Allow `https://` media inputs through `MediaInput::remote`. |
| `FFMPEG_REQUIRE_BINARY` | `false` | Fail the boot when the binaries cannot run. |

For a second configuration, such as tighter limits for user uploads, build settings directly:

```rust
use std::time::Duration;
use rupirate::ffmpeg::{Ffmpeg, FfmpegSettings};

let uploads = Ffmpeg::from_settings(
    FfmpegSettings::new()
        .timeout(Duration::from_secs(600))
        .max_output_bytes(500 * 1024 * 1024),
)?;
```

Invalid settings fail at construction, with the setting named. Invalid environment configuration fails the application boot the same way.

## Limitations

- Jobs are blocking calls to an external binary. Run them from queue jobs or `spawn_blocking`.
- Storage disks are not abstracted. Pass local paths; download from object storage first, transcode, then upload the result.
- Remote input hostnames are not resolved by this package, as described under Remote Inputs.
- No watermarking, filters beyond scaling, or multi-input composition (concat, overlays) in this version. The guarded `extra_args` escape hatch covers single encoder knobs.
- A frame sequence's output cap is measured against its whole directory, so keep storyboard frames in a directory of their own.
- Encoder availability depends on your FFmpeg build. H.264, H.265, VP9, Opus, and WebP encoders are assumed; a build without one fails the job with FFmpeg's own message.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ffmpeg/LICENSE).
