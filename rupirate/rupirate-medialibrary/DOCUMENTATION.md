# rupirate-medialibrary


- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Attaching Files](#attaching-files)
  - [Listing and Reading](#listing-and-reading)
  - [Deleting](#deleting)
- [Image Conversions](#image-conversions)
  - [Conversion Chains](#conversion-chains)
  - [Formats and Quality](#formats-and-quality)
  - [Watermarks](#watermarks)
  - [Regenerating Conversions](#regenerating-conversions)
- [Queued Conversions](#queued-conversions)
- [Responsive Images](#responsive-images)
- [PDF and Video Previews](#pdf-and-video-previews)
- [Disks](#disks)
- [Collections](#collections)
- [Custom Properties](#custom-properties)
- [UUIDs](#uuids)
- [Ordering](#ordering)
- [Adding from a URL, Base64, or Disk](#adding-from-a-url-base64-or-disk)
  - [From a URL](#from-a-url)
  - [From Base64](#from-base64)
  - [From Disk](#from-disk)
- [Events](#events)
- [Clearing by Collection](#clearing-by-collection)
- [Copying and Moving](#copying-and-moving)
- [Custom Generators](#custom-generators)
  - [URL Generator](#url-generator)
  - [Path Generator](#path-generator)
  - [File-Name Generator](#file-name-generator)
- [Conversions per Model and Collection](#conversions-per-model-and-collection)
- [Image Optimizer Hook](#image-optimizer-hook)
- [Commands](#commands)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Concept Classes](#concept-classes)
  - [Media](#media)
  - [Conversions](#conversions)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-medialibrary` attaches files to any model in your Laravel Rust app. You attach a file, the library stores it on disk and records one `media` row for it, and you read it back by model and collection. The code lives in `src/library.rs` and `src/media.rs`.

The core concepts are short:

- A `Media` row records one attached file. It holds the owning model, the collection, the file name, the MIME type, the disk, the size, and the generated conversions.
- A model is identified by a `model_type` string and a `model_id` integer, so any model can own media without a foreign key.
- A collection is a named group of a model's media, such as `images` or `downloads`.
- A conversion is a named manipulation of an image, such as a thumbnail. Conversions are stored beside the original and served by URL.
- A disk root is the directory media files live under. A URL prefix is the public path your app serves that directory from.

`MediaLibrary` is the entry point, not the whole API. Each concept has its own class, reached from the library:

| Concept | Class | Entry point |
|---|---|---|
| Configuring a library | `MediaLibraryBuilder` in `src/builder.rs` | `MediaLibrary::builder(&config)` |
| Adding a file | `MediaAdder` in `src/adder.rs` | `library.adder("post", 42)` |
| Querying one collection | `MediaQuery` in `src/query.rs` | `library.media("post", 42, "images")` |
| Building URLs | `MediaUrls` in `src/urls.rs` | `library.urls()` |
| Reading stored files | `MediaFiles` in `src/files.rs` | `library.files()` |
| Editing rows (copy, move, delete) | `MediaEditor` in `src/editor.rs` | `library.editor()` |
| Regenerating conversions | `ConversionRegenerator` in `src/regenerator.rs` | `library.conversion_regenerator()` |

The flat methods on `MediaLibrary` (`add_media`, `media_for`, `url`, `read`, `delete_media`, and the `with_*` builders) remain as deprecated shims and do the same work, so existing code compiles with warnings that name the replacement. New code uses the concept classes, which keep each call's arguments together instead of repeating the model, collection, and `Option` arguments on every call.

The running example in this guide is a `Post` model. The post has id `42`, its images live in the `images` collection, and its main image is a file named `hero`. Every section uses the same names, so you can follow one post from attach to delete.

Examples use the facade paths (`rupirate::medialibrary::`). If you installed the crate directly, swap the prefix for `rupirate_medialibrary::` and every example works unchanged.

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


The provider registers the `MediaLibrary` singleton, the `media:clear` command, and the migrations. It also discovers the `#[command]` functions in the crate, which registers `media:regenerate`.

Run the migrations to create the `media` table:

```sh
laravel migrate
```

| Migration | What it creates |
|---|---|
| `database/migrations/2026_12_02_000001_create_media_table.rs` | The `media` table with `model_type`, `model_id`, `collection_name`, `name`, `file_name`, `mime_type`, `disk`, `size`, `conversions`, `order_column`, and timestamps, plus an index on model and collection |
| `database/migrations/2026_12_06_000002_add_media_features.rs` | Nullable `uuid`, `custom_properties`, and `responsive_images` columns, plus an index on `uuid` |

The second migration is forward-only and it leaves existing rows untouched. Rows created before it keep `uuid`, `custom_properties`, and `responsive_images` as `None`.

## Getting Started

Resolve the library from the container and attach the post's hero image. The code in this section lives in `src/library.rs`.

```rust
use laravel::resolve;
use rupirate::medialibrary::MediaLibrary;

async fn attach_hero() -> laravel::Result<String> {
    let library = resolve::<MediaLibrary>().await?;
    let post_id = 42;
    let bytes = std::fs::read("hero.jpg")?;

    let media = library
        .adder("post", post_id)
        .collection("images")
        .file_name("hero.jpg")
        .mime_type("image/jpeg")
        .add_bytes(&bytes)
        .await?;

    Ok(library.urls().conversion(&media, "thumb"))
}
```

The call stores `hero.jpg` under `<disk root>/1/` (the media id is `1` here) and records one `media` row for it. Image files also get the default conversions, `thumb` at 150x150 and `preview` at 800x800, stored under `<disk root>/1/conversions/`.

You serve the files by URL or read their bytes back:

```rust
let thumb_url = library.urls().conversion(&media, "thumb");
let original_url = library.urls().original(&media);
let thumb_bytes = library.files().read_conversion(&media, "thumb")?;
```

`conversion` returns `/storage/media/1/conversions/thumb-hero.jpg` for the thumbnail and `/storage/media/1/hero.jpg` for the original. Your app serves the disk root at the configured URL prefix, for example through the `public` disk or a route that calls `read`.

## Attaching Files

Adding is the `MediaAdder` builder in `src/adder.rs`. You name the owner once, set the collection, display name, stored file name, claimed MIME type, and custom properties as steps, and finish with the source. The name defaults to the file name's stem, the collection to `default`, and the MIME type to the sniffed type.

```rust
let media = library
    .adder("post", post_id)
    .collection("images")
    .name("hero")
    .file_name("hero.jpg")
    .mime_type("image/jpeg")
    .property("alt", serde_json::json!("The post hero image"))
    .add_bytes(&bytes)
    .await?;
```

The flat `add_media(model_type, model_id, collection, name, file_name, bytes, mime_type)` call in `src/library.rs` remains as a deprecated shim and stores the same row.

The attach is atomic. The row is inserted first, then the file and its conversions are written. Any failure in the disk phase deletes the row and removes the media directory, so a failed attach never leaves a row or a file behind.

The library checks the bytes before it stores anything. It sniffs the content type from the bytes and compares it with the claimed MIME type. A claim in a different family than the content is rejected, so HTML claimed as an image and an image claimed as HTML both fail. A claim in the same family is kept, and no claim stores the sniffed type. Plain text is the fallback bucket, so a text claim is kept for text bytes, but an HTML or SVG claim is only honoured when the bytes actually sniff as that type. Markup later in a text file must not be stored under an active content type. A claimed MIME type longer than 255 characters, or holding control characters, is rejected.

Size and metadata have hard caps. Files larger than `MEDIA_MAX_FILE_BYTES` (20 MiB by default) are rejected before anything is written. The `model_type`, `collection`, and `name` strings are capped at 255 characters, the file name is capped at 255 bytes, and an empty `model_type` or `collection` is rejected. Custom properties are capped at 64 KiB of JSON. A file name is also sanitized to a single path segment, so a `../` in the name cannot escape the media directory.

There is one failure mode to know. When the bytes sniff as an image type but cannot be decoded, the attach fails and nothing is stored. When the bytes sniff as non-image text but were claimed as an image, the attach succeeds with no conversions, which is the specified behaviour for text spoofed as an image. Claimed as HTML or SVG, the same bytes are rejected instead.

**Warning:** Authorization is your app's job. The library performs no ownership checks, so any holder of a `MediaLibrary` can read or delete any model's media by id. Check the caller owns the model before you expose add, read, or delete, for example by wrapping your upload handlers in the framework's `Authenticated` guard.

### Listing and Reading

Query one collection with `MediaQuery` in `src/query.rs`. You bind the model and collection once, then list, count, reorder, or clear without repeating them.

```rust
let images = library.media("post", post_id, "images");
let all = images.all().await?;
let first = images.first().await?;
let count = images.count().await?;
let has_any = images.has_any().await?;
```

`all` returns rows ordered by `order_column`, then by id, and it is capped at `MEDIA_LIST_LIMIT` (1000 by default). Use `limited(limit)` for a different cap, or `paged(limit, offset)` to page through more rows. A page is capped at 10000 rows whatever limit you ask for, so a request-supplied limit cannot load a whole collection into memory. `first` uses `LIMIT 1` and returns `None` when the collection is empty. The flat `media_for`, `media_for_limited`, `media_for_paged`, and `first_media` methods remain as deprecated shims.

Read a stored file with `MediaFiles` in `src/files.rs`, and build its URL with `MediaUrls` in `src/urls.rs`. Each has an original form and a conversion form, so no `Option` argument decides which file you mean.

```rust
let bytes = library.files().read_conversion(&media, "thumb")?;
let url = library.urls().conversion(&media, "thumb");
let path = library.files().conversion_path(&media, "thumb");
```

File names in URLs are percent-encoded, so a space, `?`, or `#` in a file name cannot inject a query string or a fragment into the URL. The conversion file name's extension matches the output bytes, so a JPEG original's thumbnail links to `thumb-hero.jpg`, not `thumb-hero.png`.

### Deleting

Delete one media row and its files with the editor in `src/editor.rs`.

```rust
let deleted = library.editor().delete(media.id).await?;
```

The method returns `false` when no row with that id exists. Files are removed before the row, so a failure leaves the row in place and a retry works. Deleting also fires the `MediaDeleted` event, which the [Events](#events) section covers.

## Image Conversions

A conversion is a manipulation chain applied to an image, defined by the `Conversion` struct in `src/media.rs`. The library generates conversions for every image it attaches, and it stores the conversion names on the `media` row in the `conversions` JSON column.

The default conversions are `thumb` at 150x150 and `preview` at 800x800. Replace them with the builder in `src/builder.rs` on a library built directly from a config. The `with_*` methods on `MediaLibrary` do the same thing and remain as deprecated shims:

```rust
use rupirate::medialibrary::{Conversion, MediaLibrary, MediaLibraryConfig};

let config = MediaLibraryConfig {
    disk_root: "storage/app/media".to_string(),
    url_prefix: "/storage/media".to_string(),
    disk: "local".to_string(),
    max_file_bytes: 20_971_520,
    list_limit: 1000,
};
let library = MediaLibrary::builder(&config)
    .conversions(vec![Conversion::new("card", 600, 400)])
    .build();
```

Duplicate conversion names are dropped, with the first one winning, and empty or over-long names are dropped. At most 100 conversions are kept per set, conversion dimensions are clamped to 8192 pixels per side and 16.7 megapixels in total, sharpen and blur sigmas are clamped to 100, and watermark images are capped at 8 MiB, so a conversion definition cannot request unbounded image work. Two conversions with the same name would silently overwrite each other on disk and in the `conversions` JSON, so the library refuses to keep both.

**Note:** `MediaLibraryConfig` is an exhaustive struct literal. When you build one by hand, you must set every field, including `list_limit`.

### Conversion Chains

`Conversion::new(name, width, height)` is the fit shorthand. It scales the image to fit inside the width by height box and preserves the aspect ratio. Chain builder methods to add more steps. The `format` step takes an `ImageFormat` from the `image` crate, so add `image = "0.25"` to your dependencies when you name one:

```rust
use image::ImageFormat;
use rupirate::medialibrary::{Conversion, Watermark, WatermarkPosition};

let mut watermark = Watermark::new(std::fs::read("logo.png")?);
watermark.position = WatermarkPosition::TopRight;
watermark.opacity = 0.8;

let conversions = vec![
    Conversion::new("card", 600, 400).crop(),
    Conversion::new("wide", 1200, 600).exact().grayscale(),
    Conversion::new("small", 200, 200).format(ImageFormat::WebP).quality(80),
    Conversion::new("soft", 800, 800).blur(2.0).sharpen(1.0),
    Conversion::new("marked", 800, 800).watermark(watermark),
];
```

Each builder does one thing:

| Builder | Effect |
|---|---|
| `crop()` | Scales to fill the box, then center-crops to the exact dimensions |
| `exact()` | Stretches to the exact dimensions and ignores the aspect ratio |
| `format(format)` | Forces the output format to PNG, JPEG, WebP, GIF, BMP, or TIFF |
| `quality(quality)` | Sets the JPEG quality from 1 to 100, clamped, default 85 |
| `sharpen(amount)` | Sharpens with an unsharp mask of the given sigma |
| `blur(sigma)` | Blurs with a Gaussian of the given sigma |
| `grayscale()` | Converts the image to grayscale |
| `watermark(watermark)` | Blends an image watermark over the conversion |
| `queued()` | Generates the conversion on the queue instead of synchronously, see [Queued Conversions](#queued-conversions) |
| `perform_on_collections([...])` | Runs the conversion only for the listed collections, see [Conversions per Model and Collection](#conversions-per-model-and-collection) |

The steps run in a fixed order: fit, sharpen, blur, grayscale, then watermark. A conversion that fails to generate is skipped and the attach still succeeds, so one bad conversion never blocks an upload.

### Formats and Quality

The default output format is the original image's format. A JPEG original's thumbnail is JPEG bytes named `.jpg`, and a PNG original's thumbnail is PNG bytes named `.png`. An explicit `format()` overrides the original format, and the file-name extension always matches the output bytes.

```rust
let conversion = Conversion::new("thumb", 150, 150).format(ImageFormat::WebP);
let file_name = conversion.file_name_for("hero.jpg", Some("image/jpeg"));
```

Here `file_name` is `thumb-hero.webp`. The older `file_name` method keeps the original name verbatim, so new code uses `file_name_for`.

Stored files from before this behaviour keep their old names until you run `media:regenerate`, which rebuilds them with matching extensions.

Quality only affects JPEG output. WebP output is lossless-only in the `image` crate, so `quality()` is ignored for WebP. PNG, GIF, BMP, and TIFF ignore it too. AVIF output cannot be encoded with the current `image` crate, so a conversion with an AVIF format fails instead of producing corrupt bytes. SVG is never converted, since the `image` crate does not rasterize it. Other image types the crate cannot decode (AVIF, ICO, QOI, ...) still attach and store, but produce no conversions; only a corrupt file in a decodable format (PNG, JPEG, WebP, GIF, BMP, TIFF) fails the attach.

Decoding has hard caps. Images larger than 8192 pixels on a side, or expanding past 64 MiB in memory, are rejected, so a crafted image cannot exhaust the process.

### Watermarks

A watermark is another image blended over the conversion, defined by the `Watermark` struct in `src/media.rs`. `Watermark::new(image)` places it bottom-right at 50 percent opacity. Set `position` and `opacity` to change that.

```rust
let mut watermark = Watermark::new(std::fs::read("logo.png")?);
watermark.position = WatermarkPosition::Center;
watermark.opacity = 0.5;
let conversion = Conversion::new("marked", 800, 800).watermark(watermark);
```

The positions are `TopLeft`, `TopRight`, `BottomLeft`, `BottomRight`, and `Center`. Opacity runs from 0.0 (invisible) to 1.0 (opaque) and it is clamped to that range. A watermark larger than the base image is scaled down to fit, and its alpha channel is multiplied by the opacity. A watermark whose bytes cannot be decoded fails that conversion, and the conversion is skipped.

### Regenerating Conversions

Regenerate conversions from the stored originals with `ConversionRegenerator` in `src/regenerator.rs`. The sweep walks the whole `media` table by id cursor in pages of 500, so it never loads the table in one query.

```rust
let count = library.conversion_regenerator().all().await?;
```

The method returns the number of conversions regenerated. Bad media are skipped instead of aborting the run, and the returned error summarizes them when any were skipped. Use `report` when you want the detail instead of the error:

```rust
let report = library.conversion_regenerator().report().await?;
let failed: Vec<(i64, String)> = report.failures;
```

The report is a `RegenerateReport` with `regenerated`, `skipped`, and `failures`, where each failure is a media id with a reason. Regeneration bumps `updated_at` on every media it touches, and it fires the `MediaConversionsRegenerated` event. Non-image and non-renderable media are skipped silently, and a full regeneration also rebuilds responsive variants.

## Queued Conversions

Mark a conversion with `queued()` and the library generates it on the framework queue instead of synchronously when media is added. The job and its payload live in `src/jobs.rs`, and the dispatch lives in `src/library.rs`.

```rust
let conversions = vec![
    Conversion::new("thumb", 150, 150),
    Conversion::new("large", 1600, 1600).queued(),
];
let library = MediaLibrary::builder(&config).conversions(conversions).build();
```

When you attach the post's hero image with this setup, `thumb` is generated at once and `large` is not. The attach dispatches a `GenerateMediaConversions` job, and the worker regenerates `large` when it runs the job. The media row lists only the conversions generated so far, and it gains `large` when the job completes.

The job carries the conversion definitions, not just their names. Its payload type is `QueuedConversion`, which mirrors `Conversion` in a serializable form, and its name is stable: `medialibrary.generate-conversions`. The definitions travel with the job so the worker regenerates exactly what was configured at dispatch time, even when the application later changes its conversion set. The job is idempotent, so running it twice rewrites the same files.

You can dispatch the job yourself:

```rust
use rupirate::medialibrary::{GenerateMediaConversions, QueuedConversion};

let job = GenerateMediaConversions {
    media_id: media.id,
    conversions: vec![QueuedConversion::from(&conversion)],
};
laravel::queue::dispatch(job).await?;
```

The job calls `conversion_regenerator().with(id, conversions)`, which regenerates the given conversions and merges their names into the stored list. Use `conversion_regenerator().for_media(id, names)` for the names-only form, which resolves the names against the library's current conversion set instead. At most 100 conversions are regenerated in one call, so a hostile queue payload cannot queue unbounded image work.

A dispatch failure is logged, not fatal. The attach still succeeds, and the conversions can be generated later with `media:regenerate`. Queued conversions need a running queue worker and the framework queue configured, and the database queue driver needs its `jobs` table. Responsive variants are always generated synchronously, even when every conversion is queued.

## Responsive Images

Responsive variants are scaled copies of an image at fixed widths, stored beside the conversions and recorded on the `media` row. The generation lives in `src/media.rs` and `src/library.rs`.

```rust
let library = MediaLibrary::builder(&config).responsive_widths(vec![320, 640, 1024]).build();
```

When you attach the post's hero image with this setup, the library generates one variant per width. Each variant is named `responsive-{width}w-{stem}.{ext}`, for example `responsive-320w-hero.jpg`, and its extension matches the output bytes in the original format. The widths are recorded in the `responsive_images` JSON column as a map from width to file name, such as `{"320": "responsive-320w-hero.jpg"}`.

Widths at or above the original width are skipped, so variants never upscale. A width of zero, or above 8192, is dropped from the configured list, and at most 32 widths are kept. Variants are generated synchronously on attach and on regeneration, even when every conversion is queued.

Read the variants back with the `Media` helpers in `src/media.rs`, and build a `srcset` with the library methods in `src/library.rs`:

```rust
let widths = media.responsive_widths();
let file = media.responsive_file(320);
let srcset = library.urls().responsive_srcset(&media);
let url = library.urls().responsive(&media, 320);
```

`responsive_widths` returns the generated widths in ascending order, and `responsive_file` returns the stored file name for one width, or `None` when no variant was generated at that width. `responsive_srcset` on `MediaUrls` returns a string such as `"<url> 320w, <url> 640w"`, or `None` when no variants exist. `responsive` falls back to the original's URL when no variant was generated at the requested width.

## PDF and Video Previews

PDFs and videos get conversions too, through a rendered preview frame. The rendering lives in `src/render.rs`, and the conversion chain runs on the rendered frame exactly as it runs on an image.

```rust
let media = library
    .adder("post", post_id)
    .collection("downloads")
    .file_name("report.pdf")
    .mime_type("application/pdf")
    .add_bytes(&bytes)
    .await?;
```

A PDF renders its first page with `pdftoppm` at 150 dpi, and a video renders a frame one second in with `ffmpeg`, falling back to the first frame when the video is shorter. Both renderers are invoked directly by path, with no shell and no user-controlled arguments, and each render is killed after 30 seconds. The rendered frame is a temporary PNG inside the media directory, and it is deleted after decoding.

The renderers are runtime dependencies. When `pdftoppm` or `ffmpeg` is missing, or the render fails, the media gets no conversions and the attach still succeeds. Install both binaries on every deployment that serves PDF or video uploads, or those media silently have no thumbnails.

**Note:** A render failure is silent by design. Check the `conversions` list on the returned row when you need to know whether a preview was generated.

## Disks

Files live under a disk root, and the library can split storage across roots. The disk configuration lives in `src/library.rs`.

```rust
let library = MediaLibrary::builder(&config)
    .collection_disk("images", "/var/media/images")
    .conversions_disk("/var/media/conversions")
    .build();
```

`collection_disk` stores one collection's files under its own root. Rows in that collection record `disk = "collection:images"`, not a path. `conversions_disk` stores every conversion under a separate root instead of under the media's own disk. When no conversions disk is set, conversions live under the media's disk root.

The default layout is `<root>/<media id>/` for the original and `<root>/<media id>/conversions/` for its conversions. Reading, URLs, deletion, clearing, and regeneration all resolve both roots from the row, so a media keeps working after you move its collection to another disk in configuration, as long as the files are under the new root.

The `disk` column on the row records where the file lives. It holds the configured disk name, such as `local`, for ordinary media, and `collection:<name>` for media in a collection disk. The library never stores a raw path in the row.

## Collections

A collection carries rules for one named group of a model's media. The rules live in `src/collections.rs` and they are enforced when media is added.

```rust
use rupirate::medialibrary::Collection;

let library = MediaLibrary::builder(&config)
    .collections(vec![
        Collection::new("images")
            .single_file()
            .accepts_mime_types(["image/*"])
            .fallback_url("https://example.com/placeholder.jpg"),
    ])
    .build();
```

Register a set with `collections`, or one collection with `collection`, which replaces any earlier rules for that name. A collection you never register behaves exactly as before: any file, any MIME type, and no fallback URL.

Each rule does one thing:

| Rule | Effect |
|---|---|
| `single_file()` | A new upload replaces the model's previous media in the collection |
| `accepts_mime_types([...])` | Only the listed MIME types may be added, as exact matches or `type/*` wildcards |
| `fallback_url(url)` | The URL returned when a model has no media in the collection |

For the post's `images` collection above, uploading a second hero image stores the new file first, then removes the old media best-effort. A failure to remove the old media is logged, not fatal, so the new upload still succeeds. An upload with a non-image MIME type is rejected before anything is stored. A collection with an empty allow-list accepts every MIME type, including an unknown one, while a collection with a non-empty allow-list rejects an unknown MIME type.

Read the fallback URL back from `MediaUrls`, or take the first media's URL with the fallback built in:

```rust
let fallback = library.urls().fallback("images");
let url = library.media("post", post_id, "images").url_or_fallback().await?;
```

`url_or_fallback` returns the first media's URL when the post has media in the collection, the fallback URL when it has none, and `None` when there is neither. It returns the original's URL, never a conversion's URL.

## Custom Properties

Custom properties are arbitrary JSON metadata on a media row, such as alt text or the uploader. The column and the methods live in `src/library.rs` and `src/media.rs`.

```rust
let media = library
    .adder("post", post_id)
    .collection("images")
    .file_name("hero.jpg")
    .mime_type("image/jpeg")
    .custom_properties(serde_json::json!({"alt": "The post hero image", "credit": "Ada"}))
    .add_bytes(&bytes)
    .await?;
```

Set the whole document with `custom_properties`, or merge one key at a time with `property(key, value)`. The document is capped at 64 KiB of JSON. The flat `add_media_with_properties` call remains as a deprecated shim. Read one property back with the `Media` helper:

```rust
let alt = media.custom_property("alt").and_then(|value| value.as_str());
```

`custom_property` returns `None` when the key is absent, or when the stored properties are not a JSON object. Replace the whole properties object with the editor's `set_custom_properties`, or merge one key into it with `update_custom_property`:

```rust
library
    .editor()
    .update_custom_property(media.id, "alt", serde_json::json!("A new caption"))
    .await?;
library.editor().set_custom_properties(media.id, None).await?;
```

`update_custom_property` merges into the existing JSON object, and it replaces a non-object value with an object holding just the new key. Both methods return whether a row was updated, and both bump `updated_at`. A property key is capped at 255 characters, and concurrent updates to different keys are last-writer-wins.

## UUIDs

Every media row gets a UUID v4 on insert, stored in the nullable `uuid` column. The generation lives in `src/library.rs`, and the field lives on `Media` in `src/media.rs`.

```rust
let uuid = media.uuid.as_deref();
let found = library.editor().find_by_uuid(uuid.unwrap()).await?;
```

`find_by_uuid` looks a row up by its UUID and returns `None` when no row matches. Rows created before the 2026-12-06 migration keep `uuid` as `None`, and they read back fine. There is no backfill for those rows, so old media stays addressable by id only. New rows always get a UUID, and the column is indexed.

## Ordering

Order a model's media in a collection with the editor's `set_order` and the query's `reorder`. Both methods bump `updated_at`.

```rust
library.editor().set_order(media.id, 2).await?;

let updated = library.media("post", post_id, "images").reorder(&[second_id, first_id]).await?;
```

`set_order` sets one media's `order_column` and returns whether a row was updated. `reorder` takes the media ids in the new order, with position 0 first, and it writes each id's position into `order_column` in one transaction. Ids that do not belong to this model and collection are ignored, duplicate ids keep their first position, at most 10000 ids are accepted, and the method returns how many rows were updated.

Listing returns rows ordered by `order_column`, then by id, so the order you set is the order you read back. A fresh row starts at `order_column` 0, which keeps insertion order until you reorder.

## Adding from a URL, Base64, or Disk

Three adder finishes attach a file from somewhere other than bytes you already hold, and `add_string` attaches text directly. Each one runs the same MIME sniffing and size limits as `add_bytes`, and custom properties set on the adder apply to every source. The flat `add_media_from_url`, `add_media_from_base64`, and `add_media_from_disk` methods remain as deprecated shims.

### From a URL

Fetch a remote file with `add_from_url`. The fetching and its guard live in `src/download.rs`.

```rust
let media = library
    .adder("post", post_id)
    .collection("images")
    .name("hero")
    .add_from_url("https://example.com/hero.jpg")
    .await?;
```

The file name comes from the URL path, and an extension is added from the MIME type when the path has none. The MIME type comes from the response `Content-Type`, and it is verified against the bytes exactly as in `add_media`. Non-2xx responses are rejected, the download is capped at `MEDIA_MAX_FILE_BYTES`, and the request times out after 10 seconds, with 30 seconds total including redirects.

Only `http` and `https` URLs are accepted, including when private hosts are allowed. The host must resolve to public addresses only, so loopback, RFC-1918, link-local, CGNAT, documentation, NAT64-embedded, 6to4-embedded, and cloud-metadata addresses are rejected before any connection is attempted, and every redirect hop is re-checked with the same guard. Unresolvable names fail closed. Error messages name the origin only, never credentials or a signed query string from the URL.

**Warning:** DNS is resolved twice, once for the guard and once by the HTTP client, so a rebinding between the check and the fetch is theoretically possible. The guard raises the bar the same way the crawler's guard does, but it does not close the TOCTOU window. Only fetch URLs your app trusts, and never let an untrusted caller choose the URL without your own allow-list on top.

Allow private hosts explicitly when you need them, for a trusted intranet source or for tests against a local server:

```rust
let library = MediaLibrary::builder(&config).allow_private_url_hosts(true).build();
```

The opt-in disables the guard for every fetch on that library, so keep it off in production unless the source is trusted.

### From Base64

Attach base64 data with `add_from_base64`.

```rust
let media = library
    .adder("post", post_id)
    .collection("images")
    .file_name("hero.png")
    .mime_type("image/png")
    .add_from_base64(&data)
    .await?;
```

The data may be raw base64, or a data URI such as `data:image/png;base64,...`. The MIME type in the URI wins over the adder's when both are given. Whitespace in the payload is ignored, invalid base64 is rejected, and a payload that cannot decode under the size cap is rejected before decoding, so its decoded form is never allocated.

### From Disk

Attach a file already on disk with `add_from_disk`.

```rust
let media = library
    .adder("post", post_id)
    .collection("images")
    .name("hero")
    .mime_type("image/jpeg")
    .add_from_disk(std::path::Path::new("/tmp/hero.jpg"))
    .await?;
```

The file name comes from the path unless the adder sets one, and the bytes go through the same MIME sniffing and size limits as `add_bytes`. The size cap is applied during the read, so an oversized file is rejected instead of being loaded into memory first. The path is a trusted path supplied by the application, not user input, so never pass a user-supplied path straight through.

## Events

The library dispatches three events, defined in `src/events.rs`. Each event carries the `Media` row, never file bytes.

| Event | When it fires | Fields |
|---|---|---|
| `MediaAdded` | After a media file is attached, with the row, the original file, and the synchronous conversions stored | `media` |
| `MediaDeleted` | After a media row and its files are deleted | `media`, the row as it was before deletion |
| `MediaConversionsRegenerated` | After a media's conversions are regenerated, by `regenerate_conversions`, by the queued conversion job, or by an explicit regeneration call | `media`, `conversions` (the names regenerated) |

Listen with a plain async function and register it with `with_events`:

```rust
use laravel::event::Event;
use rupirate::medialibrary::{MediaAdded, MediaDeleted};

async fn on_media_added(event: Event<MediaAdded>) {
    // e.g. index the new media for search, or warm a CDN cache.
    let _ = event.media.id;
}

Application::configure().with_events(|events, _| {
    events.listen(on_media_added);
});
```

Dispatch is best-effort. A listener failure is logged and the media operation continues, so a broken listener never fails an upload or a delete. An event with no listeners dispatches successfully, so an application that does not listen pays nothing.

## Clearing by Collection

Delete every media of one model in one collection with the query's `clear` in `src/query.rs`.

```rust
let removed = library.media("post", post_id, "images").clear().await?;
```

The method returns the number of rows removed. It sweeps the collection by id cursor in pages of 500, so it never loads the rows in one query. Files are removed before their rows, and each deletion fires a `MediaDeleted` event. Only the directories of rows in that collection are removed. Other collections of the same post are untouched, and unrelated files in the disk root are left alone.

Clearing a collection that is already empty removes nothing and returns 0. To delete everything, use `library.editor().clear_all()` or the `media:clear` command, covered in [Commands](#commands). Both fire a `MediaDeleted` event per row removed.

## Copying and Moving

Copy or move a media to another model or collection with the editor in `src/editor.rs`.

```rust
let copy = library.editor().copy_to(media.id, "page", 9, "images").await?;
let moved = library.editor().move_to(media.id, "post", post_id, "archive").await?;
```

A copy is a new row with a new UUID. Its name, file name, MIME type, and custom properties carry over, and its conversions are generated fresh under the target collection's rules. A move keeps the row's id and UUID, and when the target collection lives on a different disk root the files move with it. Both return `None` when the source media does not exist, and both honour the target collection's accepted MIME types and single-file rule.

## Custom Generators

Three traits in `src/generators.rs` control how files are named, laid out, and served. Register a replacement with the matching builder, and the library uses it for every later operation, including reads, URLs, and regeneration.

| Trait | Builder | Default behaviour |
|---|---|---|
| `UrlGenerator` | `url_generator` | `<prefix>/<id>/<file>`, and `<prefix>/<id>/conversions/<file>` for conversions |
| `PathGenerator` | `path_generator` | `<root>/<id>/` for the original, `<root>/<id>/conversions/` for conversions |
| `FileNameGenerator` | `file_name_generator` | The stored file name for the original, `{conversion}-{stem}.{ext}` for conversions |

The crate ships a `Default*` implementation of each trait, and the defaults produce the layout described above. A custom implementation must be `Send + Sync`, and the builder takes ownership of it.

### URL Generator

Implement `url` to build the public URL of a media file or one of its conversions. The `file_name` argument is the already-resolved stored file name, so a conversion's extension matches its bytes, and `conversion` is the conversion name when the URL is for a conversion, else `None`.

```rust
use rupirate::medialibrary::{Media, UrlGenerator};

struct CdnUrlGenerator;

impl UrlGenerator for CdnUrlGenerator {
    fn url(&self, _prefix: &str, media: &Media, file_name: &str, _conversion: Option<&str>) -> String {
        format!("https://cdn.example.com/m/{}/{}", media.id, file_name)
    }
}

let library = MediaLibrary::builder(&config).url_generator(CdnUrlGenerator).build();
```

The URL generator does not percent-encode the file name itself. The default generator percent-encodes it, so a custom generator that builds URLs from the raw file name must encode it when the name can hold spaces or `?` and `#`.

### Path Generator

Implement `media_dir` and `conversions_dir` to lay media files out under a disk root. Both methods receive the root and the media id, and they return the directory for that media.

```rust
use rupirate::medialibrary::PathGenerator;
use std::path::{Path, PathBuf};

struct NestedPathGenerator;

impl PathGenerator for NestedPathGenerator {
    fn media_dir(&self, root: &Path, media_id: i64) -> PathBuf {
        root.join(format!("m-{media_id}"))
    }

    fn conversions_dir(&self, root: &Path, media_id: i64) -> PathBuf {
        self.media_dir(root, media_id).join("variants")
    }
}

let library = MediaLibrary::builder(&config).path_generator(NestedPathGenerator).build();
```

Custom paths must stay under their disk root. The library refuses a media directory that escapes the root on write, read, move, and delete, so a generator that returns an absolute path or a path with `..` segments fails the operation instead of writing or deleting outside the disk. A file-name generator returns a file name, not a path: its output is sanitized to one segment before it is joined onto a directory.

### File-Name Generator

Implement `file_name` for the stored original and `conversion_file_name` for conversions. The conversion method receives the conversion, the original file name, and the original MIME type, so it can build an extension that matches the output bytes.

```rust
use rupirate::medialibrary::{Conversion, FileNameGenerator, Media};

struct PrefixedFileNameGenerator;

impl FileNameGenerator for PrefixedFileNameGenerator {
    fn file_name(&self, media: &Media) -> String {
        format!("orig-{}", media.file_name)
    }

    fn conversion_file_name(
        &self,
        conversion: &Conversion,
        original_file_name: &str,
        original_mime: Option<&str>,
    ) -> String {
        conversion.file_name_for(original_file_name, original_mime)
    }
}

let library = MediaLibrary::builder(&config).file_name_generator(PrefixedFileNameGenerator).build();
```

The file-name generator also names the stored original, so a custom generator changes the on-disk name of every file it attaches. The database keeps the sanitized input name, and `read` and `url` resolve the stored name through the generator.

## Conversions per Model and Collection

Conversions can differ per model type and per collection. The registration and the precedence live in `src/library.rs`, and the per-conversion filter lives in `src/media.rs`.

```rust
let library = MediaLibrary::builder(&config)
    .conversions_for("post", "images", vec![Conversion::new("banner", 1200, 400)])
    .build();
```

`conversions_for` on the builder registers a conversion set for one model type and collection, and it replaces the global set for that pair entirely. `conversions_for` returns the set that applies to a model and collection, in this precedence:

1. An exact `(model_type, collection)` registration wins entirely.
2. Otherwise the global conversions whose collection list is empty or contains the collection.

The second rule comes from `perform_on_collections` on a conversion. A conversion with an empty list runs for every collection, and a conversion with a list runs only for the collections in it.

```rust
let conversions = vec![
    Conversion::new("thumb", 150, 150),
    Conversion::new("banner", 1200, 400).perform_on_collections(["images"]),
];
let library = MediaLibrary::builder(&config).conversions(conversions).build();
```

Here `thumb` runs for every collection, and `banner` runs only for `images`. `url` and `read` resolve conversion names through the same applicable set, so a per-collection conversion's format-aware extension works in its URLs too.

## Image Optimizer Hook

Pass a hook with `image_optimizer` on the builder to optimize every generated conversion and every responsive variant. The hook takes bytes in and returns optimized bytes out, and it runs after generation and before the bytes are written to disk. It never touches the stored original.

```rust
let library = MediaLibrary::builder(&config).image_optimizer(|bytes| bytes.to_vec()).build();
```

The hook is a plain closure, and the crate takes no dependency on any optimizer package. Wire `rupirate-image` into it from your application, with the facade `image_optimize` feature enabled. Its `OptimizerChain::optimize` works on a file path, not on bytes, so the closure must round-trip through a temp file. It also picks its tool by file extension, while the hook receives bytes only, so the closure must detect the format itself first:

```rust
use rupirate::image::optimize::OptimizerChain;

fn extension_for(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else {
        "jpg"
    }
}

let chain = OptimizerChain::new();
let counter = std::sync::atomic::AtomicU64::new(0);
let library = MediaLibrary::builder(&config).image_optimizer(move |bytes| {
    let n = counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "medialibrary-optimize-{}-{n}.{}",
        std::process::id(),
        extension_for(bytes)
    ));
    if std::fs::write(&path, bytes).is_err() {
        return bytes.to_vec();
    }
    match chain.optimize(&path) {
        Ok(_) => std::fs::read(&path).unwrap_or_else(|_| bytes.to_vec()),
        Err(_) => bytes.to_vec(),
    }
}).build();
```

`OptimizerChain::new` resolves the optimizer binaries (`jpegoptim`, `pngquant`, `optipng`, `svgo`, `gifsicle`, `cwebp`, `avifenc`) from `PATH`. A tool that is not installed is skipped and the bytes pass through unchanged, so the hook never fails an attach for a missing binary. Return the original bytes whenever optimization fails, and use a unique temp file per call when conversions run concurrently.

## Commands

Two commands ship with the crate, defined in `src/commands.rs`.

| Command | What it does |
|---|---|
| `media:regenerate` | Re-generates conversions for every stored image from its original |
| `media:clear --force` | Deletes every media row and its files |

Run regeneration after you change the conversion set, to rebuild stored conversions with matching extensions:

```sh
laravel media:regenerate
```

The command prints how many conversions it regenerated. Bad media are skipped and reported, and the command fails with a summary when any media were skipped. Non-image media are skipped silently.

Clearing is destructive and it requires `--force`. Without the flag the command refuses to run, so scripts and CI never delete media by accident.

```sh
laravel media:clear --force
```

`media:clear` deletes only the directories of rows in the `media` table. Unrelated files in the disk root are left alone, and each disk root is removed only when it ends up empty. A symlinked disk root is refused outright. The command prints how many media files it deleted.

## Configuration

Configuration lives in `src/config.rs` as `MediaLibraryConfig`, read from the environment when the provider's config hook runs. Applications override it in `src/config/` like any other section.

| Env | Default | Meaning |
|---|---|---|
| `MEDIA_DISK_ROOT` | `storage/app/media` | Directory media files are stored under |
| `MEDIA_URL_PREFIX` | `/storage/media` | URL prefix media files are served from |
| `MEDIA_DISK` | `local` | Disk name recorded on each media row |
| `MEDIA_MAX_FILE_BYTES` | `20971520` | Maximum accepted upload size in bytes |
| `MEDIA_LIST_LIMIT` | `1000` | Maximum rows a collection listing returns in one call |

A relative `MEDIA_DISK_ROOT` resolves against the application base path when the provider builds the library. A library built directly with `MediaLibrary::new` keeps the path verbatim, so it is relative to the process working directory instead. Absolute roots are used as-is in both cases.

Behaviour beyond the env vars is configured on `MediaLibraryBuilder`, `Conversion`, or `Collection`, not through env vars.

## API Reference

### Concept Classes

| Entry point | Methods |
|---|---|
| `MediaLibrary::builder(&config)` | `conversions`, `conversions_for`, `collections`, `collection`, `collection_disk`, `conversions_disk`, `responsive_widths`, `url_generator`, `path_generator`, `file_name_generator`, `image_optimizer`, `allow_private_url_hosts`, `build` |
| `library.adder(model_type, model_id)` | `collection`, `name`, `file_name`, `mime_type`, `custom_properties`, `property`, then `add_bytes`, `add_string`, `add_from_url`, `add_from_base64`, or `add_from_disk` |
| `library.media(model_type, model_id, collection)` | `all`, `limited`, `paged`, `first`, `count`, `has_any`, `url_or_fallback`, `reorder`, `clear` |
| `library.urls()` | `original`, `conversion`, `url`, `fallback`, `first_or_fallback`, `responsive`, `responsive_srcset` |
| `library.files()` | `read_original`, `read_conversion`, `read`, `original_path`, `conversion_path`, `exists` |
| `library.editor()` | `find`, `find_by_uuid`, `copy_to`, `move_to`, `set_order`, `set_custom_properties`, `update_custom_property`, `delete`, `clear_all` |
| `library.conversion_regenerator()` | `all`, `report`, `for_media`, `with` |

The flat methods on `MediaLibrary` remain as deprecated shims that name their concept-class replacement in the warning.

### Media

A `Media` row carries `id`, `uuid`, `model_type`, `model_id`, `collection_name`, `name`, `file_name`, `mime_type`, `disk`, `size`, `conversions`, `custom_properties`, `responsive_images`, and `order_column`. Helpers:

| Method | What it does |
|---|---|
| `custom_property(key)` | One custom property value, or `None` |
| `responsive_widths()` | Generated responsive widths, ascending |
| `responsive_file(width)` | The stored file name for one width, or `None` |

### Conversions

| Method | What it does |
|---|---|
| `Conversion::new(name, width, height)` | Fit inside the box, aspect ratio preserved |
| `crop()` / `exact()` | Fill then center-crop, or stretch to the box |
| `format(format)` / `quality(quality)` | Output format and JPEG quality |
| `sharpen(amount)` / `blur(sigma)` / `grayscale()` | Effect steps |
| `watermark(watermark)` | Blend a `Watermark` over the conversion |
| `queued()` | Generate on the queue instead of synchronously |
| `perform_on_collections([...])` | Run only for the listed collections |
| `file_name_for(original, mime)` | The stored conversion file name, extension matching the bytes |
| `Watermark::new(bytes)` | Bottom-right at 50 percent opacity; set `position` and `opacity` |
| `Collection::new(name)` | Collection rules: `single_file()`, `accepts_mime_types([...])`, `fallback_url(url)` |

Events are `MediaAdded`, `MediaDeleted`, and `MediaConversionsRegenerated`. The queued job is `GenerateMediaConversions`, carrying `QueuedConversion` definitions. Commands are `media:regenerate` and `media:clear --force`.

## Limitations

- PDF and video previews need `pdftoppm` and `ffmpeg` installed at runtime. Without them those media silently get no conversions.
- WebP output is lossless-only in the `image` crate, so `quality()` is ignored for WebP. AVIF output is not supported and the conversion fails.
- Queued conversions need a running queue worker with the framework queue configured, and the database queue driver needs its `jobs` table. Without a worker they never run.
- Database behaviour is proven against SQLite only.
- The SSRF guard resolves DNS twice, once for the guard and once by the HTTP client, so a rebinding between the check and the fetch is theoretically possible.
- Symlink checks on read are check-then-use. A local attacker able to swap a path between the check and the read already has filesystem write access.
- Rows created before the 2026-12-06 migration keep `uuid` as `None`. There is no backfill, so old media stays addressable by id only.
- Conversion decoding rejects images larger than 8192 pixels on a side or expanding past 64 MiB in memory. Conversion dimensions and effect sigmas are clamped to the same spirit, and custom properties are capped at 64 KiB of JSON.
- `read` returns the whole file as bytes. There is no streaming read, so serve large originals from `files().original_path(...)` instead of loading them.
- There is no typed validation error. Invalid input (a bad path, collection name, custom-property key, or data URI, for example) surfaces as the framework's generic error, so a handler that propagates one with `?` answers `500`, never a `422`. Validate uploads and user input in your handler first when you need a `422`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-medialibrary/LICENSE).
