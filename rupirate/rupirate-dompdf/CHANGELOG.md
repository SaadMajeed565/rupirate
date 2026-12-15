# Changelog

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::dompdf::`); direct-install import paths are noted after Installation.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-02

- Initial release.
- `Dompdf` factory (registered as a singleton) + `Document` builder:
  `load_html`, `load_view` (MiniJinja), `set_paper` / `set_paper_by_name`
  (`a4`, `letter`, `legal`, `a5`, `a3`; portrait/landscape),
  `render` to PDF bytes, `save`, `download`, `stream`, `warnings`.
- Rendering via printpdf 0.8's HTML engine — no browser, no Chrome.
- `load_file` on the factory and on `Document`; `output()` as the
  upstream name for `render`; `set_warnings` to drop renderer warnings.
- Fourteen paper sizes: A0, A1, A2, A3, A4, A5, A6, B4, B5, Letter,
  Legal, Executive, Folio, Tabloid.
- Images: base64 data-URI images embedded automatically, `add_image`
  for application-supplied bytes (PNG, JPEG, GIF, WebP, BMP via
  printpdf features). Remote images are never fetched.
- Custom fonts with `add_font` (TTF/OTF bytes by family name),
  per-document `set_default_font`, and `set_font_embedding`.
- PDF metadata with `DocumentMetadata` (`set_metadata`) and PDF/A-3
  marking with `set_pdf_a` (ICC output intent + XMP metadata; not
  validated by a conformance checker).
- HTML size limit: `DOMPDF_MAX_HTML_BYTES` (default 10,000,000),
  overridable per document with `set_max_html_bytes`.
- Security: download/stream filenames are sanitized (quotes, CR/LF,
  control characters dropped); default font names are sanitized
  before CSS injection.
- Docs rewritten to the two-file spec: short README plus full
  DOCUMENTATION.md.
