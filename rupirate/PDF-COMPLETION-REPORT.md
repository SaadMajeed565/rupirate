# rupirate-pdf — completion report (sweep batch C, 2026-12-15)

## Verdict
Production-ready within stated caveats. Prepared **0.2.2** (patch; state inherited was 0.2.1, no dependency bump needed — browsershot 0.1 pin unchanged). Nothing published, pushed, or committed.

## Before / after API
- Before: `PdfRenderer` + fluent `Pdf` builder, `Format`/`Orientation`/`Unit`/`Margins`, `PdfMetadata` plain struct, `pdf:make` command. No HTML size cap.
- After: `PDF_MAX_HTML_BYTES` config (default 10,000,000) + `Pdf::max_html_bytes`; `Format::dimensions_mm`; `PdfMetadata` builder methods matching dompdf's shape. `PdfConfig` gains a field (struct-literal construction is the only breakage risk; config normally comes from the Section/env). SSRF/file-url guards remain delegated to rupirate-browsershot and default-deny.

## Hostile-pass fixes (with tests in tests/hardening.rs + existing suites)
- HTML size cap; custom paper capped at 5,080 mm; margins must fit inside the page; timeout/virtual-time/page-range bounds; download names reject dot-only/quoted names.
- Print-CSS injection: paper size was interpolated raw into a `<style>` element (CSS/style breakout via a hostile size string through the public `page_css` module): only known size names pass now. Tag search was recursive (stack overflow on `<headx` near-miss spam) and broke on `>` inside attribute values: iterative + quote-aware now.
- `Pdf` Debug leaked source HTML and proxy URL credentials: redacted manual Debug.
- View/header/footer data that failed to serialize silently became `null`: now a render-time `ViewRender` error.
- Paper names case-insensitive everywhere (`paper_size("a4")`, `PDF_PAPER_SIZE=a4` previously failed validation while `Format::from_name` accepted them).
- Metadata patcher: field-length and `/Size` bounds (overflow/plausibility), PDF date range validation, trailer `/ID` preserved, control characters octal-escaped, exact dictionary-key matching (`/SizeX` no longer matches `/Size`), `startxref` scan limited to the file tail.
- `pdf:make` rejects conflicting flags instead of silently picking one. `resources/` added to crate `include` (views were not shipping).

## Tests
**65 passed, 0 failed** (27 unit + 4 hardening + 3 meta + 8 package + 23 stub-Chrome), `cargo test -p rupirate-pdf -j 2` in the workspace (stub-Chrome suite; no live Chrome render — see caveats).

## Overlap recommendation
Keep both dompdf and pdf; see DOMPDF-COMPLETION-REPORT.md. Recommendation only.

## Caveats / needs from user
- Own audit, not independent; never run in a real app.
- No runnable headless Chrome on this machine (inherited caveat): live rendering unproven here; stub-Chrome end-to-end + unit tests only. URL-source options that the Chrome CLI cannot apply remain recorded-but-unsupported, surfaced via `unsupported_options()`.
- `no_sandbox` still defaults true for container use; documented risk with untrusted HTML.
- Approve ship of 0.2.2.
