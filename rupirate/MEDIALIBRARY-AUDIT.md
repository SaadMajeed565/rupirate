# Medialibrary Audit — Step A + Step A2

**Date:** 2026-12-06 · **Crate:** `rupirate-medialibrary` 0.1.0, standalone, never published ·
**Scope:** all source files read line by line (`src/library.rs`, `src/media.rs`,
`src/config.rs`, `src/commands.rs`, `src/provider.rs`, `src/lib.rs`), the
migration, `tests/package.rs`, README, CHANGELOG, Cargo.toml. Database proofs
run against SQLite only — Postgres is gone from this VM.

**Baseline:** 7 lib tests + 9 package tests pass, 0 failed. Clippy 0 warnings.
`cargo fmt --check` shows pre-existing drift in `src/library.rs` (not
introduced by this audit; `tests/redteam.rs` is fmt-clean).

## Verdict

Security posture is good for the crate's narrow scope, and the December 3
path-traversal fix held against every re-attack. But the crate is a subset of
upstream Spatie, not a port of it: resize-only conversions, one disk, no
queues, no responsive images, no collection rules, no events, no custom
properties. It is close to production ready on its own scope and far from
fully featured against upstream. One High (the `media:clear` root wipe) must
be fixed before any publish.

## Findings by severity

**Counts: 0 Critical, 1 High, 5 Medium, 7 Low.**

### High

#### H1 — `clear_all()` / `media:clear` recursively deletes the entire configured disk root, with no guard and no confirmation
- **Where:** `src/library.rs` (`clear_all`), `src/commands.rs` (`clear`).
- **What:** `clear_all()` deletes all `media` rows, then calls
  `std::fs::remove_dir_all(&self.root)` on the configured `MEDIA_DISK_ROOT`.
  Nothing checks that the root is a dedicated media directory, that it is
  non-empty, or that it is not a shared directory. The `media:clear`
  command runs it immediately with no `--force` / confirmation prompt.
- **Proof (live, `tests/redteam.rs` R-T5):** disk root seeded with an
  unrelated file `keep-me.txt`, one media added, `clear_all()` called —
  the unrelated file is deleted along with the media.
- **Impact:** a misconfigured `MEDIA_DISK_ROOT` (e.g. `storage/app`
  instead of `storage/app/media`, or an absolute path) turns a routine
  clear into loss of everything under that root. The default is safe, so
  this needs operator error to trigger — but the command is one typo away
  from disaster with no guardrail at all.
- **Also:** the operation is non-atomic — rows are deleted first, then
  the directory. A failure between the two leaves orphaned files with no
  rows pointing at them.

### Medium

#### M1 — `add_media` leaves a committed row + file after a conversions-directory failure
- **Where:** `src/library.rs` (`add_media`).
- **What:** the original-file write is wrapped in a closure that rolls
  back the DB row and removes the media dir on failure — but the
  conversions-directory guard
  (`ensure_media_subdirectory(&self.root, &self.conversions_dir(id))?`)
  runs AFTER that closure, outside it. If it fails, `add_media` returns
  `Err` while the row and the original file remain.
- **Proof (live, R-T6):** a symlink planted at the predicted
  `<root>/1/conversions` makes `add_media` error, yet `find(1)` returns
  the row and `<root>/1/photo.png` exists on disk.
- **Impact:** the caller is told the attach failed, but the media exists.
  A retry creates a duplicate; an app that treats the error as "not
  stored" now has media it does not know about.

#### M2 — File write follows a pre-planted symlink at the file path
- **Where:** `src/library.rs` (`add_media`, `std::fs::write(dir.join(file_name), bytes)`).
- **What:** the guards check the media *directory* for symlinks, but the
  file itself is never checked before writing. `std::fs::write` follows a
  symlink at the destination.
- **Proof (live, R-T20):** a symlink pre-planted at `<root>/1/photo.png`
  (first id in a fresh DB) pointing at a victim file — `add_media`
  overwrites the victim file with the uploaded PNG bytes.
- **Impact:** arbitrary file overwrite with attacker-controlled bytes.
  Precondition is narrow — the attacker needs local filesystem write
  access to the media root to plant the link (or another bug that creates
  symlinks) — so Medium, not High.

