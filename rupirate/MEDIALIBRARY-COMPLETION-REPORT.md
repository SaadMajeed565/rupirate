# Medialibrary Fix — Step B + Step C Completion Report

**Date:** 2026-12-06 · **Crate:** `rupirate-medialibrary` 0.1.0, standalone,
never published · **Audit:** `MEDIALIBRARY-AUDIT.md` (0 Critical, 1 High,
5 Medium, 7 Low) · **User approval:** "fix them all with your defaults"
(2026-12-06). The 15 upstream feature-parity gaps were NOT built in this
run — that is a separate later step. Nothing was published to crates.io
and nothing was pushed to GitHub.

## Verdict (final, after the full loop)

All 13 findings are fixed and re-proven by the inverted red-team suite,
all 15 upstream parity gaps are built (see
`MEDIALIBRARY-FEATURES-REPORT.md`), the two-file docs are written, and
the final re-read found three more issues (F1–F3 below), all fixed and
re-proven. The crate is production ready, rich featured against
upstream Spatie v11, and clean docs, to the same standard as the other
hardened packages. Nothing was published to crates.io and nothing was
pushed to GitHub — the ship needs the user's approval.

## Defaults chosen (mine, not the user's — one by one)

1. **H1 clear guard:** `clear_all()` deletes only the directories of
   rows in the `media` table, never the whole disk root; the root
   directory itself is removed only when it ends up empty. `media:clear`
   additionally requires `--force` (no interactive prompt, so scripts
   and CI never hang on it). A symlinked disk root is refused outright.
2. **M1 atomicity:** the whole disk phase of `add_media` (original
   write, conversions guard, conversion writes, conversions UPDATE)
   runs in one failure scope — any error deletes the row and removes
   the media directory.
3. **M2 symlink write:** file writes use `create_new`, which fails when
   the path already exists, including as a (dangling) symlink. A stale
   regular file from a previous incarnation of the id (database reset
   without clearing the disk) is removed first; a symlink is never
   removed or followed — the write fails instead.
4. **M3 regenerate:** bad media are skipped and reported via a new
   `RegenerateReport { regenerated, skipped, failures }` from
   `regenerate_conversions_report()`; `regenerate_conversions()` keeps
   its signature and returns an error summarising the skips.
5. **M4 mime:** content is sniffed (image magic bytes via the `image`
   crate, PDF/ZIP/gzip signatures, SVG/XML/HTML markup, plain text).
   A claim in a different family than the sniffed content is rejected;
   same-family claims are kept; plain text is the fallback bucket
   (any text claim is kept); no claim stores the sniffed type.
6. **M5 authorization:** documentation only — the README gains a
   Security section and the `MediaLibrary` docs state plainly that
   authorization is the app's job. No ownership check was added:
   Spatie PHP does no auth either, and there is no caller identity in
   the API to check against.
7. **L1 URLs:** file names and conversion names in `url()` are
   percent-encoded with the framework's own rules (alphanumerics and
   `-._~` pass through, everything else `%XX`).
8. **L2 caps:** `model_type` / `collection` / `name` capped at 255
   characters, `file_name` at 255 bytes (the filesystem limit).
9. **L3 listing:** `media_for` is capped at `MEDIA_LIST_LIMIT`
   (default 1000, new `list_limit` config field); new
   `media_for_limited(limit)` and `media_for_paged(limit, offset)`
   methods page further; `first_media` now uses LIMIT 1.
10. **L4 conversions:** `with_conversions` drops duplicate names
    (first wins) and empty names.
11. **L5 disk root:** the provider resolves a relative `MEDIA_DISK_ROOT`
    against the application base path (`config.app.base_path`);
    direct `MediaLibrary::new` construction keeps the path verbatim
    (documented CWD-relative behaviour).
12. **L6 symlink window:** documented as a known limitation — the
    write side is closed by `create_new` (M2); the read side remains
    check-then-use, which needs local filesystem write access to
    exploit, at which point the attacker can write files directly.
