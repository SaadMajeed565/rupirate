# Medialibrary Feature Build — Completion Report

**Date:** 2026-12-06 · **Crate:** `rupirate-medialibrary` **0.2.0** (0.1.0 was
never published — this is the feature-complete first publish) ·
**Upstream:** Spatie `spatie/laravel-medialibrary` v11 · **Audit fixes:**
commit `d1141f8` (41 tests) · **Feature build:** commits `3eb6496`,
`7631650`, plus the 0.2.0 bump. Nothing was published to crates.io and
nothing was pushed to GitHub.

## Verdict

All 15 upstream parity gaps are built and all 5 new issues from the
coordinator's re-read are fixed. The crate is fully featured against
upstream Spatie v11 to the extent the framework and this VM allow:
no gap is left unbuilt except the ones documented as blocked below
(none are fully blocked — PDF/video rendering works because
`pdftoppm` and `ffmpeg` exist on this VM). Tests: **88 passed**
(26 lib + 31 feature + 10 package + 20 red-team + 1 doctest).
Clippy 0 warnings, fmt clean, `cargo publish --dry-run` passes,
testbed `cargo check` passes and its suite passes with services up
(**17 passed, 0 failed**). No testbed code needed changing.

## Per-gap build

### 1. Conversion chains — BUILT
`Conversion` is now a manipulation chain: `fit` (default, the old
behaviour), `crop()` (fill + center-crop to exact dims), `exact()`
(stretch), `format()` (PNG/JPEG/WebP/GIF/BMP/TIFF), `quality()` (JPEG,
1-100, default 85), `sharpen()` (unsharp-mask sigma), `blur()`
(Gaussian sigma), `grayscale()`, `watermark()` (image + position +
opacity). `Conversion::new(name, w, h)` is unchanged as the fit
shorthand. **Default (mine):** the output format is the ORIGINAL
image format (Spatie parity), not always PNG; an explicit
`Conversion::format()` overrides it. The conversion file-name
extension always matches the output bytes (`thumb-photo.jpg` is JPEG
bytes now — previously PNG bytes named `.jpg`).
**Behaviour change (not a signature break):** a JPEG original's
conversions change from PNG bytes to JPEG bytes, and any conversion
with an explicit format changes extension accordingly. Existing
stored files keep their old names; `media:regenerate` rebuilds them
with matching extensions. Noted in the CHANGELOG.
**Limits:** the `image` crate's WebP encoder is lossless-only, so
`quality()` is ignored for WebP (documented on the builder). AVIF
output is not encodable with the current `image` crate and fails the
conversion instead of producing corrupt bytes.

### 2. Queued conversions — BUILT
Per-conversion `queued()` plus the framework queue job
`GenerateMediaConversions` (stable name
`medialibrary.generate-conversions`, `#[job]` + `Queueable`,
inventory-registered so a library-crate job is discoverable by the
worker). `add_media` dispatches it for queued conversions and logs
(rather than failing) when dispatch fails. **Design (mine):** the job
carries the conversion *definitions* (`QueuedConversion` DTO), not
just names — the worker resolves the provider's default
`MediaLibrary`, so names alone would lose any custom conversion
configuration. `regenerate_conversions_with(id, conversions)` is the
job's entry point; `regenerate_conversions_for_media(id, names)`
keeps the names-only API. Proven by `queue::fake()` (dispatch
asserted, conversion absent synchronously) and `dispatch_sync` (job
regenerates, conversions list gains the name).

### 3. Responsive images — BUILT
`with_responsive_widths([320, 640, ...])` generates one variant per
width on add/regenerate, stored in the conversions directory as
`responsive-{width}w-{stem}.{ext}` (original format) and recorded in
the new nullable `responsive_images` JSON column
(`{"320": "responsive-320w-photo.jpg"}`). `Media::responsive_widths()`
/ `responsive_file(width)`, `MediaLibrary::responsive_srcset()` (a
`"<url> 320w, ..."` string) and `responsive_url(media, width)`.
**Default (mine):** widths at or above the original are skipped (no
upscaling); variants are generated synchronously even when all
conversions are queued.

### 4. PDF / video conversions — BUILT (not blocked)
`pdftoppm` and `ffmpeg` both exist on this VM, so the gap is built:
PDFs render their first page (`pdftoppm -png -f 1 -singlefile -r
150`) and videos a frame at 1s (falling back to 0s) via `ffmpeg`,
then the rendered frame goes through the normal conversion chain
(`src/render.rs`). No shell, no user-controlled arguments, 30s
timeout with kill, scratch files inside the media directory and
deleted after decoding. When a binary is missing or the render
fails, the media gets no conversions and the attach still succeeds.
Proven live: a hand-built minimal PDF and an `ffmpeg`-generated MP4
both get thumbnails. **Caveat:** the renderers are runtime
dependencies — a deployment without `pdftoppm`/`ffmpeg` silently
produces no PDF/video conversions.

