# rupirate-image-optimizer — completion report

Loop worker report, 2026-12-08. Package #17 in the publish program. No publish
to crates.io and no GitHub push were done in this loop; the coordinator handles
shipping.

## Verdict

- **Rich featured: YES.** All seven upstream tools with exact upstream
  default arguments, `optimize_to`, per-optimizer timeouts, log-and-continue
  failures with `throws` / `on_error`, safe output, global quality, custom
  chains and custom optimizers, content-based format detection, and
  `log`-facade logging. Parity table and deliberate differences are in
  [IMAGE-OPTIMIZER-FEATURES-REPORT.md](IMAGE-OPTIMIZER-FEATURES-REPORT.md).
- **Production ready: YES.** 36 tests pass (0 failed), clippy 0 warnings,
  `cargo fmt --check` clean, `cargo publish --dry-run` passes, testbed
  `cargo check` passes.
- **Clean docs: YES.** README 80 lines, DOCUMENTATION.md 395 lines, both to
  the two-file spec, install snippets at 0.1.0. Every code example in both
  files was compiled and run against the real crate before delivery.

## Tests: 8 before, 36 after

Before: 5 unit + 2 integration + 1 doctest. After: 25 unit + 10 integration +
1 doctest, all passing, stable across repeated runs.

The 10 integration tests run against the real binaries for every format
(JPEG, PNG, GIF, SVG, WebP, AVIF), with embedded fixtures generated from real
files. They were confirmed to run for real (no silent skip) on this VM. The
unit tests cover detection, quality mapping, timeouts, `throws`, `on_error`,
custom optimizers, safe output (grow / discard / pre-existing destination /
symlink), and a shell-injection attempt with `$(touch MARKER)` in the file
name.

## What was built and fixed

- Added optipng, cwebp, and avifenc (+ avifdec): the crate covered 4 of 7
  upstream tools and now covers all 7. WebP and AVIF were previously
  `UnsupportedType`.
- Fixed jpegoptim defaults (`-m85 --strip-all --all-progressive`; the old
  args lacked `--all-progressive`) and svgo invocation (now
  `--input=<path> --output=<path>` as upstream does).
- Added `optimize_to`, `safe_output` with `OutputStatus`, per-optimizer
  timeouts (60s default, `Duration::ZERO` disables), `throws`, `on_error`,
  `with_quality` / `set_quality`, `Tool` enum, `add_optimizer`,
  `set_binary_path`, `set_options`, `get_optimizers`, and content-based
  format detection (`ImageFormat`, `detect_format`).
- Changed the failure policy from fail-fast to log-and-continue with
  `report.failed`, matching the upstream Rust/Go ports. `throws(true)`
  restores fail-fast.
- Fixed, all proven live: hung optimizer with no timeout (S1), non-executable
  file counted as an installed binary (S2), optimizers growing files
  (S4: gifsicle +101 bytes on a GIF, pngquant +13 bytes on a 1x1 PNG),
  pngquant exit 99 killing the old fail-fast run (S8). Shell injection via
  file paths was attempted and is not vulnerable (S3). Details and the full
  list are in the features report.
- New dependency: `log 0.4` only (the standard logging facade, already used
  by medialibrary). No other dependency was added.

## Docs

- README.md: 80 lines (spec: 80-150), install snippet `rupirate-image-optimizer = "0.1.0"`.
- DOCUMENTATION.md: 395 lines, Laravel-docs style, running example
  (`uploads/photo.jpg`) used throughout, TOC slugs verified against headings.
- CHANGELOG.md: 0.1.0 entry rewritten for the initial release, dated
  2026-12-08.
- Version NOT bumped: ships at 0.1.0 as instructed.

## Environment note

`svgo` and `avifenc`/`avifdec` were not installed on this VM at loop start.
I installed them (libavif-bin 1.0.4 via apt, svgo 3.3.5 via npm) so the AVIF
and SVG paths could be proven with real binaries instead of stand-ins. They
are system tools, not crate dependencies.

## Honest caveats

- The crate has never run in a real application.
- The audit was mine alone, not an independent review.
- The design defaults (missing binary is a skip, log-and-continue default,
  struct-based custom optimizers, `log` facade instead of a `Logger` trait)
  are mine, not the user's; they are recorded in the features report.
- Database proofs do not apply: this crate has no database code and no
  migrations. Redis was never involved.
- Pngquant exit 99 on the gradient-PNG fixture depends on the installed
  pngquant version; the tests assert only version-robust properties there.
- The `log` output is silent unless the application initializes a logger.

## Local commit

- `0cd5f3c` — "rupirate-image-optimizer 0.1.0: full-featured rebuild against spatie/image-optimizer" (crate + both reports).
