# rupirate-ffmpeg

[![crates.io](https://img.shields.io/crates/v/rupirate-ffmpeg.svg)](https://crates.io/crates/rupirate-ffmpeg)
[![downloads](https://img.shields.io/crates/d/rupirate-ffmpeg.svg)](https://crates.io/crates/rupirate-ffmpeg)
[![license](https://img.shields.io/crates/l/rupirate-ffmpeg.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ffmpeg/LICENSE)
[![docs.rs](https://docs.rs/rupirate-ffmpeg/badge.svg)](https://docs.rs/rupirate-ffmpeg)

Video and audio transcoding for Laravel Rust through the FFmpeg and FFprobe binaries. You probe an upload to learn what it really is, transcode it into the renditions your application serves, extract poster frames, and export an HLS ladder for adaptive streaming. Jobs are typed builders, one concept per type, so containers, codecs, and presets are enums and sizes and bitrates are validated numbers, never argument strings you assemble.

## Features

- Probing with bounded, sanitized results: container, streams, duration, dimensions, frame rate, and tags.
- Typed transcode jobs for MP4, WebM, Matroska, MOV, MP3, M4A, WAV, Ogg, and GIF, with H.264, H.265, VP9, AAC, Opus, MP3, Vorbis, PCM, copy, and none as codec choices.
- Sizing, quality, trimming, audio, metadata, faststart, overwrite, and progress options on one builder.
- Thumbnails at a chosen timestamp, or a capped sequence of frames for a storyboard.
- HLS exports: a rendition ladder, variant playlists and segments, and a master playlist.
- Safe by default: no shell, local-file inputs with a `file`-only protocol whitelist, canonicalized paths, symlink and traversal refusal, metadata stripped, and a timeout plus output-size cap enforced while the job runs.
- Honest binary errors: a missing `ffmpeg` or `ffprobe` is named, with the setting that points at it.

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

Examples use the facade paths (`rupirate::ffmpeg::`). If you installed the crate directly, use `rupirate_ffmpeg::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-ffmpeg = "0.2.0"
```

Register the provider:

```rust
use laravel::Application;
use rupirate::ffmpeg::FfmpegServiceProvider;

fn register() {
    Application::configure().with_providers(|providers| {
        providers.add(FfmpegServiceProvider);
    });
}
```

The provider discovers the `FFMPEG_*` configuration and registers a ready `Ffmpeg` service for handlers and queue jobs to resolve. There are no migrations. You also need the `ffmpeg` and `ffprobe` binaries on the server. Set `FFMPEG_REQUIRE_BINARY=true` in production so a missing install fails the boot, not the first job.

## Quick Start

Probe a lesson upload, write a 720p rendition, and capture a poster frame. Jobs block while FFmpeg runs, so this belongs in a queue job:

```rust
use rupirate::ffmpeg::{Ffmpeg, Result};

fn process_lesson(ffmpeg: &Ffmpeg) -> Result<u64> {
    let probe = ffmpeg.probe("storage/uploads/lesson.mp4")?;
    let height = probe.video_stream().and_then(|stream| stream.height);
    assert!(height.is_some() || !probe.has_video());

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

Resolve `Ffmpeg` from the container in your handler or job and pass it in, or build one with `Ffmpeg::new()` outside an application. The output directory must exist, and the output file must not exist yet unless you enable `overwrite(true)`.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `FFMPEG_BINARY` | `ffmpeg` | The `ffmpeg` binary: a name on `PATH` or a path |
| `FFPROBE_BINARY` | `ffprobe` | The `ffprobe` binary: a name on `PATH` or a path |
| `FFMPEG_TIMEOUT_SECONDS` | `1800` | Seconds one job may run before it is killed |
| `FFMPEG_MAX_OUTPUT_BYTES` | `2147483648` | Largest output one job may produce, checked while it runs |
| `FFMPEG_THREADS` | `0` | Encoder threads. `0` lets FFmpeg choose |
| `FFMPEG_ALLOW_REMOTE_INPUTS` | `false` | Allow `https://` media inputs through `MediaInput::remote` |
| `FFMPEG_REQUIRE_BINARY` | `false` | Fail the boot when the binaries cannot run |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ffmpeg/DOCUMENTATION.md) for the full guide: probing, transcoding, thumbnails, HLS streaming, remote inputs, errors, and the configuration and API references.

## Limitations

- Jobs are blocking calls to an external binary. Run them from queue jobs or `tokio::task::spawn_blocking`, never directly in a request handler.
- Inputs are local files by default. Remote `https` inputs are opt-in and policed, but hostnames are not resolved by this package, so a public name resolving to a private address is not caught here.
- Storage disks are not abstracted: pass local paths. Download from object storage first, transcode, then upload the result.
- No watermarking, filters beyond scaling, or multi-input composition (concat, overlays). The guarded `extra_args` escape hatch covers single encoder knobs.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ffmpeg/LICENSE).
