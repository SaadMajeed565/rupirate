# rupirate-pdf-to-text — completion report (sweep batch C, 2026-12-15)

## Verdict
Production-ready within stated caveats. Prepared **0.1.6** (patch, additive). Nothing published, pushed, or committed. lopdf stays 0.42 (fixed floor, inherited).

## Before / after API
- Before: `Pdf` loaders (path/bytes, password, byte-limited variants that could not combine), text/layout/words extraction, metadata. No page/text/word caps.
- After: `ReadLimits { max_bytes, max_pages, max_text_bytes, max_words }` + `ReadLimits::untrusted()` preset; `from_bytes_with_limits` / `from_path_with_limits` (limits + password combine); `extract_text_limited`; `metadata_from_path_limited`; `Pdf::limits()`; new `PdfToTextError::LimitExceeded`. Existing loaders keep unlimited defaults for compatibility.

## Hostile-pass fixes (with tests in tests/extract.rs)
- Page cap checked at load; text cap on plain + layout extraction; word cap on word extraction; byte cap before parsing, and path reads capped while streaming (stat-then-read race closed).
- Layout extraction: graphics-state (`q`) nesting capped at 256; hostile font sizes (negative/NaN/enormous) sanitized; non-numeric matrix operands rejected instead of shifting into wrong slots.
- `Pdf` Debug showed the whole lopdf document: now page count + version only.
- Encrypted-without-password still errors (`Encrypted`), never empty text; wrong password distinct.

## Tests
**32 passed, 0 failed** (7 unit + 24 integration + 1 doc-test), `cargo test -p rupirate-pdf-to-text -j 2` in the workspace.

## Overlap recommendation
No overlap with dompdf/pdf (generation vs extraction). Keep.

## Caveats / needs from user
- Own audit, not independent; never run in a real app.
- lopdf decompresses streams internally: the byte limit is the bound that matters for untrusted files; text/word caps bound what the caller receives, checked after extraction. Always set `max_bytes` (or use `ReadLimits::untrusted()`) for uploads.
- Approve ship of 0.1.6.
