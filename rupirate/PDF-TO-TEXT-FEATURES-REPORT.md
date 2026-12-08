# rupirate-pdf-to-text: upstream feature gap report

Upstream is `spatie/pdf-to-text` (PHP), a thin wrapper around the
`pdftotext` binary from poppler-utils, as documented at
<https://github.com/spatie/pdf-to-text>. The Rust crate is a pure-Rust
rebuild on lopdf: it parses PDFs in-process and never shells out, so the
upstream features that only exist because there is a CLI to configure are
marked not applicable, with the reason given. Every other upstream feature
is built.

## Already present before this pass

| Upstream feature | Status in rupirate-pdf-to-text 0.1.0 |
| --- | --- |
| Static one-call extraction (`Pdf::getText`) | Already present as `extract_text`. |
| Fluent instance (`setPdf` then `text`) | Already present as `Pdf::from_path` / `Pdf::from_bytes` then `text`. |
| Raw extraction (content-stream order) | Already present: `text` is raw stream-order extraction. |
| Page selection (`-f` / `-l` by page number) | Already present as `text_of_pages` / `text_of_page`; unknown pages are skipped. |
| Encoding (`-enc UTF-8`) | Not applicable: lopdf always decodes to UTF-8 strings. |
| Line endings (`-eol`) | Not applicable: output uses `\n`. |

## Built in this pass

| Upstream feature | Status in rupirate-pdf-to-text 0.1.0 |
| --- | --- |
| Layout mode (`-layout`) | Built. `text_layout`, `text_layout_of_pages`, `text_layout_of_page`, `text_layout_of_page_range` in `src/lib.rs`, walker in `src/layout.rs`. Re-assembles lines from text positions (top to bottom, left to right); column gaps become spaces. Cross-checked against system `pdftotext -layout` on the same fixture: same row and line order; spacing differs (this crate spaces proportionally to the gap, capped at 16 spaces; `pdftotext` inserts a small fixed number). |
| Page range (`-f` / `-l`) | Built as typed helpers. `text_of_page_range(first, last)` and `text_layout_of_page_range(first, last)`: inclusive, clamped to the document, reversed ranges yield `""`. A range of `(1, u32::MAX)` filters the known pages instead of building a huge list. |
| Passwords (`-upw` / `-opw`) | Built. `from_path_with_password`, `from_bytes_with_password`, `extract_text_with_password`, `metadata_from_path_with_password`, `metadata_from_bytes_with_password`. User and owner passwords both work; a password on an unencrypted PDF is ignored. |
| Options passthrough (`setOptions` / `addOptions`) | Not applicable: there is no CLI to pass options to. The typed equivalents are the methods above. |
| Custom binary path | Not applicable, deliberately: there is no binary. This removes the whole argument-injection class the PHP package has to guard with process escaping. |

## Built beyond upstream

| Feature | Status |
| --- | --- |
| Word boxes | Built. `words`, `words_of_pages`, `words_of_page` return `Word` values (page, text, approximate box in PDF points). This is the useful part of `pdftotext -bbox` without its XHTML output format. |
| Metadata without a full load | Built. `metadata_from_path`, `metadata_from_bytes` (+ password forms) use lopdf's metadata-only loader; `metadata` on a loaded `Pdf` reads the same fields from the Info dictionary. Title, author, subject, keywords, creator, producer, dates, page count, version. UTF-16BE titles are decoded. |
| One string per page | Built. `text_per_page` returns one entry per page, in order. |
| Size limits | Built. `from_path_limited`, `from_bytes_limited` return `PdfToTextError::TooLarge { size, limit }`. The path form stats the file first; a file that cannot be statted loads normally and reports `Unreadable`. |
| Encrypted-document errors | Built. `PdfToTextError::Encrypted` (no password) and `WrongPassword` (wrong password). See the completion report for why the `Encrypted` check exists. |
| `pdftotext -bbox` XHTML output | Deliberately not built. The output format is XHTML with word coordinates; this crate returns the same information as typed `Word` values instead. Documented in `DOCUMENTATION.md` Limitations. |

## Deliberately not built

| Gap | Reason |
| --- | --- |
| OCR for scanned pages | Out of scope: no OCR engine is bundled, and the upstream package does not do OCR either (a scanned page yields empty text from `pdftotext` too). Documented in Limitations. |
| Text inside form XObjects (`/Do`) | lopdf's own `extract_text` does not walk form XObjects either, and this crate follows lopdf there. Documented in Limitations. |
| Custom Info dictionary entries in `Metadata` | Only the standard Info fields are exposed; lopdf's `custom` map carries raw `Object` values, which would leak lopdf types into this crate's public API. Documented in Limitations. |
| A default size limit | Deliberate: limits are opt-in per call (`*_limited`), matching upstream, which has none. Documented in Limitations and in the README configuration section. |
| `-bbox` XHTML | See above: `Word` values instead. |

## Workspace overlap: medialibrary

`rupirate-medialibrary` already renders PDF previews with `pdftoppm`
(first page as an image, plus conversions). That is pixels; this crate is
the text layer. The two do not duplicate each other: different outputs,
different dependencies (external binary vs pure Rust), and a caller that
needs both uses both. This is stated in `DOCUMENTATION.md`
Introduction.

## Design decisions made in this pass (mine, not the user's)

- Layout column gaps: spaces = `round(gap / (0.5 * font_size))`, clamped
  to 1..=16. `pdftotext -layout` inserts fewer spaces for the same gap;
  this crate keeps approximate column alignment instead.
- Line grouping tolerance: `max(2.0pt, 0.35 * font size)` around the
  baseline.
- Word boxes: bottom edge a quarter of the font size below the baseline,
  top edge three quarters above it; x positions from a half-em advance
  estimate.
- `T*` with no leading set falls back to the font size, so text still
  lands on a new line instead of overwriting itself.
- Glyph widths are estimated as half the font size; lopdf does not expose
  real glyph widths for extraction.
- Encrypted metadata: lopdf reports a password-less metadata load of an
  encrypted PDF as `Unimplemented` with a message starting "PDF is
  encrypted"; the crate matches that message to return `Encrypted`. The
  match is pinned by a test and will fail loudly if lopdf rewords it.
- No new runtime dependency. `lopdf` is added as a dev-dependency only,
  to build encrypted-PDF fixtures in the tests with lopdf itself.
