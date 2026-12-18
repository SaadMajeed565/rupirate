# rupirate-dompdf — completion report (sweep batch C, 2026-12-15)

## Verdict
Production-ready within stated caveats. Prepared **0.2.2** (rides the dependency worker's prepared bump; no breaking changes). Nothing published, pushed, or committed.

## Before / after API
- Before: `Dompdf` factory + `Document` builder (load_html/view/file, set_paper/by_name, metadata, PDF/A, images, fonts, render/save/download/stream). No margins, custom size, header/footer, or page numbers despite printpdf supporting them; docs listed that as a limitation.
- After: `set_paper_custom_mm`, `set_margins_mm`, `set_header_text`, `set_footer_text`, `set_page_numbers`, `set_skip_first_page_header_footer`, `Orientation::try_from_name`. All additive.

## Hostile-pass fixes (with tests in tests/package.rs)
- `load_file` read the whole file before the size limit applied: now capped while streaming.
- Deeply nested HTML (stack-overflow risk in the layout engine) rejected over 512 levels; registered images/fonts capped (256/64 count, 64 MiB total).
- `set_paper_by_name` silently reset orientation to portrait for unknown names, contradicting its docs: unknown names now keep current values.
- Download/stream filenames: path separators dropped, non-ASCII names use RFC 5987 `filename*` so the header stays valid.
- Default-font style injection now finds `<head ...>` in any case with attributes (was exact `<head>` only, else prepended before the doctype); data-URI `;base64,` matching case-insensitive; HTML title extraction matches the exact `<title>` tag and decodes entities in one pass (no `&amp;lt;` double-decode).
- Custom paper/margins validated (finite, positive, at most 5,080 mm, margins fit the page).

## Tests
**42 passed, 0 failed** (14 unit + 28 integration), `cargo test -p rupirate-dompdf -j 2` in the workspace. The logo.png binary fixture is used by image tests and is known missing from GitHub (handled separately).

## Overlap recommendation (dompdf vs pdf)
Keep both: **dompdf** renders with no browser (printpdf) — deployable anywhere, approximate CSS, no JS, remote resources never fetched; **pdf** drives headless Chrome — browser-exact, JS, URL sources, but needs a Chrome binary and sandbox care. They serve different deployment constraints, matching upstream (barryvdh/dompdf vs Spatie PDF). Recommendation only.

## Caveats / needs from user
- Own audit, not independent; never run in a real app; PDF/A marking not validator-checked (already documented).
- Local-file references inside HTML (`<img src="/path">`, CSS `url(file:)`) were not proven live either way; only registered/data-URI images are handed to the renderer, and remote fetch is absent, but printpdf/azul local resolution was not exercised with a crafted file. Treat untrusted HTML as untrusted.
- Approve ship of prepared 0.2.2.
