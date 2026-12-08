# rupirate-image-optimizer — features report

Loop worker report, 2026-12-08. Upstream judged against: Spatie `spatie/image-optimizer`
(PHP, main) and its official Rust port (`spatie-image-optimizer` 1.0.3, docs at
spatie.be/docs/image-optimizer-rust). Default options were verified against the
upstream docs and then verified live against the real binaries on this VM.

## Starting point

The crate was a thin shell-out: 4 of 7 tools (jpegoptim, pngquant, gifsicle,
svgo), extension-only routing, in-place only, no timeout, no output path, no
custom optimizers, no logging, fail-fast on any optimizer error, and wrong
defaults in two places (jpegoptim lacked `--all-progressive`, svgo passed no
`--input`/`--output` flags). 8 tests, 41-line README, no DOCUMENTATION.md.

## Upstream parity

| Upstream feature | Status |
| --- | --- |
| Jpegoptim `-m85 --strip-all --all-progressive` | Done, exact args |
| Pngquant `--quality=85 --force` | Done; uses `--output=<path>` (current upstream form, verified live; the older `--ext=.png` form gives identical output here) |
| Optipng `-i0 -o2 -quiet` | Done (was missing) |
| Svgo `--input=<path> --output=<path>`, no default options | Done (was missing the flags; current upstream main carries no default options) |
| Gifsicle `-b -O3` | Done (already present) |
| Cwebp `-m 6 -pass 10 -mt -q 90` | Done (was missing; WebP was `UnsupportedType`) |
| Avifenc + avifdec, decode to PNG then re-encode | Done (was missing; both steps share one deadline, temp PNG removed on every path) |
| `optimize(path, output)` / `optimize_to` | Done |
| Per-optimizer timeout, 60s default, zero disables | Done (spawn + poll + kill + reap; reader threads drain pipes, browsershot pattern) |
| Log-and-continue failures; `throws(true)` to abort; `on_error` handler | Done |
| Custom chains (`add_optimizer`, `Tool::with_options`) | Done |
| Custom optimizers | Done as a struct (`Optimizer::new` + `for_formats`); see the deliberate-difference note below |
| Global quality (`round(63 - q * 0.63)` for AVIF) | Done (`with_quality` / `set_quality`); defaults JPEG 85, PNG 85, WebP 90, AVIF cq-level 23 |
| `set_binary_path` (directory prefix) | Done |
| `useLogger` / logging | Done via the `log` facade (idiomatic Rust; no logger plumbing) |
| Safe output (publish only smaller, error-free) | Done (`safe_output`, `OutputStatus::Written` / `KeptOriginal` / `Discarded`) |
| Reports (sizes, timing, per-optimizer outcomes) | Done (`OptimizationReport` always returned; `failed` + `skipped` + `elapsed`) |
| Content-based routing (MIME, not extension) | Done (magic-byte sniffing; SVG falls back to extension) |
| Missing binary is a skip | Done, and now visible in `report.skipped` (PHP behavior) |

## What was built (beyond strict parity)

- `ImageFormat` enum + `detect_format`: magic-byte sniffing for JPEG, PNG,
  GIF, WebP, AVIF; SVG by `<svg` tag or `.svg` extension. A file with a
  known extension but wrong contents is `UnsupportedType`.
- `binary_exists` now checks the Unix execute bit, not just existence.
- Temp-file handling: safe-output working copies and AVIF decode scratch
  files are 0600 dotfiles beside the destination, removed by an RAII guard
  on every path out.
- `OutputStatus` and `OptimizerFailure` in the report, so callers can tell
  a published result from a kept original and a discarded candidate.

## Design decisions (mine, not the user's)

- Missing binary stays a **skip**, not a failure. That is the PHP
  upstream's behavior ("the package will automatically detect which
  optimization binaries are installed"). The newer Rust port treats it as a
  failure; this crate deliberately keeps the PHP behavior and makes it
  visible in `report.skipped`.
- Default error policy is **log and continue**, matching the Rust/Go ports.
  The old crate failed fast; `throws(true)` restores that.
- Custom optimizers are a **struct**, not a trait. Every built-in optimizer
  is a CLI tool, and the struct covers that case plus any other CLI tool.
  A service-backed optimizer (remote API) cannot be expressed; the upstream
  Rust port's `Optimizer` trait can. Documented in Limitations.
- Logging uses the **`log` facade** (new dependency `log 0.4`, already used
  by medialibrary), not an injectable `Logger` trait. The app picks its own
  logger implementation.
- `OptimizerChain::new()` is the factory equivalent; there is no separate
  `OptimizerChainFactory` type.
- Quality defaults vary by format (JPEG 85, PNG 85, WebP 90, AVIF cq-level
  23), per upstream's "the default quality varies by image type".

## Deliberately not built

- **Laravel integration**: no service provider, config file, middleware, or
  facade. This crate is framework-agnostic by design; the testbed calls it
  directly. The PHP `laravel-image-optimizer` middleware has no equivalent
  here.
- **Service-backed custom optimizers**: needs a trait; out of scope for a
  CLI-tool crate (see above).
- **SVGO 1 options**: current upstream main passes no default options to
  svgo (SVGO 3). Users on SVGO 1 pass `--disable=cleanupIDs` themselves via
  `set_options`.

## Security findings, all proven live

| # | Finding | Proof | Fix |
| --- | --- | --- | --- |
| S1 | No timeout: a hung optimizer blocked the caller forever | `sleep 30` stand-in binary | 60s default timeout, kill + reap; test asserts return in < 5s |
| S2 | Non-executable file sharing a binary name counted as installed | 0644 script named as the binary | Execute-bit check in `binary_exists`; tested |
| S3 | Shell injection via file paths | Attempted `$(touch MARKER)` + quote in the file name | Not vulnerable: literal argv, no shell; test proves the path arrives as one argument and no marker file appears |
| S4 | Optimizers can grow files | gifsicle grew a GIF 53538 → 53639 bytes; pngquant grew a 1x1 PNG 69 → 82 bytes | Safe output mode publishes only smaller results; tested with a growing stand-in |
| S5 | AVIF decode temp PNG could leak on failure | — | RAII `TempFile` guard; test asserts no leftovers |
| S6 | Missing binaries were silently skipped in the old code | — | Now listed in `report.skipped` and logged |
| S7 | Chatty tool output could fill a pipe buffer and deadlock the run | — | Reader threads drain stdout/stderr (browsershot pattern) |
| S8 | pngquant refuses some PNGs (exit 99, quality below minimum) and the old fail-fast run died there | Real pngquant on the 32x32 gradient PNG fixture, exit 99 | Log-and-continue: optipng still runs; integration test proves it |
| S9 | Safe output replaces a symlinked input with a regular file | Live test with a real symlink | Documented behavior + test pins it; the link target is untouched |
| S10 | `size_after` silently fell back to `size_before` when the file vanished | — | Now measured from the destination file after publishing |

## Unsure behaviors (for the user to verify)

- Avifenc default `cq-level=23`: taken from the current upstream docs
  example and DeepWiki ("default: 23"). An older PHP default I recalled was
  18; I went with the current docs.
- Svgo default options are empty: current upstream main shows no default
  options in its `getCommand` example, and `cleanupIDs` appears nowhere in
  the current docs. SVGO 1 users must pass their own options.
- Pngquant uses `--output=<path>` (current upstream). The older
  `--ext=.png` form produces identical output on the binaries here.
- Pngquant exit 99 on the gradient-PNG fixture depends on the installed
  pngquant version; the tests assert only version-robust properties for
  that case (run succeeds, optipng runs, size does not grow).
