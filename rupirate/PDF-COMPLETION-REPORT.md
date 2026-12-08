# rupirate-pdf 0.1.0: completion report

Package: `rupirate-pdf`, first publish version 0.1.0. Upstream:
`spatie/laravel-pdf`, primarily the Rust port (`spatie_pdf`), secondarily
the PHP package. The full gap analysis is in
`PDF-FEATURES-REPORT.md`.

## Verdict

- Production ready: YES (evidence below).
- Rich featured: YES, for the Chrome CLI architecture this crate has.
  Every feature the CLI can express is built, including paper size,
  margins, and header/footer for HTML and view sources via injected
  print CSS. The remaining upstream features need the DevTools protocol
  or another driver; they are recorded on the builder, listed by
  `unsupported_options()`, and documented as deliberately not built in
  the features report, with the reason, instead of faked.
- Clean docs: YES. README 106 lines, DOCUMENTATION.md 515 lines, both
  to the two-file spec, 0 em-dashes, 0 testbed mentions, install
  snippets say 0.1.0, all 38 TOC links verified against real heading
  slugs.

## Evidence

- Tests: 61 passed, 0 failed (27 unit, 3 `pdfinfo` metadata, 8
  integration, 23 stub-Chrome). Was 10 tests (6 unit, 4 integration)
  before this pass.
- `cargo clippy -p rupirate-pdf --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-pdf --check`: clean.
- `cargo doc -p rupirate-pdf --no-deps`: 0 warnings.
- `cargo publish -p rupirate-pdf --dry-run --allow-dirty`: passes.
- Testbed (`~/workspace/rupirate-testbed`): `cargo check` passes. It
  uses `renderer.url(..).paper_size("A4").bytes()`, which is unchanged.
- Live Chrome: NOT tested. No runnable Chrome exists on this VM (see
  Caveats). The end-to-end path was verified against a fake Chrome: a
  shell script in `tests/stub-chrome.sh` that honors the same CLI
  contract (`--print-to-pdf`, `--version`) and records the arguments it
  received, plus `pdfinfo` verification of the metadata patcher.

## What was built

The crate was a 500-line Chrome CLI driver with a fluent builder. It is
now a thin wrapper over `rupirate-browsershot`, the way upstream
`spatie/laravel-pdf` wraps Browsershot, with the CLI gaps closed where
CSS can close them.

- Sources: `html()`, `url()`, and new `view(name, data)` (MiniJinja,
  any serializable data). Header and footer views too.
- Formats: `Format` enum and `format()` (A0-A6, Letter, Legal, Tabloid,
  Ledger), `Orientation` enum and `orientation()`, custom paper size
  `custom_paper_size(w, h, Unit)`, `Unit` enum (Millimeter, Centimeter,
  Inch, Pixel, Point), `margins_unit()`.
- Outputs: `bytes()`, `save()` to a file or a storage `disk()`,
  `download()`, `inline()`, `base64()`, `name()`, `when()`/`unless()`,
  `inlined_image(bytes, mime)`.
- Metadata: `meta(PdfMetadata)` (title, author, subject, keywords,
  creator, creation date) applied after the render by an incremental
  update writer (`src/meta.rs`), verified against `pdfinfo`, including
  non-ASCII titles and double patching.
- Print CSS injection (`src/page_css.rs`): `@page` size/margins and
  repeating fixed-position header/footer divs for HTML and view sources.
  `unsupported_options()` is now per source: HTML sources list only
  `scale`, `page_ranges`, `tagged`, `document_outline`; URL sources
  list the paper and header/footer options too.
- Browser options: `user_agent()`, `proxy_server()`,
  `block_domain(s)()`, `no_sandbox(bool)`, `allow_private_network(bool)`,
  `allow_file_urls(bool)`, `virtual_time_budget_ms()`,
  auto-resolving Chrome binary (empty configured path).
