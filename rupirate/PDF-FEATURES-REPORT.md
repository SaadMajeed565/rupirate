# rupirate-pdf 0.1.0: features report

Upstream: `spatie/laravel-pdf`, the Rust port (`spatie_pdf`, docs at
spatie.be/docs/laravel-pdf-rust/v1) is the primary target, with the PHP
package (`spatie/laravel-pdf` v2) as the secondary reference. Both are thin
fluent wrappers over a rendering driver; the Rust port's default driver is
Browsershot (headless Chrome). This crate mirrors that shape: it wraps
`rupirate-browsershot` 0.1.0 instead of driving Chrome itself.

## What the crate had before this pass

HTML/URL sources, named paper sizes (A3, A4, A5, Legal, Letter, Tabloid),
`landscape(bool)`, margins in millimetres, header/footer HTML, scale,
timeout, Chrome path, `bytes()` / `save()`, the `pdf:make` command, and
`unsupported_options()` listing what the plain Chrome CLI cannot express.
It drove Chrome itself with `tokio::process`, with no URL guard, no
stderr draining while the child ran, and temp files named from a
wall-clock timestamp plus a counter.

## Gaps found, and what happens to each

### Built in this pass

- `view(name, data)` renders a MiniJinja view to HTML, then to PDF.
  Header and footer views too: `header_view(name, data)` and
  `footer_view(name, data)`.
- `Format` enum and `format(Format)`: A0, A1, A2, A3, A4, A5, A6, Letter,
  Legal, Tabloid, Ledger. The old string `paper_size("A4")` stays.
- `Orientation` enum and `orientation(Orientation)`; `landscape(bool)`
  stays as the short form.
- Custom paper size `custom_paper_size(width, height, Unit)`. Upstream
  calls this `paper_size(w, h, unit)`; this crate already uses
  `paper_size(&str)` for named sizes, so the custom-size method has its
  own name. Documented in DOCUMENTATION.md.
- `Unit` enum (Millimeter, Centimeter, Inch, Pixel, Point) and
  `margins_unit(top, right, bottom, left, Unit)`; `margins(Margins)` in
  millimetres stays.
- `name(filename)`, `download()` (returns `laravel::http::Download`),
  `inline()` (returns `laravel::http::Response` with an inline
  disposition), `base64()` (base64-encoded PDF bytes).
- `disk(name)`: `save()` writes through `laravel::storage::disk()` when
  a disk is set, plain filesystem otherwise.
- `when(condition, f)` / `unless(condition, f)` conditional formatting.
- `inlined_image(bytes, mime)` free function: a data URI for images in
  headers, footers, and views.
- `meta(PdfMetadata)`: title, author, subject, keywords, creator,
  creation date. Applied after the render by appending a PDF incremental
  update with a new Info dictionary. No PDF library is used; the writer
  is in `src/meta.rs` and is verified against `pdfinfo` in tests.
- Paper size, orientation, margins, and header/footer are now actually
  applied for HTML and view sources: the crate injects an `@page` rule
  and repeating fixed-position header/footer divs into the HTML before
  handing it to Browsershot (`src/page_css.rs`). Chrome's print pipeline
  honors `@page` size and margins and repeats fixed elements on every
  page. For URL sources these options still cannot be applied (the crate
  cannot rewrite a remote page), and `unsupported_options()` now says so
  per source instead of for every render.
- Browsershot option passthroughs: `user_agent()`, `proxy_server()`,
  `block_domains()`, `no_sandbox(bool)`, `allow_private_network(bool)`,
  `allow_file_urls(bool)`.
- Chrome binary auto-resolution: an empty configured path (the new
  default) resolves through `rupirate-browsershot` (env var, `PATH`
  search, well-known paths). An explicit `PDF_CHROME_PATH` or
  `chrome_path()` still wins.
- Validation before spawning: scale must be finite and 0.1 to 2.0,
  margins must be finite and not negative, page ranges must parse,
  download names must not contain separators or control characters.
- `pdf:make` gains `--format`, `--disk`, `--view` with `--data` JSON,
  and `--allow-private-network`.

### Deliberately not built (documented in Limitations, not faked)

- `page_ranges()`: recorded on the builder and validated, but the Chrome
  CLI has no page-range flag. Selecting pages needs the DevTools
  protocol or a PDF page extractor. Listed by `unsupported_options()`.
- `tagged()` and `document_outline()`: CDP `Page.printToPDF` flags
  (`generateTaggedPDF`, `generateDocumentOutline`). The CLI cannot
  express them. Recorded on the builder, listed by
  `unsupported_options()`.
- Scale for URL sources: `scale()` is recorded and validated, but the
  CLI has no scale flag and CSS injection only works on HTML the crate
  owns. Listed by `unsupported_options()`.
- Drivers other than Chrome (Cloudflare, Gotenberg, WeasyPrint, DOMPDF):
  out of scope. This crate is the Chrome driver, the same as upstream's
  default. `rupirate-dompdf` is a separate crate.
- `Pdf::fake()` and response assertions: no fake driver is implemented.
  Tests can point `PDF_CHROME_PATH` at a stub script instead; see
  DOCUMENTATION.md.