### 5. Per-collection disks + conversions disk — BUILT
`with_collection_disk(collection, root)` and
`with_conversions_disk(root)` builders. Rows in a collection disk
record `disk = "collection:<name>"`; otherwise the configured disk
name. Conversions live under the conversions disk when set, else
under the media's own disk. `read`, `url`, `delete_media`,
`clear_all`, `clear_collection`, and regeneration all resolve both
roots from the row. **Default (mine):** the disk column records the
collection-disk marker, not a path.

### 6. Collection rules — BUILT
`Collection` (`src/collections.rs`): `single_file()` (new media
replaces the model's previous media in the collection — stored
first, old ones removed best-effort after, failures logged),
`accepts_mime_types([...])` (exact + `type/*` wildcards, enforced
in `add_media`), `fallback_url(...)` (via `fallback_url()` and the
async `url_or_fallback()`). Register with
`with_collections(...)` / `with_collection(...)`. Unregistered
collections behave exactly as before.

### 7. Custom properties — BUILT
Nullable `custom_properties` JSON column (new migration).
`add_media_with_properties(...)` (the 7-arg `add_media` signature
is untouched), `set_custom_properties(id, Option<Value>)`,
`update_custom_property(id, key, value)` (merges into the object),
`Media::custom_property(key)`.

### 8. UUID — BUILT
Nullable `uuid` column (new migration, indexed) + `uuid = { version
= "1", features = ["v4"] }` dependency (justified: tenancy already
uses it in this workspace). A UUID v4 is generated on insert;
`find_by_uuid` looks it up. Pre-migration rows keep `uuid = None`
and read back fine (proven by a direct-SQL legacy-row test).

### 9. Ordering API — BUILT
`set_order(media_id, order)` and `reorder(model_type, model_id,
collection, &[ids])` (position 0 first; ids outside the model +
collection are ignored; returns rows updated). Both bump
`updated_at`.

### 10. Add-from variants — BUILT
`add_media_from_url(url)` (framework HTTP client, streamed with the
`max_file_bytes` cap, 10s timeout / 30s total, `Content-Type` as the
claimed MIME, file name from the URL path with an extension added
from the MIME when missing), `add_media_from_base64(data)` (raw
base64 or a `data:...;base64,...` URI, whose MIME wins),
`add_media_from_disk(path)` (trusted app-supplied path, same sniffing
and limits as `add_media`). **SSRF guard (mirrors
`rupirate-crawler`):** only `http(s)`, hosts must resolve to public
addresses only (loopback, RFC-1918, link-local, metadata rejected
before connecting, including on redirects — a custom redirect policy
re-checks each hop); unresolvable names fail closed. Opt-in
`with_url_fetch_allow_private_hosts(true)` for trusted intranet
sources and local-server tests. New deps `url = "2"` (same as the
crawler) and `base64 = "0.22"` (same as passport; the framework has
no base64 helper) and `futures-util = "0.3"` (streaming the download
with a size cap). **Known limitation (mine, documented in code):**
DNS is resolved twice (guard, then client), so a rebinding between
the check and the fetch is theoretically possible — the guard raises
the bar the way the crawler's does, it does not close the TOCTOU
window.

### 11. Events — BUILT
`MediaAdded { media }`, `MediaDeleted { media }` (the row as it was
before deletion), `MediaConversionsRegenerated { media, conversions
}` (`src/events.rs`, `#[derive(Event)]`, dispatched with
`laravel::event::dispatch` exactly like sanctum's
`TokenAuthenticated`). Events carry the row, never file bytes. A
dispatch failure is logged and never fails the operation. Proven
with `event::fake()`.

### 12. Clear-by-collection — BUILT
`clear_collection(model_type, model_id, collection)` deletes all
rows and files for one model + collection (paged by id cursor),
reusing the H1-safe semantics (only row directories, never the whole
root; files before rows).

### 13. Custom URL / path / file-name generators — BUILT
Traits in `src/generators.rs` (`UrlGenerator`, `PathGenerator`,
`FileNameGenerator`) with `Default*` implementations identical to
the historical behaviour, registered via `with_url_generator` /
`with_path_generator` / `with_file_name_generator`. The URL
generator receives the already-resolved file name (so a conversion's
extension matches its bytes) plus the conversion name. The file-name
generator now also names the stored original (previously `add_media`
wrote the raw name while `read`/`url` used the generator — fixed
during testing). **Constraint:** custom path generators must stay
under their disk root — `ensure_media_subdirectory` still refuses
paths that escape it.