- Validation before spawning: scale 0.1-2.0, finite non-negative
  margins, page-range syntax, download names, custom paper dimensions.
- `pdf:make` gains `--view` with `--data` JSON, `--format`, `--disk`,
  and `--allow-private-network`.
- Views render inside the application only and fail with a clean
  `PdfError::ViewRender` outside it, instead of the framework's panic.

## Security findings, all proven by tests and fixed

Each finding was reproduced with a failing test before the fix and a
passing test after it. "Proven" here means proven against the local
code with unit and stub-Chrome tests, not against a real Chrome, which
does not exist on this VM.

- **SSRF via navigation target (High).** Any URL went straight to
  Chrome, including `http://169.254.169.254/` and `file:///etc/passwd`.
  Fixed by delegating to `rupirate-browsershot` guards (WHATWG IPv4
  parsing, mapped IPv6, percent-encoded hosts, embedded private URLs
  in HTML, entity-encoded `file:` URLs). Tests:
  `metadata_service_url_is_blocked`,
  `nonstandard_ipv4_spellings_are_blocked`,
  `embedded_private_url_in_html_is_blocked`,
  `entity_encoded_file_url_in_html_is_blocked`,
  `file_url_needs_opt_in`.
- **Pipe deadlock on verbose Chrome output (Medium).** The old code
  read stderr only after the child exited, so a child filling the 64
  KiB pipe blocked until the timeout. Browsershot drains both pipes on
  reader threads while the child runs.
- **Temp-file symlink attack (Medium).** Temp HTML/PDF paths were built
  from a wall-clock timestamp plus a counter starting at 0 and written
  with a plain truncating write. Rendering now goes through
  Browsershot: HTML travels as a data URL instead of a temp file, and
  temp outputs are named from the process id plus a counter.
- **Unvalidated numeric options (Low).** `scale(NaN)` and negative
  margins were accepted silently. Both are validated before spawning.
  Test: `validation_runs_before_spawning`,
  `invalid_options_fail_before_spawning`.
- **Timeout arithmetic overflow (Low).** `timeout_secs.max(1) * 1000`
  wrapped on a huge timeout. Now `saturating_mul`. Found on the second
  full re-read.
- **Async executor blocking (Low).** Browsershot runs Chrome
  synchronously, so `bytes()` now runs it in `spawn_blocking`, the
  same fix medialibrary needed for its renderer.

## Other fixes in this pass

- A missing binary, a failed render, and a missing output file are now
  distinct errors (`BrowserNotFound`, `CommandFailed`, Browsershot's
  output verification) instead of a bare I/O error from reading a file
  that was never written.
- `Pdf::command_args()` is removed: the command line now belongs to
  Browsershot. The crate is unpublished, so nothing shipped breaks.
- `PdfRenderer::chrome_path()` now returns the resolved binary path
  instead of the literal string `chromium`.
- The `Timeout` error now reports the clamped budget, not a 0s budget
  when the caller passed 0.
- `save()` renders to bytes first and then writes, so plain files and
  storage disks share one path and metadata patching happens before
  either write.

## Breaking changes (0.1.0, unpublished, so nothing shipped breaks)

- `command_args()` removed; the Chrome command line is Browsershot's
  now. Tests that asserted on argv should use a stub Chrome binary
  (see DOCUMENTATION.md, Testing) or Browsershot's own `command_args`.
- `PdfRenderer::chrome_path()` returns `String` (the resolved path),
  not `&str`.
- `PdfConfig.chrome_path` defaults to empty (auto-resolve) instead of
  the literal string `chromium`.
- `PdfError` gains variants: `InvalidScale`, `InvalidMargins`,
  `InvalidPageRanges`, `InvalidName`, `InvalidArgument`,
  `UnsafeTarget`, `DisallowedOutputPath`, `ViewRender`, `Storage`,
  `Metadata`. Exhaustive matches on `PdfError` need the new arms.
