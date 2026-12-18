# rupirate-medialibrary

Attach files and image conversions to any model, for Laravel Rust.

The library stores one `media` row per attached file, generates image conversions such as thumbnails, and serves them back by model and collection. It is inspired by Spatie `spatie/laravel-medialibrary` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Attach files to any model, grouped into named collections.
- Image conversion chains: crop, fit, exact, format, quality, sharpen, blur, grayscale, and watermark.
- Queued conversions, responsive width variants, and PDF and video previews.
- Per-collection disks, collection rules, custom properties, UUIDs, and ordering.
- Add media from a URL, base64 data, or a disk path, with an SSRF guard on URL fetches.
- Events for add, delete, and regeneration, plus custom URL, path, and file-name generators.
- Concept classes for each job: builder, adder, collection query, URLs, files, editor (copy and move), and conversion regenerator.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["medialibrary"] }
```

```bash
# Or with cargo:
cargo add rupirate --features medialibrary
```

Examples use the facade paths (`rupirate::medialibrary::`). If you installed the crate directly, use `rupirate_medialibrary::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-medialibrary = "0.4.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-medialibrary = { path = "../rupirate-medialibrary" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::medialibrary::MediaLibraryServiceProvider);
});
```

Then run the migrations:

```sh
laravel migrate
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::medialibrary::MediaLibrary;

let library = app.resolve::<MediaLibrary>().await;

let media = library
    .adder("post", post_id)
    .collection("images")
    .file_name("hero.jpg")
    .mime_type("image/jpeg")
    .add_bytes(&bytes)
    .await?;

let thumb_url = library.urls().conversion(&media, "thumb");
let original_url = library.urls().original(&media);

let images = library.media("post", post_id, "images").all().await?;
let first = library.media("post", post_id, "images").first().await?;
let bytes = library.files().read_conversion(&media, "thumb")?;
library.editor().delete(media.id).await?;
```

Each concept has its own class, reached from the library: `adder` adds, `media` queries one collection, `urls` builds URLs, `files` reads stored files, `editor` copies, moves, and deletes rows, `conversion_regenerator` rebuilds conversions, and `MediaLibrary::builder` configures a library. The flat `add_media` / `media_for` / `url` methods remain as deprecated shims: existing code compiles with warnings that name the concept-class replacement.

**Note:** Authorization is your app's job. The library performs no ownership checks, so check the caller owns the model before you expose add, read, or delete.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MEDIA_DISK_ROOT` | `storage/app/media` | Directory files are stored under (relative paths resolve against the application base path) |
| `MEDIA_URL_PREFIX` | `/storage/media` | URL prefix files are served from |
| `MEDIA_DISK` | `local` | Disk name recorded on each media row |
| `MEDIA_MAX_FILE_BYTES` | `20971520` | Maximum accepted upload size in bytes |
| `MEDIA_LIST_LIMIT` | `1000` | Maximum rows one collection query returns in one call |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-medialibrary/DOCUMENTATION.md) for the full guide.

## Limitations

- PDF and video previews need `pdftoppm` and `ffmpeg` installed at runtime. Without them those media get no conversions.
- WebP output is lossless in the `image` crate, so `quality()` is ignored for WebP. AVIF output is not supported and the conversion fails instead of producing corrupt bytes.
- Queued conversions need a running queue worker with the framework queue configured. Without one they never run.
- Database behaviour is proven against SQLite only.

## License

Licensed under the [MIT License](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-medialibrary/LICENSE).