13. **L7 decode once:** `decode_image` decodes once per attach /
    regenerate; `generate_conversion_from_image` builds every
    conversion from the decoded image.

## Per-finding proof (test)

- H1: red-team R-T5 inverted — unrelated `keep-me.txt` survives,
  media row and files are gone, root dir remains; R-T4 — symlinked
  root is refused. Package test: `media:clear` without `--force`
  fails and deletes nothing; with `--force` it clears.
- M1: R-T6 inverted — symlinked conversions dir errors AND the row
  and original file are gone.
- M2: R-T20 inverted — pre-planted file symlink errors, victim file
  untouched, no row left behind.
- M3: R-T11 restructured — bad dir on the FIRST media, run continues
  past it, second media is regenerated, report names the skip.
- M4: R-T8 inverted — HTML-as-image and image-as-HTML both rejected;
  same-family claims and no-claim sniffing still work (unit tests in
  `src/media.rs`).
- M5: README Security section + `MediaLibrary` doc comment.
- L1: R-T7 inverted — URL contains `a%20b.png%3Fx%3D1%23frag`.
- L2: R-T9 inverted — 100 KiB metadata rejected; 255 chars accepted,
  256 rejected.
- L3: R-T10 rewritten — default cap, `media_for_limited`,
  `media_for_paged` slices, `first_media` with LIMIT 1.
- L4: R-T17 inverted — `["thumb", "thumb"]` becomes `["thumb"]`,
  empty names dropped.
- L5: R-T21 updated + new R-T23 — provider resolves a relative root
  against the crate directory in tests.
- L6: documented in code comments and this report; no test (the
  window needs local filesystem write access).
- L7: unit test `decode_once_generates_many_conversions`.

## Verification (Step C)

- Crate tests: **11 lib + 10 package + 20 red-team = 41 passed,
  0 failed** (baseline was 7 + 9 + 19 = 35; +4 lib unit tests,
  +1 package test, +1 red-team test R-T23). Full suite run three
  times consecutively after the fix, all green.
- Red-team: all 10 previously-successful attacks now fail (or are
  documented as unchanged: the 9 blocked attacks still pass
  unchanged).
- Clippy: **0 warnings** (`--all-targets`). Fmt: **clean**
  (pre-existing drift in `src/library.rs` is gone — the file was
  rewritten and formatted; `cargo fmt -p rupirate-medialibrary` only,
  no other crate touched).
- Publish dry-run: **passes** (`cargo publish --dry-run --allow-dirty`).
- Testbed: `cargo check --all-targets` passes; full suite with
  services up: **17 passed, 0 failed** (unchanged). No testbed code
  needed changing — the testbed uses `add_media` with real image
  bytes and matching mimes, and `media_for` well under the cap.

## Breaking changes (small, all documented)

- `MediaLibraryConfig` gains a `list_limit: u32` field — exhaustive
  struct literals must add it (same break sanctum had; noted in
  CHANGELOG).
- `media:clear` now requires `--force` (was unconditional).
- `add_media` now rejects cross-family MIME mismatches and metadata
  over 255 characters (was stored verbatim).
- `media_for` now caps at 1000 rows by default (was unbounded).
- `regenerate_conversions` now returns an error summarising skipped
  media when any are skipped (was: error on the first failure with
  no summary; success return unchanged).

## Deliberately left alone

- **No new dependencies.** Mime sniffing reuses the `image` crate;
  percent-encoding is 10 lines mirroring the framework's
  `encode_segment`; no `percent-encoding`, `tree_magic`, or `libc`
  crate was added.
- **A symlinked disk root is legitimate for `add_media`.** Storage
  roots are commonly symlinks (e.g. to a mounted volume); only the
  destructive `clear_all` refuses one.
