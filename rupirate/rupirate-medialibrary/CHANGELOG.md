# Changelog

All notable changes to `rupirate-medialibrary` will be documented in this file.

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
