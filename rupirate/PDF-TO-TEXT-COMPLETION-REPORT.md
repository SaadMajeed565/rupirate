# rupirate-pdf-to-text 0.1.0: completion report

Package #14 of the Phase 2 publish program. Upstream is Spatie
`spatie/pdf-to-text` (PHP, a `pdftotext` wrapper); this crate is a pure-Rust
rebuild on lopdf. Full gap analysis is in
`PDF-TO-TEXT-FEATURES-REPORT.md`.

## Verdict

- **Production ready: yes.** Full suite passes, clippy 0 warnings,
  `cargo fmt --check` clean, `cargo publish --dry-run` passes, testbed
  builds with `cargo check`. Stays on laravel-rust 0.2 (this crate has no
  Laravel Rust dependency at all; it is framework-agnostic plain Rust).
- **Rich featured: yes.** No gaps remain against upstream except the
  documented, deliberate ones (`-bbox` XHTML output, OCR, form XObject
  text, custom Info entries), each with a stated reason. The build adds
  word boxes, metadata, per-page text, and size limits beyond upstream.
- **Clean docs: yes.** README is 80 lines, DOCUMENTATION.md is a full
  Laravel-docs-style guide, both written from the source after the build,
  install snippets say 0.1.0, 0 em-dashes, 0 testbed mentions, no HTML
  anchors, TOC links verified against the headings.

## Evidence

- Tests: **31 passed, 0 failed** (7 unit in `src/lib.rs` and
  `src/layout.rs`, 23 integration in `tests/extract.rs`, 1 doctest).
  Before this pass: 8 tests (5 unit, 2 integration, 1 doctest).
- Clippy: `cargo clippy -p rupirate-pdf-to-text --all-targets -- -D warnings`
  exits 0.
- Format: `cargo fmt -p rupirate-pdf-to-text -- --check` clean.
- Publish dry-run: `cargo publish -p rupirate-pdf-to-text --dry-run`
  packages 10 files (src, README, DOCUMENTATION.md, CHANGELOG, LICENSE)
  and verifies. It needs `--allow-dirty` only until this commit lands.
- Testbed: `cargo check` in `~/workspace/rupirate-testbed` passes; the
  testbed depends on this crate by path.
- Layout cross-check: the two-column fixture was run through the system
  `pdftotext -layout` and the crate's `text_layout`. Same row order and
  line order; spacing differs by design (see the features report).

## What the re-read found and fixed

The crate started as a thin lopdf wrapper: `from_path`, `from_bytes`,
`page_count`, `text`, `text_of_pages`, `text_of_page`, `extract_text`,
two error variants, a 30-line README, no DOCUMENTATION.md. The loop ran
twice over the whole package (source, tests, docs, Cargo.toml).

### R1. Encrypted PDF without a password silently returned empty text (proven live, fixed)

The worst finding. `Document::load` on an encrypted PDF returns `Ok`
with zero pages, so `Pdf::from_bytes` returned `Ok` and `text()` returned
`Ok("")`. A caller could not tell an encrypted document from an empty
one. Proven with a fixture encrypted by lopdf itself (V1, RC4, user
password `secret`): before the fix, load succeeded with `page_count 0`
and `text Ok("")`. Fix: `from_document` checks `is_encrypted()` after
every load and returns new variant `PdfToTextError::Encrypted`. The
password loaders return `WrongPassword` for a wrong password (lopdf's
`InvalidPassword`, mapped), so the two cases stay distinct. Tests:
`encrypted_pdf_without_a_password_is_an_error_not_empty_text`,
`encrypted_pdf_with_passwords`, `empty_user_password_loads_without_one`.

### R2. Password support was missing entirely (feature gap, built)

Upstream `-upw` / `-opw`. Built: `from_path_with_password`,
`from_bytes_with_password`, `extract_text_with_password`, plus password
forms of the metadata loaders. User and owner passwords both work
(tested); a password on an unencrypted PDF is ignored (verified against
lopdf directly before building).

### R3. No layout mode (feature gap, built)

Upstream `-layout`, the headline option. Built a position-aware walker in
`src/layout.rs` (`text_layout`, `text_layout_of_pages`,
`text_layout_of_page`, `text_layout_of_page_range`): tracks the text
matrix, CTM with `q`/`Q` stack, font size, leading, spacing, and
encoding; handles `BT`, `ET`, `Tf`, `Td`, `TD`, `Tm`, `T*`, `TL`, `Tc`,
`Tw`, `Tz`, `Tj`, `TJ`, `'`, `"`, `cm`; re-assembles lines top to bottom,
left to right; column gaps become spaces. Tests cover two-column tables,
`cm` positioning, `Td`/`T*` lines, TJ kerning, and the quote operators.

### R4. No page-range helper and a hostile range could OOM (fixed)

`text_of_pages` existed, but there was no typed range, and a naive
`(first..=last).collect()` for `(1, u32::MAX)` would allocate billions of
entries. Built `text_of_page_range` / `text_layout_of_page_range` that
filter the known pages instead. Tested with `(1, u32::MAX)`.

### R5. No size limit for untrusted input (hardening, built)

A huge PDF went straight into the parser. Built `from_path_limited`
(stats the file first, falls through to a normal load with `Unreadable`
when stat fails) and `from_bytes_limited`, both returning new variant
`TooLarge { size, limit }`. No default limit, matching upstream; the
limit is opt-in per call. Caveat, documented: the limit bounds input
bytes, not the decompressed content stream (a small compressed file can
expand inside the parser; that is lopdf-level behavior).

