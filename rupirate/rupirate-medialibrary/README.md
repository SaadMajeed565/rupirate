# rupirate-medialibrary

[![crates.io](https://img.shields.io/crates/v/rupirate-medialibrary.svg)](https://crates.io/crates/rupirate-medialibrary)
[![downloads](https://img.shields.io/crates/d/rupirate-medialibrary.svg)](https://crates.io/crates/rupirate-medialibrary)
[![license](https://img.shields.io/crates/l/rupirate-medialibrary.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-medialibrary/LICENSE)
[![docs.rs](https://docs.rs/rupirate-medialibrary/badge.svg)](https://docs.rs/rupirate-medialibrary)

Attach files and image conversions to any model in your Laravel Rust app. The library stores one `media` row per attached file, generates image conversions such as thumbnails and previews, and serves the files back by model and collection, so uploads, galleries, and downloads all run through one API instead of hand-rolled file handling per model.

## Features

- Attach files to any model, grouped into named collections.
- Image conversion chains: crop, fit, exact, format, quality, sharpen, blur, grayscale, and watermark.
- Queued conversions, responsive width variants, and PDF and video previews.
- Per-collection disks, collection rules, custom properties, UUIDs, and ordering.
- Add media from a URL, base64 data, or a disk path, with an SSRF guard on URL fetches.
- Events for add, delete, and regeneration, plus custom URL, path, and file-name generators.
- Concept classes for each job: builder, adder, collection query, URLs, files, editor (copy and move), and conversion regenerator.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["medialibrary"] }
```

```bash
# Or with cargo:
cargo add rupirate --features medialibrary
```

Examples use the facade paths (`rupirate::medialibrary::`). If you installed the crate directly, use `rupirate_medialibrary::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-medialibrary = "0.5.0"
```

Register the provider:

```rust
use laravel::Application;
use rupirate::medialibrary::MediaLibraryServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(MediaLibraryServiceProvider);
});
```

The provider registers the `MediaLibrary` service, the `media:clear` and `media:regenerate` commands, and the migrations. Then run the migrations:

```sh
laravel migrate
```

## Quick Start

Attach a hero image to post 42, then read its thumbnail back. Image files get the default `thumb` (150x150) and `preview` (800x800) conversions on attach:

```rust
use laravel::resolve;
use rupirate::medialibrary::MediaLibrary;

async fn attach_hero(bytes: &[u8]) -> laravel::Result<String> {
    let library = resolve::<MediaLibrary>().await?;
    let post_id = 42;

    let media = library
        .adder("post", post_id)
        .collection("images")
        .file_name("hero.jpg")
        .mime_type("image/jpeg")
        .add_bytes(bytes)
        .await?;

    let thumb_url = library.urls().conversion(&media, "thumb");
    let images = library.media("post", post_id, "images").all().await?;
    assert_eq!(images.len(), 1);

    Ok(thumb_url)
}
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

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-medialibrary/DOCUMENTATION.md) for the full guide: conversions, queued conversions, responsive images, PDF and video previews, disks, collections, custom properties, events, generators, commands, and the configuration and API references.

## Limitations

- PDF and video previews need `pdftoppm` and `ffmpeg` installed at runtime. Without them those media get no conversions.
- WebP output is lossless in the `image` crate, so `quality()` is ignored for WebP. AVIF output is not supported and the conversion fails instead of producing corrupt bytes.
- Queued conversions need a running queue worker with the framework queue configured. Without one they never run.
- Database behaviour is proven against SQLite only.
- There is no typed validation error: invalid input surfaces as the framework's generic error, so a handler propagating it answers `500`, not `422`. Validate user input first when you need a `422`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-medialibrary/LICENSE).
