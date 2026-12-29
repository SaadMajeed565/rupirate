# Changelog

## 0.6.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- If `ASSET_URL` is set, Laravel Rust 0.7 now serves built Vite assets from it; upload `public/build` to the CDN or remove the variable.

## 0.5.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- Documentation now states the error mapping plainly: there is no typed validation error, so invalid input propagated from a handler answers `500`, not `422`.

## 0.4.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-medialibrary` will be documented in this file.

## 0.4.0 — 2026-12-15

- Concept classes: `MediaLibrary` is now the entry point, not the
  whole API. Adding is `MediaAdder` (`library.adder(...)`, with
  `add_bytes` / `add_string` / `add_from_url` / `add_from_base64` /
  `add_from_disk`), querying one collection is `MediaQuery`
  (`library.media(...)`, with `all` / `first` / `count` / `has_any`
  / `reorder` / `clear`), URLs are `MediaUrls` (`library.urls()`),
  file access is `MediaFiles` (`library.files()`, including
  `original_path` / `conversion_path`), row editing is
  `MediaEditor` (`library.editor()`, including new `copy_to` and
  `move_to`), regeneration is `ConversionRegenerator`
  (`library.conversion_regenerator()`), and configuration is
  `MediaLibraryBuilder` (`MediaLibrary::builder(&config)`). The
  flat `add_media*` / `media_for*` / `url` / `read` / `with_*`
  methods remain as deprecated shims (below).
- Hardening: `add_media_from_disk` applies the size cap during the
  read instead of loading the whole file first, and base64 payloads
  that cannot decode under the cap are rejected before decoding.
  Empty `model_type` / `collection` and control characters in
  identity strings are rejected. Custom properties are capped at
  64 KiB of JSON and property keys at 255 characters. `reorder`
  accepts at most 10000 ids, dedupes repeats, and runs in one
  transaction. A paged listing returns at most 10000 rows whatever
  limit is asked for. At most 100 conversions are generated per
  media (configured or from a queue payload), conversion
  dimensions are clamped to 8192, and sharpen/blur sigmas are
  clamped to 100. A claimed MIME type over 255 characters or with
  control characters is rejected, and an HTML or SVG claim is only
  honoured when the bytes sniff as that type. The URL fetcher
  checks the scheme even when private hosts are allowed, blocks
  CGNAT, documentation, NAT64-embedded, and 6to4-embedded
  addresses, and never echoes credentials or query strings in
  errors. Deleting or moving a media refuses a directory outside
  its disk root, file-name generator output is sanitized to one
  segment, single-file replacement sweeps past the list limit,
  `clear_all` fires `MediaDeleted` per row like the other delete
  paths, and PDF/video render scratch files are unique per call,
  refuse symlinks, and are size-capped on read.
- Deprecated shims: the flat methods the concept classes replace
  (`add_media*`, `media_for*`, `first_media`, `url`, `read`,
  `delete_media`, `clear_collection`, `clear_all`,
  `regenerate_conversions*`, the `with_*` builders, and the rest)
  are `#[deprecated]` since 0.4.0; each warning names its
  replacement. Existing code compiles with warnings.
- More hardening: the SSRF guard also blocks 0.0.0.0/8,
  192.88.99.0/24, Teredo-embedded, discard, benchmarking, ORCHID,
  and SRv6 addresses, and fetch errors never echo the client error
  (which embeds the full URL). Stored-file reads are capped at
  64 MiB, conversion output at 16.7 megapixels, watermark images
  at 8 MiB, and queued conversion definitions are validated
  (name, collection list, watermark size) before image work.
  Custom-property keys are capped at every depth and nesting at
  32 levels. Text carrying active SVG/HTML markup early in the
  file is refused under an image MIME claim. The PDF/video
  renderers cap output at 1920 pixels and ffmpeg runs with a
  file-only protocol whitelist.

## 0.3.1 — 2026-12-09

- Docs only: fixed the DOCUMENTATION.md and LICENSE links to absolute GitHub URLs so they work from crates.io. No code changes.

## 0.3.0 — 2026-12-09

- Laravel Rust 0.3: sqlx removed, unified database API; `AnyTransaction` renamed to `Transaction`.

## 0.2.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::medialibrary::`) and the docs recommend the facade. No code changes.

## 0.2.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade-first install (facade recommended, direct install kept as the alternative) with the import-path note. The direct install snippets now say 0.2.2. No code changes.

## 0.2.1 — 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features medialibrary`). No code changes.


## 0.2.0 — 2026-12-06

- Feature-complete first publish (0.1.0 was never published): all 15
  upstream parity gaps built, plus the December 6 audit hardening.
  Conversions are now a manipulation chain (fit/crop/exact, format,
  quality, sharpen, blur, grayscale, image watermark) and keep the
  original image's format by default, with file-name extensions
  matching the output bytes; queued conversions run on the framework
  queue via `GenerateMediaConversions`; responsive width variants
  with `responsive_srcset()`; PDF first-page and video-frame previews
  (`pdftoppm`/`ffmpeg` when installed); per-collection disks and a
  separate conversions disk; collection rules (`single_file`,
  `accepts_mime_types`, `fallback_url`); custom properties; UUIDs
  with `find_by_uuid`; ordering API; add-from URL / base64 / disk;
  `MediaAdded` / `MediaDeleted` / `MediaConversionsRegenerated`
  events; `clear_collection`; custom URL / path / file-name
  generators; per-model/per-collection conversions; an
  image-optimizer hook. New migration adds nullable `uuid`,
  `custom_properties`, and `responsive_images` columns. Hardening:
  `media:clear` requires `--force` and only removes the directories
  of rows in the `media` table; `add_media` rolls back the row and
  files on any failure, refuses symlinked file paths, verifies the
  MIME type against the content, and caps metadata strings at 255
  characters; `media_for` is capped at `MEDIA_LIST_LIMIT` (default
  1000); `regenerate_conversions` skips bad media and reports them;
  `url()` percent-encodes file names; duplicate conversion names are
  dropped; a relative `MEDIA_DISK_ROOT` resolves against the
  application base path. Final re-read fixes: AVIF/ICO (and other
  undecodable image types) now attach and store without conversions
  instead of failing; the SSRF guard now judges IPv4-mapped and
  IPv4-compatible IPv6 addresses by their IPv4 address (a DNS name
  resolving to `::ffff:127.0.0.1` was previously allowed) and evaluates
  IPv6 literals from the parsed host instead of failing closed as
  "did not resolve"; PDF/video rendering runs on a blocking thread
  instead of stalling the async executor (new `tokio` `rt`
  dependency). Behaviour change (not a signature break): a
  JPEG original's conversions are now JPEG bytes named `.jpg` instead
  of PNG bytes named `.jpg`. Also fixed: `clear_all` and regeneration
  page by id cursor; a sniffed image that fails to decode fails the
  attach; `delete_media` removes files before the row; regeneration
  bumps `updated_at`.

## 0.1.0 — 2026-12-02

- Initial release.
