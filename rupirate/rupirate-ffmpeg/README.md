# rupirate-ffmpeg

Video and audio transcoding for Laravel Rust, through the FFmpeg and FFprobe binaries.

The framework stores uploads; it does not transcode them. This package is that step, modeled on pbmedia/laravel-ffmpeg but split into one concept per type instead of one fluent god-builder. It composes with rupirate-medialibrary, which attaches media to models and renders its own first-frame previews. It is not affiliated with Laravel or FFmpeg.

## Features

- Probing with bounded, sanitized results: container, streams, duration, dimensions, frame rate, tags.
- Typed transcode jobs: containers, codecs, and presets are enums; sizes, bitrates, CRF, trims, and metadata are validated numbers and text, never caller-built argument strings.
- Thumbnails at a chosen timestamp, or a capped sequence of frames.
- HLS exports: a rendition ladder, variant playlists and segments, and a master playlist.
- Progress callbacks while a transcode runs.
- Safe by default: no shell, local-file inputs with a `file`-only protocol whitelist, canonicalized paths, symlink and traversal refusal, metadata stripped, and a timeout plus output-size cap enforced while the job runs.
- Honest binary errors: a missing `ffmpeg` is named, with the setting that points at it.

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

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::ffmpeg::FfmpegServiceProvider);
})
```

You also need the `ffmpeg` and `ffprobe` binaries on the server. Set `FFMPEG_REQUIRE_BINARY=true` in production so a missing install fails the boot, not the first job.

## Quick Start

```rust
use rupirate::ffmpeg::Ffmpeg;

let ffmpeg = laravel::resolve::<Ffmpeg>().await?;

// What did the user actually upload?
let probe = ffmpeg.probe("storage/uploads/intro.mp4")?;
let height = probe.video_stream().and_then(|stream| stream.height);

// A 720p web rendition. Jobs block, so run them in a queue job.
ffmpeg
    .transcoder("storage/uploads/intro.mp4", "storage/videos/intro-720p.mp4")
    .fit_height(720)
    .crf(23)
    .run()?;

// A poster frame at 3 seconds.
ffmpeg
    .thumbnails("storage/uploads/intro.mp4")
    .width(640)
    .capture(3.0, "storage/videos/intro-poster.jpg")?;
```

## Configuration

| Variable | Default | Meaning |
| --- | --- | --- |
| `FFMPEG_BINARY` | `ffmpeg` | The `ffmpeg` binary: a name on `PATH` or a path. |
| `FFPROBE_BINARY` | `ffprobe` | The `ffprobe` binary: a name on `PATH` or a path. |
| `FFMPEG_TIMEOUT_SECONDS` | `1800` | Seconds one job may run before it is killed. |
| `FFMPEG_MAX_OUTPUT_BYTES` | `2147483648` | Largest output one job may produce, checked while it runs. |
| `FFMPEG_THREADS` | `0` | Encoder threads. `0` lets FFmpeg choose. |
| `FFMPEG_ALLOW_REMOTE_INPUTS` | `false` | Allow `https://` media inputs. See the guide before enabling. |
| `FFMPEG_REQUIRE_BINARY` | `false` | Fail the boot when the binaries cannot run. |

## Documentation

The full guide is in [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ffmpeg/DOCUMENTATION.md).

## Limitations

- Jobs are blocking calls to an external binary. Run them from queue jobs or `spawn_blocking`, never directly in a request handler.
- Inputs are local files by default. Remote `https` inputs are opt-in and policed, but hostnames are not resolved by this package, so a public name resolving to a private address is not caught here.
- Storage disks are not abstracted: pass local paths. Download from object storage first, transcode, then upload the result.
- No watermarking, filters beyond scaling, or multi-input composition (concat, overlays) in this version. The guarded `extra_args` escape hatch covers single encoder knobs.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-ffmpeg/LICENSE).