- **No DOCUMENTATION.md yet.** The README was updated for the fixes
  (97 lines, in the 80–150 spec range) but the full two-file docs
  rewrite is a later step, with the parity build.
- **Version stays 0.1.0.** The CHANGELOG carries an Unreleased entry;
  the bump happens when the parity build ships and publishes.

## The 15 parity gaps — still open (not built in this run)

Resize-only always-PNG conversions (no crop/fit/format/quality/
watermark); no queued conversions; no responsive images; no PDF/video
conversions; single disk only; no collection rules; no custom
properties; no UUID; no ordering API; no add-from-URL/base64/disk;
no events; no clear-by-collection; no custom URL/path/file-name
generators; conversions global, not per-model/per-collection; no
image-optimizer hook. Core gaps for a 1.0-level port: 1, 2, 5, 6, 7,
11, 14.

## Final re-read loop (2026-12-06, after the features build + docs)

The whole crate was re-read line by line a second time. It found three
new issues, all proven live before fixing:

- **F1 (functional gap):** AVIF/ICO/QOI/TGA/DDS/EXR/HDR/PNM/Farbfeld
  uploads were rejected. The issue-(b) fix in `source_image`
  (`src/library.rs`) failed the attach whenever the sniffed content
  was any `image/*` type but decoding failed, but the decode
  allow-list only covers PNG/JPEG/WebP/GIF/BMP/TIFF. Proven live
  with throwaway tests (AVIF and ICO attaches both failed), then
  fixed: the attach now fails only when the sniffed MIME maps to a
  decodable format (`mime_to_image_format` returns `Some`); other
  image types store without conversions, like SVG. A corrupt PNG
  still fails the attach. Regression tests in `tests/package.rs`:
  `avif_upload_stores_without_conversions`,
  `ico_upload_stores_without_conversions`,
  `corrupt_png_still_fails_the_attach`.
- **F2 (security, SSRF bypass):** IPv4-mapped IPv6 addresses passed
  the SSRF guard. `is_non_public_ip` (`src/download.rs`) never
  unwrapped them, so a DNS name resolving to `::ffff:127.0.0.1`
  was judged by the V6 branch and allowed. The literal form
  `http://[::ffff:127.0.0.1]/` happened to be blocked anyway, but
  for the wrong reason: `url.host_str()` keeps the brackets, which
  neither `IpAddr` parsing nor `to_socket_addrs` accepts, so every
  IPv6 literal failed closed as "did not resolve" — blocking
  legitimate public IPv6 hosts too. Fixed both: the V6 branch now
  unwraps mapped (`to_ipv4_mapped`) and compatible (`::a.b.c.d`)
  forms and judges them by the v4 rules (loopback/unspecified are
  checked first so `::1` and `::` cannot fall through), and
  `host_block_reason` now matches on the parsed `url.host()`
  (`Host::Ipv4` / `Host::Ipv6` / `Host::Domain`) instead of the
  bracketed string. Regression tests in `src/download.rs`:
  mapped loopback/private blocked, mapped public and public IPv6
  literals (`2606:4700:4700::1111`) allowed.
- **F3 (minor, async runtime):** `render_preview` (`src/render.rs`)
  blocked the async executor thread up to 30s (`run_with_timeout`
  polls with `std::thread::sleep`) when called from async
  `add_media`/`regenerate_one`. Fixed: `source_image` is now async
  and the render runs in `tokio::task::spawn_blocking`; a render
  failure (or a dropped blocking task) still means no conversions,
  the attach still succeeds. New dependency `tokio = "1"` with
  feature `rt` only (the framework already runs on tokio; the crate
  already had it as a dev-dependency). The crate's other CPU-bound
  work (image decode, conversion generation) stays inline in async
  functions, bounded by the 20 MiB input cap — documented, not
  changed.

The docs worker's 5 unsure items were all verified against the
framework source and the crate source, and the docs needed no
correction except one added sentence (AVIF/ICO uploads store without
conversions, in the Conversions section):