- `prefer_css_page_size()`: not a method because it is already the
  behavior. The injected `@page` rule is placed first in `<head>`, so
  author CSS in the source wins over builder options.

### Security fixes (proven by tests, not just reviewed)

- SSRF via navigation target (was: any URL went straight to Chrome,
  including `http://169.254.169.254/` and `file:///etc/passwd`). Now
  delegated to `rupirate-browsershot` guards: WHATWG IPv4 parsing,
  IPv4-mapped IPv6, percent-encoded and control-character hosts, and
  embedded private URLs in HTML are blocked unless
  `allow_private_network(true)` is set; `file:` URLs and references in
  HTML are blocked unless `allow_file_urls(true)` is set.
- Pipe deadlock on verbose Chrome output (was: stderr read only after
  the child exited, so a child filling the 64 KiB pipe blocked until the
  timeout). Browsershot drains both pipes on reader threads while the
  child runs.
- Temp-file symlink attack (was: temp HTML/PDF paths built from a
  wall-clock timestamp plus a counter starting at 0, written with a
  plain truncating write). Rendering now goes through Browsershot, which
  names temp outputs from the process id plus a counter, and the HTML
  source travels as a data URL instead of a temp file.
- Unvalidated numeric options (was: `scale(NaN)` and negative margins
  were accepted and passed on silently). Now validated before spawning.
- Timeout of 0 reported as "timed out after 0s" while the real budget
  was 1s. The budget is clamped to at least 1s and the error reports
  the clamped value.

## Design decisions (mine, not the user's)

- Delegate to `rupirate-browsershot` 0.1.0 (live on crates.io) instead of
  re-implementing Chrome driving. Upstream `spatie/laravel-pdf` is a
  thin wrapper over Browsershot; this crate now has the same shape, and
  the SSRF guards, pipe draining, binary resolution, and output
  verification come from one maintained place instead of two copies.
- `--no-sandbox` stays on by default (`PDF_NO_SANDBOX`, default true),
  preserving the old behavior for containers that run as root. Turn it
  off with `no_sandbox(false)` when the sandbox is available. Rendering
  untrusted HTML with the sandbox off is a documented risk.
- `--disable-dev-shm-usage` is always passed, for containers with a
  small `/dev/shm`.
- `save()` renders to bytes first and then writes, instead of letting
  Chrome write the file directly. One code path serves plain files and
  storage disks, and metadata patching happens before the write either
  way.
- The injected `@page` rule goes first in `<head>` so author CSS wins.
  Header and footer HTML are wrapped in fixed-position divs in the same
  document, so unlike upstream's CDP templates they inherit the page's
  fonts and CSS. `PAGE_NUMBER` and `TOTAL_PAGES` are not substituted:
  Chrome's print pipeline has no CSS page counter, so they appear
  literally. Documented.
- `PdfError` gains variants for the new validations and for Browsershot
  errors (`UnsafeTarget`, `InvalidScale`, `InvalidMargins`,
  `InvalidPageRanges`, `InvalidName`, `ViewRender`, `Storage`,
  `Metadata`, `InvalidArgument`). `command_args()` is removed: the
  command line now belongs to Browsershot. The crate is unpublished, so
  nothing shipped breaks.
- `PdfConfig.chrome_path` defaults to empty (auto-resolve) instead of
  the literal string `chromium`. `PdfRenderer::chrome_path()` returns
  the resolved binary path.
- View data is stored as `serde_json::Value`. `view()` accepts any
  `Serialize` value and converts it once, so `json!({...})` and structs
  both work.
- Metadata is patched with an incremental update, not a rewrite, so the
  original PDF bytes are preserved and the patch is append-only.
  Creation dates must be raw PDF date strings starting with `D:`.

## New dependencies (justified)

- `rupirate-browsershot = "0.1"` (with a path override for workspace
  development): the Chrome driver this crate wraps, already published.
  It replaces ~200 lines of hand-rolled process code with the guarded,
  stub-tested driver, and it is the upstream architecture.
- `serde_json = "1"`: view data. Already in the workspace lockfile via
  `laravel-rust`; no new transitive crates.
- `base64 = "0.22"`: `base64()` output and `inlined_image()` data URIs.
  Same crate and version `rupirate-browsershot` and
  `rupirate-medialibrary` already use.

## Unsure behaviors (for the user to verify)

- `@page { size: ...; margin: ... }` and repeating fixed-position
  header/footer divs apply the way DOCUMENTATION.md describes. The
  injection is unit tested and the end-to-end path is stub-Chrome
  tested, but no runnable Chrome exists on this VM, so the real Chrome
  print pipeline has not confirmed it.
- `scale()` via CSS is not attempted: no verified CLI mechanism exists.
- The metadata incremental update is verified against `pdfinfo` on
  hand-built minimal PDFs, not on real Chrome output. Chrome's Skia
  writer uses classic xref tables, which is what the patcher expects,
  but that has not been confirmed against a real Chrome PDF here.
- `view()` rendering inside a console command (`pdf:make --view`) works
  only when the application context exists; the framework panics
  outside it, and this crate returns a clean `ViewRender` error when no
  context is present.
- `disk()` writes through the app's configured storage disks; the
  `local` disk layout in a consuming app is the app's own config.