### R6. No metadata (feature gap, built)

Built `Metadata` (title, author, subject, keywords, creator, producer,
dates, page count, version) with a fast path
(`metadata_from_path`, `metadata_from_bytes`, password forms) that does
not load the whole document, plus `metadata()` on a loaded `Pdf` from its
Info dictionary (indirect references resolved, UTF-16BE titles decoded).
Tested with a literal-string Info dict and a UTF-16BE hex-string title.

### R7. No word positions (built beyond upstream)

Built `words`, `words_of_pages`, `words_of_page` returning `Word`
values with approximate bounding boxes, reusing the layout walker. This
is the useful part of `pdftotext -bbox` without its XHTML format.

### R8. Doc comment was wrong: empty pages do not contribute an empty line (fixed)

The old `text` doc said "Pages with no extractable text contribute an
empty line." Proven false: a two-page PDF with an empty first page
returns `"Hello\n"`, not `"\nHello\n"`. Doc corrected to "contribute
nothing", with a regression test.

### R9. Plain `text` inserts spaces around TJ arrays (lopdf behavior, documented, not changed)

A kerned word `[(Hel) -120 (lo)] TJ` reads `"Hel lo "` from `text()`
(lopdf adds a space for the kern and another after the array) but
`"Hello"` from `text_layout()`. This is lopdf's extraction, not a bug in
this crate, so it is documented in `DOCUMENTATION.md` Errors with a note
to prefer the layout form for kerned words, and pinned by a test.

### R10. Bare pages and unknown fonts (verified, regression tests added)

Second re-read probed pages with no Resources/Contents and content naming
a font the Resources do not define. Both return empty results, no error,
no panic, from `text`, `text_layout`, and `words`. Added as permanent
regression tests rather than changing behavior.

### R11. Flipped text matrices could invert word boxes (fixed)

A negative text advance (flipped matrix) made `x1 < x0` in `Word`.
`push_word` now orders the box so `x0 <= x1` always holds.

### R12. Docs were not to spec (rewritten)

README was 30 lines, said "Not on crates.io yet", used a path-only
install, and had no features, configuration, or limitations sections.
Rewritten to the two-file spec (README 80 lines, DOCUMENTATION.md 279
lines). `DOCUMENTATION.md` added to the Cargo.toml include list, so the
README's link to it resolves in the published crate (the crawler crate
omits it; this one does not).

## New dependencies

- None at runtime. `lopdf` is added as a **dev-dependency only**, to
  build encrypted-PDF fixtures in the tests with lopdf itself. The
  runtime dependency set is unchanged (`lopdf 0.42`, `thiserror 2`).

## Framework-blocked gaps

None. Nothing in this pass needed a framework feature that does not
exist. The two lopdf-level behaviors (form XObjects not walked, TJ
spacing in plain extraction) are documented, not worked around.

## Files changed (this crate only)

- `rupirate-pdf-to-text/src/lib.rs` (rewritten: passwords, limits,
  metadata, ranges, per-page text, new error variants, fixed docs)
- `rupirate-pdf-to-text/src/layout.rs` (new: position-aware walker,
  line assembly, word boxes)
- `rupirate-pdf-to-text/tests/extract.rs` (2 tests to 23, with fixture
  builders for multi-page, Info, layout, encrypted, and malformed PDFs)
- `rupirate-pdf-to-text/Cargo.toml` (DOCUMENTATION.md in the include
  list, lopdf dev-dependency for fixtures)
- `rupirate-pdf-to-text/README.md` (rewritten to spec, 80 lines)
- `rupirate-pdf-to-text/DOCUMENTATION.md` (new, 279 lines)
- `rupirate-pdf-to-text/CHANGELOG.md` (0.1.0 entry describes the release)
- Reports: `~/workspace/rupirate/PDF-TO-TEXT-COMPLETION-REPORT.md` (this
  file), `~/workspace/rupirate/PDF-TO-TEXT-FEATURES-REPORT.md`

## Honest caveats

- Never run in a real app. The audit was mine, not independent.
- Design defaults are mine, not the user's: layout spacing heuristic
  (proportional gaps, 16-space cap), line tolerance, word-box geometry,
  half-em glyph width estimate, opt-in size limits. Listed in the
  features report.
- SQLite-only proofs do not apply here (no database use); there is no
  database or Redis involvement in this crate.
- Encrypted-PDF fixtures use lopdf V1 (RC4, 40-bit) encryption, the only
  scheme lopdf can produce in a test. AES-encrypted PDFs (V2/V4/R5/R6)
  were not tested with a live fixture; the password path goes through the
  same lopdf loader, but that is unproven here.
- The `Encrypted` mapping for the metadata path matches on lopdf 0.42's
  `Unimplemented` message text ("PDF is encrypted..."). A test pins it
  and will fail loudly if lopdf rewords the message.
- Layout positions and word boxes are estimates, not measurements: glyph
  widths are approximated, rotated text is placed by its start point
  only, and superscripts can land on their own line.

## Behaviors I was unsure about (for the user to verify)

- The layout spacing choice: proportional spaces capped at 16, where
  `pdftotext -layout` inserts a small fixed number of spaces for the same
  gap. The row/column structure matches either way; the look differs.
- Whether the `Word` box geometry (baseline minus a quarter font size to
  baseline plus three quarters) is the right approximation for
  highlighting.
- Whether `text_of_pages` returning duplicates for repeated page numbers
  is the desired behavior (it follows "in the order given").
- Whether the opt-in size limit (no default) is right, or the crate
  should refuse huge inputs by default.