1. Event listener registration: `Application::configure()
   .with_events(|events, _| events.listen(fn))` is real
   (framework `foundation/mod.rs`, `Dispatcher::listen`); the
   `#[listener]` attribute is an alternative discovery mechanism,
   not required here.
2. Optimizer wiring: `OptimizerChain::optimize(path)` takes a file
   path and optimizes in place (verified in the optimizer crate,
   including its own doctest using the crate-root import); the
   documented temp-file round-trip is correct.
3. `media:regenerate` on skipped media: `regenerate_conversions`
   returns an error summarising the skips and the command propagates
   it with `?`, so the CLI fails with the summary — as documented.
4. Queued conversions needing a `jobs` table for the database queue
   driver: verified (framework queue crate has the
   `create_jobs_table` migration; the driver reads `config.table`).
5. Responsive variants on regenerate: verified in source
   (`regenerate_one` passes `include_responsive: only.is_none()`).

## Final verification (after F1–F3)

- Crate tests: **26 lib + 31 feature + 13 package + 20 red-team +
  1 doctest = 91 passed, 0 failed** (package was 10, now 13 with
  the three F1 regression tests; lib was 26 with the F2 guard
  tests extended).
- Clippy: **0 warnings** (`--all-targets`). Fmt: **clean**.
- Publish dry-run: **passes** (`cargo publish --dry-run
  --allow-dirty`).
- Testbed: full suite with services up: **17 passed, 0 failed**
  (unchanged). No testbed code needed changing.

## Honest caveats

- Never run in a real app. This audit and fix are the author's own,
  not independent. Database proofs are SQLite only (Postgres is gone
  from this VM). Redis is never tested live.
- The Dec 3 path-traversal fix still holds against every re-attack
  (R-T1, R-T2, R-T18, R-T19 all still blocked).

## Phase A quality sweep addendum (2026-12-15)

State found: previous worker had bumped to 0.4.0 and added concept
classes (`MediaAdder`, `MediaQuery`, `MediaUrls`, `MediaFiles`,
`MediaEditor`, `ConversionRegenerator`, `MediaLibraryBuilder`) but
left the flat API merely "supported", docs with a doubled
`rupirate/rupirate-medialibrary` URL segment, and no verification.

Finished: 40 flat methods are `#[deprecated(since = "0.4.0")]` with
warnings naming the concept-class replacement; internal callers use
the concept classes. Hostile pass added: SSRF blocks for 0.0.0.0/8,
192.88.99.0/24, Teredo-embedded, discard, benchmarking, ORCHID, and
SRv6 addresses; fetch errors no longer echo the client error (full
URL with credentials/query); stored-file reads capped at 64 MiB;
conversion output capped at 16.7 megapixels and watermark images at
8 MiB; queued conversion definitions validated before image work;
custom-property keys capped at every depth with nesting capped at
32; active SVG/HTML markup refused under an image MIME claim;
responsive file names sanitized before URL generation; PDF/video
renderers capped at 1920 pixels with an ffmpeg file-only protocol
whitelist. Docs rewritten concept-class-first, facade-first, with
single-segment absolute URLs.

Verified in the workspace (warm shared target, offline):
lib 30, dx 7, features 31, package 13, redteam 20, doctests 1
passed (1 ignored); clippy --all-targets clean; cargo fmt clean;
facade `cargo check -p rupirate --features activitylog,medialibrary`
clean. Facade constraint `rupirate-medialibrary = "0.4"` was already
present; not edited by this worker.

Caveats unchanged: DNS-rebinding TOCTOU on add-from-URL,
authorization is the application's job, SQLite-only DB proof, never
run in a real app, own audit not independent, PDF/video rendering
needs external binaries. Nothing published, pushed, or committed.

`cargo publish --dry-run --allow-dirty` passes from an isolated
copy of the crate (workspace resolution is currently broken by
another worker's facade excel constraint, unrelated to this crate).