### 14. Conversions per-model / per-collection — BUILT
`with_conversions_for(model_type, collection, conversions)` plus
per-conversion `perform_on_collections([...])`. Precedence
(documented on `conversions_for`): exact `(model, collection)`
registration wins entirely, else the global conversions whose
collection list is empty or contains the collection. `url()` /
`read()` resolve conversion names through the same applicable set,
so format-aware extensions work for per-collection conversions too.

### 15. Image-optimizer hook — BUILT (no inter-package dependency)
`with_image_optimizer(f: Fn(&[u8]) -> Vec<u8>)` applied to every
generated conversion and responsive variant. No dependency on
`rupirate-image-optimizer` was added; the docs worker must document
wiring that crate into the hook (see the docs note below).

## The 5 new issues — all fixed

- **(a) Unbounded reads:** `clear_all` and
  `regenerate_conversions_report` (and `clear_collection`) now sweep
  by id cursor in pages of 500 (`media_page_after`), never loading
  the table in one `SELECT *`. Proven with 600 directly-inserted
  rows: `clear_all` removes 600, the regenerate report skips 600.
- **(b) Corrupt image silently stored:** when the sniffed content IS
  an image type but decoding fails, `add_media` now fails the attach
  (row + files rolled back). The text-spoof case (sniffed
  `text/plain`, claimed `image/*`) keeps the old behaviour — success
  with empty conversions — distinguished by the sniffed type, not
  the claim. The existing `mime_spoof_does_not_generate_conversions`
  test still passes.
- **(c) `delete_media` order:** files are removed before the row
  now, so a failure leaves the row and a retry works. Proven by
  replacing the media directory with a regular file
  (`remove_dir_all` errors on it; permissions would not work — the
  suite runs as root).
- **(d) `regenerate_conversions` bumps `updated_at`:** the
  conversions UPDATE now sets `updated_at` (also in
  `set_order`/`reorder`/custom-property updates). Proven by forcing
  `updated_at = 1` and regenerating.
- **(e) Conversion file-name extension lies:** fixed by gap 1 —
  default conversions also get matching extensions (JPEG original →
  `.jpg` JPEG bytes).

## Migrations

One new forward-only migration,
`database/migrations/2026_12_06_000002_add_media_features.rs`,
adds nullable `uuid` (string, indexed), `custom_properties`
(text, JSON), `responsive_images` (text, JSON). `Option<Value>`
under `#[db(json)]` is proven by `rupirate-activitylog`'s
`properties` field and by this crate's tests. Existing rows survive
(proven by the legacy-row test). New rows get a UUID; old rows keep
`uuid = None` (no backfill — SQLite has no UUID generator and a
Rust backfill pass was out of scope for a migration).

## Design decisions (mine, not the user's)

1. Default conversion format = original format (gap 1).
2. Queued job carries conversion definitions, not just names (gap 2).
3. Responsive variants are synchronous and skip widths ≥ original (gap 3).
4. Render failure = no conversions, attach succeeds (gap 4).
5. Collection-disk rows record `disk = "collection:<name>"` (gap 5).
6. Single-file replacement deletes old media after the new one is stored, best-effort with a warning on failure (gap 6).
7. `update_custom_property` merges into the JSON object (gap 7).
8. No UUID backfill for pre-migration rows (migration section).
9. Conversion precedence: exact `(model, collection)` wins, then `perform_on_collections` filter (gap 14).
10. SSRF guard mirrors the crawler, including its TOCTOU limitation (gap 10).
11. Events are best-effort (a listener failure never fails the operation) and `MediaDeleted` carries the pre-deletion snapshot (gap 11).
12. `clear_all` tries to remove the conversions/collection roots when they end up empty, like the default root (gap 5/12).

## Verification

- Crate tests: **88 passed, 0 failed** — 26 lib + 31 feature
  (`tests/features.rs`, new) + 10 package + 20 red-team + 1 doctest.
  (Baseline before this build: 41.)
- Clippy `--all-targets`: **0 warnings**. `cargo fmt --check`:
  **clean**. `cargo publish --dry-run --allow-dirty`: **passes**
  (22 files packaged; the `redteam` test is excluded from the
  package by the `include` list, as before).
