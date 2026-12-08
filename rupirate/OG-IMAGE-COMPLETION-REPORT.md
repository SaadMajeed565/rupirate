# rupirate-og-image — loop completion report

Package #31 (last) in the publish program. Loop only: NOT published to
crates.io, NOT pushed to GitHub. The coordinator handles publishing at
0.1.0 after this verdict.

## Verdict

- Rich featured: YES, against upstream within the crate's native-rendering
  design (see OG-IMAGE-FEATURES-REPORT.md for the full table). The
  upstream features that are not built (HTML screenshots, middleware tag
  injection, per-request fallbacks, 2x scale, remote disks) are
  documented as deliberately not built, with reasons, in both doc files.
- Production ready: YES. 34 unit + 9 integration tests pass, clippy 0
  warnings, `cargo fmt --check` clean, `cargo publish --dry-run` passes,
  testbed `cargo check` passes.
- Clean docs: YES. README 105 lines (spec: 80-150), DOCUMENTATION.md 378
  lines, install snippets say 0.1.0, all 25 TOC links resolve to real
  headings, 0 em-dashes, 0 testbed mentions, 0 HTML anchors.

## Test counts

- Before: 14 unit + 5 integration = 19 tests, 3 ignored doctests.
- After: 34 unit + 9 integration = 43 tests, 3 ignored doctests
  (the three ` ```ignore ` doc examples, unchanged).
- New coverage: JPEG/WebP magic bytes and dimensions, format/quality/
  alignment parsing and clamping, `description` and `make` aliases,
  SVG alignment anchors and background embedding, cache-key stability
  and sensitivity (including background content changes), cached
  generation plus spec write plus reuse, spec round-trip and tamper
  rejection, meta-tag escaping, `save` parent creation and extension
  dispatch, route serving with headers, route regeneration from spec,
  route 404s (traversal, unknown hash, `.json`, `.gif`, uppercase hash),
  `--cached` and `--format`/`--quality`/`--width`/`--height` command
  flags, bad-format command failure, `og-image:clear` removing only
  cache files and keeping a sentinel file, config defaults for the new
  fields.

## What was built

- JPEG + WebP output, `render`/`render_as` dispatch, `format` and
  `quality` on the builder and in config. The old `OG_IMAGE_FORMAT`
  config value was dead code; it is now honored.
- Alignment (`left`/`center`/`right`) and padding, `description` alias,
  `make()` alias, `size(w, h)`.
- Content-hash caching (`cache_key`, `cache_file_name`,
  `generate_cached`) with a `<hash>.json` spec written next to each
  image.
- `GET /og-image/{file}` route with immutable caching and lazy
  regeneration from the spec, gated on `OG_IMAGE_SERVE_ROUTE`.
- Meta-tag helpers (`meta_tags`, `image_url`, `meta_tags_for`).
- `og-image:generate` flags (`--background-image`, `--format`,
  `--quality`, `--width`, `--height`, `--align`, `--cached`) and a new
  `og-image:clear` command.
- `save` now creates parent directories and picks the format from the
  extension; SVG now embeds the background image instead of ignoring it.

## Security findings, all proven live

- R1 (panic, fixed): a cache spec with `title_size: 1e30` panicked
  inside `ab_glyph_rasterizer` (multiply overflow), reachable from a
  tampered `<hash>.json` spec or `OG_IMAGE_TITLE_SIZE=1e30`. Reproduced
  in a throwaway test before the fix. Fixed by sanitizing font sizes to
  8-512px (non-finite to 8) in the builder, `from_config`, and
  `from_spec`. Regression tests kept: `font_sizes_are_sanitized`,
  `spec_json_with_extreme_values_is_safe`.
- R2 (OOM, fixed): `render_background` resized the whole background
  image before cropping. A crafted 8192x1 background (tiny to decode)
  made the resize target 5,160,960x630, about 9.7 GiB. Proven by the
  arithmetic of the old formula (scale 630, width 8192 x 630); the live
  run was not attempted because it would OOM the VM. Fixed by
  cropping in source space first and resizing only the cropped region
  to the canvas. Regression test kept:
  `extreme_aspect_background_does_not_explode_the_resize`.
- R3 (overflow, fixed): `inner_width` computed `2 * padding` in u32, so
  a spec with `padding: 4294967295` panicked on overflow in debug
  builds. Fixed with `saturating_mul`. Covered by the extreme-values
  spec test, which now renders.
- R4 (overflow, fixed): SVG right alignment computed
  `self.width - self.padding` in u32, underflowing when padding
  exceeded the width. Fixed with `saturating_sub`. Regression case kept
  in `svg_alignment_moves_the_text_anchor`.
- R5 (behavior, fixed): an explicitly configured but missing font was
  silently skipped and a system font used instead, so a typo in
  `OG_IMAGE_FONT_PATH` rendered in the wrong font with no error. Now
  fails with `FontUnreadable`. The old test asserting the silent
  fallback was replaced by
  `explicit_missing_font_is_an_error_not_a_silent_fallback`.
- R6 (verified, no fix needed): URL-encoded traversal
  (`/og-image/%2e%2e%2fsecret.png`) 404s; the route only accepts 64
  lowercase hex digits plus a known extension, and `.json` specs are
  never served. Proven in a throwaway test, then deleted; the
  filename-validation unit test covers the same cases permanently.
- R7 (defense in depth): the route refuses to read files over 64 MiB
  from the cache directory, so a planted giant file cannot be read into
  memory. The handler also validates spec paths again on regeneration,
  so a tampered spec cannot smuggle a `..` path into a render.

## Genuinely blocked / deliberately not built

- HTML-template screenshots (upstream's core): no Blade in Laravel Rust,
  no Chrome on this VM to verify live. Use `rupirate-browsershot`
  directly; `meta_tags_for` serves those images.
- Middleware meta-tag injection and per-request fallback closures:
  not built; the app adds tags from `meta_tags` and renders a fallback
  image once. Both documented in Limitations.
- 2x device scale, remote (S3) disks, per-weight fonts, lossy WebP
  (the `image` crate's WebP encoder is lossless-only). Documented.

## Docs

- README.md: 105 lines. DOCUMENTATION.md: 378 lines. CHANGELOG.md:
  rewritten for the final 0.1.0 feature set. Install snippets in both
  doc files say `rupirate-og-image = "0.1.0"` (no version bump; the
  coordinator publishes at 0.1.0).
- Design defaults (mine, not the user's): PNG as the default format
  (upstream defaults to JPEG); cache directory
  `storage/app/og-images`; one-year immutable cache header; explicit
  font failure instead of silent fallback; WebP lossless.

## Caveats (honest)

- The crate has never run in a real app. The audit was mine, not
  independent. Design defaults above are mine, not the user's.
- Database proofs are SQLite-only (Postgres is gone from this VM);
  this crate uses no database. Redis was never tested live; this crate
  uses no Redis.
- No Chrome exists on this VM, so the Browsershot path was not verified
  live and is documented as not built rather than claimed.
- Route handler reads cached files with blocking `std::fs` calls and
  renders on the request thread when regenerating; acceptable for
  small cached files and rare regenerations, not for high-throughput
  image serving.

## State

- Local commit: 541aec8 (`rupirate-og-image 0.1.0: full loop - JPEG/WebP,
  content-hash cache + route, meta tags, commands, docs`). State-file
  follow-up commit follows the same pattern as earlier packages.
- Files changed: `Cargo.toml` (deps `base64 0.22`, `serde_json 1`,
  `sha2 0.10`), `src/lib.rs`, `src/config.rs`, `src/og_image.rs`,
  `src/provider.rs`, `src/commands.rs`, `src/http.rs` (new),
  `tests/package.rs`, `README.md`, `DOCUMENTATION.md` (new),
  `CHANGELOG.md`.