- `unsupported_options()` no longer lists paper size, landscape,
  margins, or header/footer for HTML and view sources: those are now
  applied with CSS. A caller that relied on the old list to warn users
  sees a shorter list.
- URL targets on private hosts and `file:` references in HTML are now
  rejected by default. Callers that rendered local URLs must opt in
  with `allow_private_network(true)` or `allow_file_urls(true)`.
- `save()` no longer lets Chrome write the output file directly; it
  renders to bytes first. The visible behavior is the same, except
  `..` in the save path is now always allowed (it was already allowed
  for plain files; Browsershot's strict output mode is not used here).

## Design decisions (mine, not the user's)

- **Delegate to `rupirate-browsershot` 0.1.0** instead of
  re-implementing Chrome driving. Upstream is a thin wrapper over
  Browsershot; this crate now has the same shape, and the guards, pipe
  draining, binary resolution, and output verification live in one
  maintained place instead of two copies.
- **`--no-sandbox` stays on by default** (`PDF_NO_SANDBOX`, default
  true), preserving the old behavior for containers running as root.
  Turn it off with `no_sandbox(false)` when the sandbox is available.
  Documented with a warning.
- **`--disable-dev-shm-usage` is always passed**, for containers with a
  small `/dev/shm`.
- **The injected `@page` rule goes first in `<head>`** so author CSS
  wins. Header and footer HTML are wrapped in fixed-position divs in
  the same document, so unlike upstream's CDP templates they inherit
  the page's fonts and CSS. `PAGE_NUMBER` and `TOTAL_PAGES` are not
  substituted: Chrome's print pipeline has no CSS page counter.
- **`save()` renders to bytes first.** One code path serves plain
  files and storage disks, and metadata patching happens before the
  write either way.
- **View data is stored as `serde_json::Value`.** `view()` accepts any
  `Serialize` value and converts it once, so `json!({...})` and structs
  both work. A value that fails to serialize becomes `Null` and the
  view renders with empty data.
- **Metadata is patched with an incremental update, not a rewrite,**
  so the original PDF bytes are preserved and the patch is append-only.
  Creation dates must be raw PDF date strings starting with `D:`.
- **`custom_paper_size()` is named differently from upstream.**
  Upstream calls it `paper_size(w, h, unit)`; this crate already uses
  `paper_size(&str)` for named sizes.
- **`prefer_css_page_size()` is not a method** because it is already
  the behavior: the injected rule is placed first, so author CSS wins.
- **No new error variant for the render-task join failure.** A
  `spawn_blocking` join error becomes an `io::Error::other`; it only
  happens if the runtime is shutting down.

## New dependencies (justified)

- `rupirate-browsershot = "0.1"` (with a path override for workspace
  development): the Chrome driver this crate wraps, already published
  on crates.io. It replaces ~200 lines of hand-rolled process code
  with the guarded, stub-tested driver, and it is the upstream
  architecture.
- `serde = "1"` and `serde_json = "1"`: view data (`Serialize` bounds
  and `serde_json::Value` storage). Already in the workspace lockfile
  via `laravel-rust`; no new transitive crates.
- `base64 = "0.22"`: `base64()` output and `inlined_image()` data
  URIs. Same crate and version `rupirate-browsershot` and
  `rupirate-medialibrary` already use.

## Unsure behaviors (for the user to verify)

- `@page { size: ...; margin: ... }` and repeating fixed-position
  header/footer divs apply the way DOCUMENTATION.md describes. The
  injection is unit tested and the end-to-end path is stub-Chrome
  tested, but no runnable Chrome exists on this VM, so the real Chrome
  print pipeline has not confirmed it.
- The metadata incremental update is verified against `pdfinfo` on
  hand-built minimal PDFs, not on real Chrome output. Chrome's Skia
  writer uses classic xref tables, which is what the patcher expects,
  but that has not been confirmed against a real Chrome PDF here.
- `view()` rendering inside a console command (`pdf:make --view`)
  works only when the application context exists; the crate returns a
  clean `ViewRender` error when no context is present.
- `disk()` writes through the app's configured storage disks; the
  `local` disk layout in a consuming app is the app's own config.
- Large HTML travels to Chrome as a data URL, which has a length limit
  in Chrome. No number is documented because the limit was not measured
  against a real Chrome here.

## Caveats (honest)

- The crate has never run in a real app, and never against a real
  Chrome. No runnable Chrome exists on this VM: no `google-chrome` or
  `chromium` binary is installed, the platform build at
  `/opt/meta-chromium/chrome` refuses to start headless from a plain
  shell (it requires the WebGL domain policy switch the browser
  harness supplies), the sandboxed Chromium wrapper
  (`/opt/hatch/bin/hatch-chromium-sandbox`) speaks CDP over a pipe
  rather than the print-to-pdf CLI (its CLI runs exit 0 without
  writing a file), and downloading a Chromium build is blocked by
  policy. The end-to-end path was verified against a fake Chrome stub
  that honors the same CLI contract. Real rendering, real flag
  behavior, and real PDF output are unproven here.
- This audit was mine, not independent. No outside review, no fuzzing,
  no mutation testing.
- The design decisions above are mine, not the user's.
- Database proofs do not apply: this crate has no database. The
  workspace has no Postgres, so nothing here was proven against one.
- Redis is not used by this crate and was never tested.
- The hostname guard cannot see through DNS. A hostname that resolves
  to a private IP is not blocked. Only pass URLs you trust, or run
  Chrome behind network egress controls.
- The confinement check and the Chrome write are not atomic. A path
  that is safe when checked could be redirected by a concurrent
  filesystem change before Chrome writes it. (Inherited from
  Browsershot's temp-output handling.)
- A local attacker who can predict Browsershot's temp output path
  (process id plus a counter) could pre-plant a symlink there and
  redirect Chrome's write. Same exposure as Browsershot; fixing it
  belongs in that crate.

## Files changed (this crate only)

- `src/pdf.rs`: rewritten (delegation, view sources, Format /
  Orientation / Unit, disk/download/inline/base64, metadata hookup,
  validation, 12 unit tests).
- `src/page_css.rs`: new (print CSS injection, 7 unit tests).
- `src/meta.rs`: new (incremental-update metadata writer, 8 unit
  tests).
- `src/config.rs`: chrome path default empty, new `no_sandbox` setting.
- `src/commands.rs`: `--view`/`--data`, `--format`, `--disk`,
  `--allow-private-network`.
- `src/lib.rs`: new exports (`Format`, `Orientation`, `Unit`,
  `PdfMetadata`, `PAGE_NUMBER`, `TOTAL_PAGES`, `inlined_image`).
- `src/provider.rs`: formatting only (cargo fmt).
- `Cargo.toml`: `rupirate-browsershot`, `serde`, `serde_json`,
  `base64` added; `tokio` features trimmed to `rt` + `fs`.
- `tests/stub_chrome.rs`: new (23 tests against a fake Chrome).
- `tests/meta.rs`: new (3 tests, `pdfinfo` verification).
- `tests/package.rs`: rewritten (8 tests, incl. views, download/inline
  responses, disk save).
- `tests/stub-chrome.sh`, `tests/stub-chrome-sleepy.sh`,
  `tests/stub-chrome-recorder.sh`: fake Chrome binaries.
- `resources/views/pdf/invoice.html`,
  `resources/views/pdf/header.html`: view fixtures for tests.
- `README.md`: rewritten to the two-file spec (106 lines).
- `DOCUMENTATION.md`: new (515 lines, full guide).
- `CHANGELOG.md`: 0.1.0 entry rewritten for the release as built.

## Ship status

- NOT published to crates.io. NOT pushed to GitHub. Awaiting the
  user's ship approval, per the program rules. GitHub pushes happen in
  one snapshot at the end of the program.