- Testbed: `cargo check --all-targets` passes; full suite with
  services up (mock-ga4 etc. via `services/start-services.sh`):
  **17 passed, 0 failed**. No testbed code changed — `add_media`,
  `media_for`, `url`, `read` are unchanged in signature and
  behaviour for the testbed's usage. Note: the first testbed run
  failed on `admin_analytics_renders` only because the mock services
  were not running (connection refused to 127.0.0.1:18082); starting
  them fixed it — unrelated to this crate.
- Full suite re-run three times during the build; green each time
  after the last fix.

## Breaking / behaviour changes

- **Behaviour change (CHANGELOG'd):** a JPEG original's conversions
  are now JPEG bytes named `.jpg` (was PNG bytes named `.jpg`); any
  explicit `format()` changes the extension accordingly. Existing
  stored files keep old names until `media:regenerate`.
- `Conversion` no longer derives `Eq` (it now holds `f32` fields) —
  `PartialEq` only. `Conversion::file_name` keeps its old shape
  (original name verbatim); new code should use `file_name_for`.
- `Media` gains `uuid`, `custom_properties`, `responsive_images`
  fields — struct literals constructing a `Media` must add them.
- No signature breaks in `MediaLibrary` methods; `MediaLibraryConfig`
  is unchanged (no new env vars).

## New dependencies (all justified)

- `uuid 1` (v4) — UUIDs (gap 8); tenancy already uses it.
- `base64 0.22` — base64 decoding (gap 10); same version as passport.
- `url 2` — URL parsing for the SSRF guard (gap 10); same as the crawler.
- `futures-util 0.3` — streaming a download with a size cap (gap 10).
- `log 0.4` — warn-on-dispatch-failure (events, queued conversions); same as sanctum/cashier/tenancy.

## Honest caveats

- Never run in a real app. This build and its tests are the author's
  own, not independent. Database proofs are SQLite only (Postgres is
  gone from this VM). Redis is never tested live.
- PDF/video conversions need `pdftoppm` / `ffmpeg` at runtime; without
  them those media silently get no conversions.
- The SSRF guard has the crawler's TOCTOU limitation (see gap 10).
- The symlink check-then-use window (L6) is unchanged.
- Queued conversions were proven with `queue::fake()` and
  `dispatch_sync`, not against a live worker with a database queue.

## Note for the docs worker (README + DOCUMENTATION.md)

New public API to cover (all in `src/` as noted): `Conversion`
builders `crop`, `exact`, `format`, `quality`, `sharpen`, `blur`,
`grayscale`, `watermark`, `queued`, `perform_on_collections`
(`src/media.rs`); `ConversionFit`, `Watermark`, `WatermarkPosition`;
`Media` fields `uuid`, `custom_properties`, `responsive_images` and
helpers `custom_property`, `responsive_widths`, `responsive_file`;
`MediaLibrary::with_conversions_disk`, `with_collection_disk`,
`with_collections`, `with_collection`, `with_conversions_for`,
`conversions_for`, `with_responsive_widths`, `responsive_widths`,
`with_url_generator`, `with_path_generator`,
`with_file_name_generator`, `with_image_optimizer`,
`with_url_fetch_allow_private_hosts`, `add_media_with_properties`,
`add_media_from_url`, `add_media_from_base64`, `add_media_from_disk`,
`set_custom_properties`, `update_custom_property`, `set_order`,
`reorder`, `find_by_uuid`, `clear_collection`, `fallback_url`,
`url_or_fallback`, `responsive_srcset`, `responsive_url`,
`regenerate_conversions_for_media`, `regenerate_conversions_with`;
`Collection` (`src/collections.rs`); `UrlGenerator`,
`PathGenerator`, `FileNameGenerator` and the `Default*` structs
(`src/generators.rs`); `MediaAdded`, `MediaDeleted`,
`MediaConversionsRegenerated` (`src/events.rs`);
`GenerateMediaConversions`, `QueuedConversion`, `QueuedWatermark`
(`src/jobs.rs`); the migration
`2026_12_06_000002_add_media_features.rs`. No new env vars (all new
behaviour is builder methods). Behaviour changes to call out: the
JPEG-default format change (gap 1); WebP quality ignored (lossless
encoder); PDF/video conversions need `pdftoppm`/`ffmpeg` at runtime;
the SSRF guard and its `allow_private_hosts` opt-in; the image
optimizer hook and how to wire `rupirate-image-optimizer` into it
(bytes in, optimized bytes out — e.g. its `optimize` function);
custom path generators must stay under their disk root; queued
conversions need a running queue worker and the `jobs` table for the
database driver.