#### M3 — `regenerate_conversions` aborts midway, leaving a partially regenerated library
- **Where:** `src/library.rs` (`regenerate_conversions`).
- **What:** the loop propagates the first `ensure_media_subdirectory`
  error with `?`. Media processed before the failure keep their new
  conversions (and their updated `conversions` JSON); media after it are
  never touched.
- **Proof (live, R-T11):** two image media, second one's conversions dir
  replaced with a symlink — `regenerate_conversions` returns `Err`, the
  first media's thumb is regenerated, the second's is not.
- **Impact:** the library is left inconsistent (some media on the new
  conversion set, some on the old) and the command must be re-run; there
  is no skip-and-continue or resume. The error is at least surfaced, so
  this is the low end of Medium.

#### M4 — Stored `mime_type` is caller-supplied and never verified against the bytes
- **Where:** `src/library.rs` (`add_media` stores `mime` verbatim).
- **What:** the crate checks the bytes before generating conversions
  (`bytes_are_convertible_image`), but the `mime_type` column records
  whatever the caller claimed. Nothing sniffs the content.
- **Proof (live, R-T8):** HTML bytes stored with mime `image/png`, and
  PNG bytes stored with mime `text/html` — both recorded as claimed.
- **Impact:** any app that serves files using the stored mime (the
  README's own serving story — serve `disk_root` at `url_prefix`) can be
  tricked into serving attacker content under a chosen Content-Type. An
  HTML file stored as `text/html` and served inline from the app origin
  is stored XSS. The serving layer owns the final Content-Type decision,
  so Medium, not High.

#### M5 — No authorization / ownership model; any holder of a `MediaLibrary` can read or delete any model's media
- **Where:** the whole public API (`src/library.rs`).
- **What:** `add_media`, `delete_media`, `read`, `clear_all` take no
  caller identity. `delete_media(id)` deletes whatever row that id is,
  regardless of who owns the model. The app must enforce ownership, but
  the README never says so.
- **Proof:** code reading (no auth parameter exists anywhere in the API)
  plus the testbed pattern — `src/http/handlers/uploads.rs` wraps calls
  in `Authenticated(user)` itself, so the expectation is implicit, not
  documented.
- **Impact:** an app that exposes a delete/read endpoint taking a media
  id without its own ownership check has an IDOR. Standard for a
  library (Spatie PHP does no auth either), but the crate should state
  that authorization is the app's job.

### Low

#### L1 — `url()` does not percent-encode file names
- **Where:** `src/library.rs` (`url`).
- **Proof (live, R-T7):** a file named `a b.png?x=1#frag` produces the
  URL `/storage/media/<id>/a b.png?x=1#frag` — raw space, `?` and `#`.
- **Impact:** broken links for such names; the `?`/`#` inject a query
  string / fragment into generated URLs.

#### L2 — No length validation on `model_type` / `collection_name` / `name`
- **Where:** `src/library.rs` (`add_media`).
- **Proof (live, R-T9):** a 100 KiB `name` and a 100 KiB `collection`
  are stored verbatim.
- **Impact:** metadata bloat / storage abuse through unbounded strings.
  Only the file bytes are capped (`MEDIA_MAX_FILE_BYTES`).

#### L3 — `media_for()` has no limit or pagination
- **Where:** `src/library.rs` (`media_for`).
- **Proof (live, R-T10):** 200 rows for one model are all returned in a
  single call.
- **Impact:** a model with many media rows can blow up memory; the API
  offers no way to page.

#### L4 — Duplicate conversion names are not deduped or validated
- **Where:** `src/library.rs` (`add_media`, the `made` vec).
- **Proof (live, R-T17):** conversions `[thumb 50x50, thumb 60x60]`
  produce `conversions = ["thumb", "thumb"]` in the DB; the second file
  silently overwrites the first.
- **Impact:** confusing metadata; a misconfigured conversion list
  silently loses a variant.

#### L5 — Relative `disk_root` resolves against the process CWD, not the application base path
- **Where:** `src/config.rs` (doc comment) vs `src/library.rs`
  (`MediaLibrary::new` stores the raw path).
- **Proof (live, R-T21):** `MediaLibrary::new` with
  `disk_root = "storage/app/media"` returns exactly that relative path
  from `root()` — nothing joins it to a base path.
- **Impact:** launching the app from a different working directory
  silently stores media elsewhere. The doc comment claims base-path
  resolution that the code does not do.

#### L6 — Symlink guards are check-then-use, not atomic
- **Where:** `src/library.rs` (`ensure_media_subdirectory`,
  `read_under_root`).
- **What:** the symlink check and the subsequent write/read are separate
  operations. A local attacker who can swap a path between the check and
  the use bypasses the guards.
- **Impact:** defense-in-depth limitation only — it needs local
  filesystem access, at which point the attacker can already write
  files directly. Noted, not rated higher.

#### L7 — Each `add_media` decodes the same image N+1 times
- **Where:** `src/library.rs` (`add_media`) + `src/media.rs`
  (`bytes_are_convertible_image`, `generate_conversion`).
- **What:** the bytes are decoded once for the convertible check, then
  once per conversion. With the two default conversions that is 3 full
  decodes of every image upload.
- **Impact:** CPU amplification on large uploads. Bounded by the 64 MiB
  decode cap, so Low — an efficiency note, not a vulnerability.

## Red-team results (Step A2)

19 attacks in `tests/redteam.rs`, all against local code and test data
only. **10 succeeded, 9 blocked.** Full suite: 7 lib + 9 package + 19
red-team = 35 passed, 0 failed (run twice in a row).

| # | Attack | Result | Finding |
|---|--------|--------|---------|
| R-T1 | Traversal file names (`../../evil.png`, `/etc/passwd`, `..\evil.png`, `a/b/c.png`) | BLOCKED — sanitized to one segment, file stays in its media dir | Dec 3 fix holds |
| R-T2 | Poisoned DB row (`file_name = ../../etc/passwd` via direct UPDATE) | BLOCKED — `read()` errors, `url()` contains no `..` | Dec 3 fix holds, incl. poisoned rows |
| R-T3 | Symlink at `<root>/<id>`, then `delete_media` | BLOCKED — victim dir survives | std `remove_dir_all` removes the link, not the target |
| R-T4 | `MEDIA_DISK_ROOT` is a symlink, then `clear_all` | BLOCKED — victim dir survives | Same std behaviour |
| R-T5 | `clear_all` with unrelated files in a shared root | SUCCEEDED — unrelated `keep-me.txt` deleted | H1 |
| R-T6 | Symlink at predicted `<root>/1/conversions`, then `add_media` | SUCCEEDED — call errors, row + file remain | M1 |
| R-T7 | File name with `?`, `#`, space in `url()` | SUCCEEDED — raw metacharacters in URL | L1 |
| R-T8 | HTML bytes as `image/png`, PNG bytes as `text/html` | SUCCEEDED — mime stored verbatim | M4 |
| R-T9 | 100 KiB `name` / `collection` | SUCCEEDED — stored verbatim | L2 |
| R-T10 | 200 media rows, one `media_for` call | SUCCEEDED — all 200 returned | L3 |
| R-T11 | One bad conversions dir during `regenerate_conversions` | SUCCEEDED — aborts midway, partial regeneration | M3 |
| R-T12 | `delete_media` on one of two media (control) | BLOCKED — other media untouched | Scoping correct |
| R-T15 | Traversal in `name` (control) | BLOCKED — `name` never used as a path | Correct |
| R-T17 | Two conversions named `thumb` | SUCCEEDED — `conversions = ["thumb", "thumb"]` | L4 |
| R-T18 | Traversal in a configured conversion name | BLOCKED — `Conversion::file_name` sanitizes | Dec 3 fix holds |
| R-T19 | Traversal in the conversion argument to `read()` | BLOCKED — sanitized to one segment | Dec 3 fix holds |
| R-T20 | Symlink pre-planted at `<root>/1/photo.png`, then `add_media` | SUCCEEDED — victim file overwritten with uploaded bytes | M2 |
| R-T21 | Relative `disk_root` | SUCCEEDED — stored verbatim, CWD-relative | L5 |
| R-T22 | Symlink as a child file inside a media dir, then `delete_media` | BLOCKED — victim file survives | std does not follow child symlinks |

Notes on the red-team run: an early version of the tests reused
deterministic temp roots across runs and collided with leftover symlinks
from the previous run (3 false failures). The harness now includes the
process id in each root; the suite passes twice consecutively.

### What held (worth recording)

- The Dec 3 traversal fix is thorough: `sanitize_file_name` is applied
  in `add_media`, `read`, `url`, `regenerate_conversions`, and
  `Conversion::file_name`, including for poisoned DB rows — not just for
  fresh caller input.
- The image decode caps work: 8,192 px max dimension, 64 MiB max
  allocation, allow-listed formats (PNG/JPEG/WebP/GIF/BMP/TIFF). SVG is
  deliberately excluded from conversions, with a comment explaining the
  XSS reason.
- MIME spoofing does not generate conversions: bytes are decode-checked,
  not just trusted from the supplied mime (existing test
  `mime_spoof_does_not_generate_conversions`, re-proven here).
- `delete_media` is correctly scoped to its own id's directory (R-T12).

## Feature-parity gaps vs upstream Spatie `spatie/laravel-medialibrary` v11

Upstream reference: Spatie docs (Defining conversions, collections,
responsive images) and the v11 schema. Each gap is a missing feature, not
a hardening fix.

1. **Conversions are resize-only, always PNG.** Upstream conversions are
   a full manipulation chain (spatie/image): crop, fit, format
   (WebP/AVIF/JPG, `keepOriginalImageFormat`), quality, sharpen, blur,
   watermark. This crate only scales to fit inside a box and always
   encodes PNG — a JPEG upload's conversions are PNG (larger).
2. **No queued conversions.** Conversions run synchronously inside
   `add_media`, blocking the request. Upstream has `queued()` conversions
   via jobs.
3. **No responsive images.** No srcset / width variants / placeholder.
   Upstream has `withResponsiveImages()`.
4. **No PDF / video conversions.** Upstream renders PDF pages
   (`pdfPageNumber`) and video frames (`extractVideoFrameAtSecond`) as
   thumbnails. This crate only handles raster images.
5. **Single disk only.** One `MEDIA_DISK_ROOT` for everything. Upstream
   has per-collection disks (local / S3 / …) and a separate
   `conversions_disk`.
6. **No collection rules.** Upstream `registerMediaCollections` gives
   `singleFile()`, `acceptsMimeTypes()`, `useDisk()`, fallback URLs.
   Here collections are bare strings: no single-file collections, no
   per-collection mime allow-list, no fallback.
7. **No custom properties.** Upstream stores arbitrary JSON metadata per
   media (alt text, uploaded-by, expiry). This crate has no
   `custom_properties` column or API.
8. **No UUID.** Upstream media rows carry a `uuid`; this crate is
   integer id only.
9. **No ordering API.** `order_column` exists in the schema and
   `media_for` sorts by it, but nothing can set or reorder it. Upstream
   has ordering / reorder support.
10. **No add-from variants.** Upstream has `addMediaFromUrl`,
    `addMediaFromBase64`, `addMediaFromDisk`. This crate takes bytes only.
11. **No events.** Upstream emits `MediaHasBeenAddedEvent`,
    `MediaHasBeenDeletedEvent`, etc. This crate emits nothing.
12. **No clear-by-collection.** Only per-id `delete_media` or wipe-all
    `clear_all`. Upstream has `clearMediaCollection`.
13. **No custom URL / path / file-name generators.** Fixed layout
    `<root>/<id>/` and `<root>/<id>/conversions/`, fixed URL shape.
    Upstream lets the app override all three.
14. **Conversions are global, not per-model / per-collection.** One
    conversion set for the whole library (`with_conversions` on the
    service). Upstream registers conversions per model with
    `performOnCollections`.
15. **No image-optimizer hook.** Upstream has `nonOptimized()` /
    optimizer integration for conversions. This crate has no optimizer
    step (the workspace's separate `rupirate-image-optimizer` crate is
    not wired in).

**What matters for a 1.0-level port:** gaps 1, 2, 5, 6, 7, 11 and 14 are
the core of the upstream API — a port without them is a file store with
thumbnails, not a media library. Gaps 3, 4, 8, 9, 10, 12, 13, 15 are
real but secondary.

## Docs state

README only (no DOCUMENTATION.md yet — the two-file spec is a Step B
item). The README does not state that authorization is the app's job
(M5), does not warn that `media:clear` deletes the whole configured
root (H1), and its config comment claims base-path resolution for a
relative `disk_root` that the code does not do (L5).

## Honest caveats

- This crate has never run in a real app. This audit is the auditor's
  own, not independent. Database proofs are SQLite only (Postgres is gone
  from this VM). Redis is never tested live.
- The Dec 3 QA "Ready" rating and the Dec 3 traversal fix were both
  re-verified live here rather than taken on trust.
