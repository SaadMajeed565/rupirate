# Unified Merge Audit — one package for one purpose

Date: 2026-12-18. Audit only: no code changed, nothing published, pushed, or committed.
Scope: 67 packages + facade `rupirate` 0.4.0, all live on crates.io since 2026-12-17.

## User directives applied

1. Merges must have ONE unified API vocabulary. Parallel vocabularies inside one crate
   (excel's `simple` module, image's alias vocabulary) are duplication. Genuinely unique
   capabilities become methods/features on the unified API; duplicate types/methods die.
   If a kept surface is more than one method, it is not kept as a parallel surface.
2. One package for one purpose. Deprecated crates are removed, not shimmed forever:
   final deprecation release pointing at the unified package, grace period, yank,
   removal from facade/registry/docs/GitHub tree. Crates.io names cannot be deleted or
   reused, and yanked versions remain downloadable by existing lockfiles — the yanked
   tombstone is the floor, stated per group.
3. Framework integration is never a default feature in merged crates.
4. KEEP SEPARATE requires proof the purposes genuinely differ, not just implementations.

## Verdict summary

| Group | Verdict | Survivor | Removed | Packages |
|---|---|---|---|---|
| excel + simple module + spreadsheet-ods | MERGE-UNIFY | rupirate-excel 0.5.0 | spreadsheet-ods, simple-excel shim | -1 |
| image dual vocabulary + image-optimizer | MERGE-UNIFY | rupirate-image 0.5.0 (`optimize` feature) | image-optimizer, spatie-image shim | -1 |
| pdf + dompdf + pdf-to-text (+browsershot) | PARTIAL | rupirate-pdf 0.4.0 (engine features) | dompdf; pdf-to-text + browsershot KEEP | -1 |
| mailcoach-mailer + mailcoach-sdk | MERGE-UNIFY | rupirate-mailcoach-sdk 0.4.0 (`mailer` feature) | mailcoach-mailer | -1 |
| socialite + socialite-providers | MERGE-UNIFY | rupirate-socialite 0.4.0 (provider features) | socialite-providers | -1 |
| webhook-client + webhook-server | MERGE-UNIFY | NEW rupirate-webhook 0.1.0 (`send`/`receive`) | webhook-client, webhook-server | -1 |
| horizon + pulse | MERGE-UNIFY | rupirate-pulse | horizon | -1 |
| honeypot + captcha | MERGE-UNIFY | rupirate-captcha (honeypot driver) | honeypot | -1 |
| translatable + localization | MERGE-UNIFY | rupirate-localization | translatable | -1 |
| og-image + image | MERGE-UNIFY | rupirate-image (`text` feature) | og-image | -1 |

**Resulting count: 67 -> 57 packages + facade.** Facade 0.5.0 carries the feature/registry
changes. Internal-dedup items (sitemap crawler, medialibrary image handling, robots
parsing) delete copied code without removing packages.

## Headline findings

- Excel: three packages for one purpose. `simple` is 7 types/54 fns — a whole parallel
  API, not one method. Unified plain install stays 82 deps (+0); ODS read/write always-on
  because spreadsheet-ods' tree already sits inside excel's.
- Image: ~47 of 170 public methods are aliases/second vocabulary. Unified ~125 methods,
  no capability lost. Optimizer merges at zero dep cost (87 plain either way).
- PDF: Chrome vs printpdf is implementation, not purpose — merge generation with engine
  features (plain 14 deps, +chrome 35, +printpdf 125). Extraction (pdf-to-text) and
  Chrome capture (browsershot) are genuinely different purposes — keep both.
- Mailcoach: the mailer is an adapter over one endpoint the SDK already exposes.
- Socialite: same purpose split by PHP history; byte-identical helpers; zero dep cost.
- Webhook: names are inverted (client receives, server sends); one protocol, two
  vocabularies, caps already drifted (5 MiB vs 1 MiB), no interop test.
- Sweep: horizon/pulse, honeypot/captcha, translatable/localization, og-image/image
  are same-purpose pairs. Auth cluster, backup/db-dumper, browsershot, robots-txt,
  feed/sitemap, settings/TenantStore, analytics/pulse, site-search keep separate with
  purpose proof in the sweep section.

## Open conflict flagged

Newsletter's Mailcoach driver: sweep suggested consuming the merged mailcoach SDK;
the mailcoach audit examined it deeply and recommends NO dependency (consent semantics,
fake-transport injection, stricter SSRF policy would break). Recommendation: follow the
mailcoach audit; revisit only if the SDK grows a transport-injection seam.

## Removal sequence (all groups)

Unified version live -> facade 0.5.0 drops removed features/registry rows -> final
deprecation release of each removed crate (migration pointer, no vocabulary-keeping
shim) -> ~90-day grace -> yank all versions of removed crates and both existing shims
(simple-excel, spatie-image) -> delete from workspace/GitHub tree/docs. Crates.io names
remain reserved forever; yanked versions stay resolvable by existing lockfiles only.

---

# Audit: rupirate-excel (typed + `simple`) + rupirate-spreadsheet-ods (+ simple-excel shim)

**Verdict: MERGE-UNIFY into ONE package, `rupirate-excel`.** One purpose (spreadsheets),
currently three crates: `rupirate-excel` 0.4.0 (typed API + `simple` module),
`rupirate-spreadsheet-ods` 0.2.0, and the deprecated `rupirate-simple-excel` 0.2.0 shim
(`deprecation/rupirate-simple-excel/`). Target: excel 0.5.0 with one vocabulary, `simple`'s
unique capabilities as reader/writer builders on the typed model, ODS read **and** write
included; spreadsheet-ods and the shim get a final deprecation release, then yank + removal
from facade/registry/docs/tree (sequence in §6). No proof purposes differ: all three read/write
the same formats into the same shape (named sheets of rows); they differ only in vocabulary
and in which format subset each writes.

Audit only; no code changed. Counts below are from source (`pub` items, tests stripped),
`Cargo.toml`, and `cargo tree --offline --edges normal` (unique `name version` lines,
**including the crate itself**).

## 1. Public API surface, each side

### 1a. Typed API (crate root) — 15 types, 96 pub fns/methods, ~1,918 non-test lines

Root re-exports (`rupirate-excel/src/lib.rs`): `Excel`, `Spreadsheet`, `Sheet`, `Cell`,
`Row`, `Format`, `DocumentProperties`, `ReadLimits`, `ExcelError`, `invalid_row`,
`ExcelConfig`, `FromExcelRow`, `ToExcelRow`, `ImportFailure`, `ImportOptions`,
`from_typed_rows`, `excel_serial_to_date_parts`; `ExcelServiceProvider` behind `laravel`.
Files: `src/excel.rs` (service: read/write/save per format, chunked imports
xlsx/csv, `rows_as`/`rows_as_collecting`, laravel downloads), `src/spreadsheet.rs`
(model + calamine/csv/rust_xlsxwriter codecs), `src/error.rs` (12 variants),
`src/config.rs`, `src/provider.rs` (laravel only).

Note: `pub mod config/error/excel/simple/spreadsheet` — every type is reachable by two
paths (root and module). That is itself duplicate vocabulary.

Capabilities: read XLSX/XLS/ODS/CSV/TSV from **bytes**, write XLSX/CSV/TSV to bytes/file,
typed cells (`Empty/Text/Number/Bool/DateTime(serial)/Formula`), headings + `Row::by_heading`,
chunked import (`ImportOptions`: sheet-by-name, start_row, limit, skip_empty_rows),
row mapping traits, column widths/bold header/freeze panes/doc properties,
`ReadLimits {max_rows, max_columns, max_cells}` with `0 = no limit`, CSV formula escaping.
No ODS/XLS writing, no path-based read, no lazy iterator, no header transforms,
no custom CSV quote, no write-to-`Write`.

### 1b. `simple` module — 7 types, 54 pub fns/methods, ~1,927 non-test lines

`SimpleExcel` (12 one-shot path-based fns), `SimpleExcelReader` (builder + `get_headers`/
`get_rows`/`sheet_names`/`rows_lazy`), `CsvRows` (lazy CSV iterator), `SimpleExcelWriter`
(builder), `simple::Sheet {name, rows: Vec<Vec<String>>}`, `simple::ReadLimits`
(5 `Option` fields), `SimpleExcelError` (15 variants), free fn `simple::escape_csv_formula`.
Files: `src/simple/{mod,reader,writer,sheet,error}.rs`. Four names re-exported at root;
`Sheet`/`ReadLimits` cannot be, because root already has typed ones — the collision is the
parallel vocabulary made visible in the docs.

Reads CSV/XLSX/XLS/ODS from **paths** into string rows; writes CSV/XLSX (hand-rolled
streaming zip writer, inline strings, canonical-number inference, optional bold header).

### 1c. rupirate-spreadsheet-ods — 8 types, 52 pub fns/methods, 7 consts, ~1,673 non-test lines

Single `src/lib.rs`: `Ods` (32 fns: string + typed × first/workbook × path/bytes ×
±limits, `sheet_names`, `read_sheet(_at)`, `write(_bytes/_workbook/_typed/…)`),
`Sheet`/`Workbook` (string rows), `TypedSheet`/`TypedWorkbook`, `Cell`
(`Text/Number/Boolean/Date(ISO String)/Formula{formula,value}` — **no `Empty`**),
`ReadLimits` (7 fields, protective non-optional defaults from `MAX_*` consts),
`OdsError` (6 variants). Own quick-xml `content.xml` parser + zip writer; the only ODS
writer in rupirate. No framework feature (correctly framework-free, no provider).

Internal consumers: none outside the facade (`rupirate` features `excel` →
`dep:rupirate-excel` + `rupirate-excel/laravel`; `spreadsheet_ods` → dep) and the shim.
No other workspace crate depends on either.

## 2. Duplicated vs unique

### Duplicated vocabulary (dies)

| Concept | Typed | `simple` | ODS crate |
|---|---|---|---|
| Sheet | `Sheet{name, rows:Vec<Vec<Cell>>, has_headers, widths, bold, freeze}` | `simple::Sheet{name, rows:Vec<Vec<String>>}` | `Sheet` (string) **and** `TypedSheet` |
| Workbook | `Spreadsheet{sheets, properties}` | `Vec<simple::Sheet>` / writer-internal `WriterSheet` | `Workbook` **and** `TypedWorkbook` |
| Cell | `Cell` 6 variants, `Bool`, `DateTime(f64)`, `Formula(String)` | `String` | `Cell` 5 variants, `Boolean`, `Date(String)`, `Formula{formula,value}` |
| Error | `ExcelError` 12 var. | `SimpleExcelError` 15 var. | `OdsError` 6 var. |
| Limits | `ReadLimits` 3×`usize`, 0=off | `ReadLimits` 5×`Option` | `ReadLimits` 7 fields, caps always on |
| Entry point | `Excel` service + `Spreadsheet::from_*_bytes` | `SimpleExcel` + Reader/Writer builders | `Ods` statics (32 fns, mostly ±limits/±typed permutations) |
| CSV escape | `Spreadsheet::escape_csv_formula` | `simple::escape_csv_formula` | — |
| Sheet-name validation | delegated to rust_xlsxwriter | `validate_sheet_name(s)` (writer.rs) | `checked_sheet_name`+`validate_workbook` |
| XML escaping | — | `xml_escape` (writer.rs) | `xml_escape`+`sanitize_xml_text` (lib.rs) |

File-level evidence of duplicated *work*, not just names:

- **Three read paths for the same formats.** Typed ODS/XLSX/XLS via calamine
  (`spreadsheet.rs` `from_xlsx/xls/ods_bytes_with_limits`, near-identical bodies);
  `simple` again via calamine (`simple/reader.rs` `read_spreadsheet_sheet`/
  `read_from_workbook`, stringifying `cell.to_string()`); ODS crate a third time via
  quick-xml (`parse_content_xml`, ~380 lines). CSV read three times too (typed
  `from_csv_bytes_with_limits`, simple `read_csv_sheet`, simple `CsvRows`, plus typed
  streaming `import_csv_in_chunks` — four).
- **Two XLSX writers.** rust_xlsxwriter (typed `to_xlsx_bytes`) vs hand-rolled zip/XML
  (`simple/writer.rs` `write_xlsx_zip`/`write_sheet_xml`, ~250 lines) — the latter is why
  `zip` became a direct dependency in 0.4.0.
- **CSV escaping, divergently.** Same trigger set, but simple exempts plain finite numbers
  (`-42`, `+42` pass through; `simple/writer.rs:23`) and typed does not
  (`spreadsheet.rs:980`); typed writer only escapes `Text`/`Formula` cells so
  `Number(-42)` is safe but `Text("-42")` becomes `'-42`, while simple round-trips
  `"-42"` unchanged (tests: `simple/mod.rs` `csv_negative_numbers_round_trip_unchanged`
  vs `spreadsheet.rs` `csv_escapes_formula_injection`). One function must win (see §4).
- **Limits semantics diverge**: per-sheet vs workbook cells (typed `max_cells` is
  workbook-total; simple per-sheet; ODS both, 4,194,304/sheet + 8,388,608/workbook),
  file-size limit lives in `ExcelConfig` (typed) vs `ReadLimits` (simple/ODS),
  uncompressed-zip cap only in simple, content.xml/sheet caps only in ODS. Typed docs
  admit the parser expands the archive before its checks run.
- **String-row views already half-exist typed-side**: `FromExcelRow for Vec<String>`,
  `Cell::to_string_value`, `Sheet::headings/data_rows` — but no `string_rows()` /
  `rows_as_maps()` equivalent, which is why `simple::Sheet` survives.

### Genuinely unique in `simple` (survives as methods/builders)

1. **Lazy CSV iteration**: `rows_lazy()` → `CsvRows: Iterator<Item=Result<HashMap<String,String>>>`,
   header resolved up front, skip/take/limits enforced while streaming, early stop never
   reads the rest. Typed `import_csv_in_chunks` streams too, but callback-chunks of
   borrowed `Row` from `&[u8]` only — no iterator, no path/`Read`, no header transforms.
2. **Header processing**: `header_on_row(n)`, `trim_header_row()`,
   `headers_to_snake_case()` (`to_snake_case`, reader.rs), `use_headers(custom)`,
   `no_header_row()` with index keys, `get_headers()`. Typed has only has/doesn't-have.
3. **Reader ergonomics**: path-based create, sheet by **index** (`from_sheet`) as well as
   name, `skip`/`take` on a plain read (typed: only inside chunk imports, xlsx/csv),
   custom delimiter **and quote/enclosure** (`use_field_enclosure`; typed delimiter only,
   quote fixed `"`), `sheet_names()` for any format.
4. **Writer builder**: incremental `add_row`/`add_rows`, `add_row_map` (header inferred
   from first row's keys, later rows reordered/padded), `add_header`, `no_header_row`,
   `add_new_sheet`/`name_current_sheet`, BOM-by-default `create` vs `create_without_bom`,
   `write_to<W: Write>` sink. Caveat: rows are accumulated in `Vec<WriterSheet>` first —
   "streaming" is serialization-only (CSV row-by-row; XLSX sheet XML row-by-row into the
   zip, non-seekable sink via `ZipWriter::new_stream`). rust_xlsxwriter 0.105 has
   `save_to_writer`, so the sink survives without the hand-rolled writer; true
   constant-memory XLSX would need its `constant_memory` feature (+`tempfile`, not in
   today's tree) — not required to match current behaviour.
5. **Zip-bomb precheck**: `max_uncompressed_bytes` from zip headers before calamine
   parses (`check_uncompressed_size`), incl. entry-count cap. Typed has no equivalent.
6. **Path-context errors**: `Unreadable/Unwritable{path, source}`, `InvalidSheetName`,
   `InvalidCsvOptions`, `UncompressedTooLarge` — typed `Io` is transparent, path lost.
7. String rows as the primary shape (`rows_as_maps`, last-duplicate-header-wins; typed
   `Row::by_heading` is first-wins — document whichever survives).

### Genuinely unique in spreadsheet-ods (survives, internalised)

1. **ODS writing** (the gap): mimetype-first stored zip, `content.xml` builder,
   significant-whitespace encoding (`text:s`/`text:tab`/`text:line-break`), typed cells,
   writer-side validation so it never emits a file its reader refuses.
2. **High-fidelity ODS reading**: formula text + cached value, ISO dates, percentage/
   currency/boolean types, repeated row/column expansion with checked caps, covered
   (merged) cells, CDATA, trailing-empty-row trim. Calamine ODS read (typed + simple)
   loses formula text (cached value only), turns errors into `Empty`, dates into serials.
3. **Protective default caps**: content.xml 32 MiB decompressed cap read without full
   decompression, file/row/column/cell/sheet/workbook caps always on. This is a security
   posture the typed reader does not have for ODS; absorbing only the writer would
   regress it.

## 3. Dependency counts (cargo tree --offline, unique name+version, incl. self)

| Install | Count | Direct deps |
|---|---|---|
| `rupirate-excel` plain (`default=[]`) | **82** | calamine 0.40, csv, rust_xlsxwriter 0.105, serde, thiserror, zip 9 |
| `rupirate-excel --features laravel` | **309** | + laravel-rust 0.4 (optional, correct) |
| `rupirate-spreadsheet-ods` | **58** | quick-xml 0.42, thiserror, zip 9 |
| **Projected unified plain** | **82 (+0)** | see below |
| Projected unified + `laravel` | 309 (+0) | unchanged |

Why +0: spreadsheet-ods' entire tree is already inside excel's — set difference of the two
trees is exactly `rupirate-spreadsheet-ods` itself. `zip 9.9` is already a direct dep of
excel (and transitive via calamine + rust_xlsxwriter, so it stays even if the hand-rolled
writer dies); `quick-xml 0.42` is already transitive via calamine at the same version, so
promoting it to a direct dep for the ODS codec adds no crate. **An `ods` feature gate
would save zero dependencies** — it would only save compile time/API surface, at the cost
of "ODS write needs opt-in" surprise. Recommendation: ODS read/write **always on**, no
feature; `laravel` stays the only feature, opt-in, never default (already true in 0.4.0;
facade's `excel` feature enabling `laravel` is the facade's documented choice, keep).
Side finds: `serde` is a direct dep but unused in `src/` (only calamine pulls it
transitively) — drop the direct dep in 0.5, count unchanged. Changelog 0.4.0 also claims
`serde_json` remains core; it is not in `Cargo.toml` at all. README still says
spreadsheet-ods "is not on crates.io" (lines 142, 172) — stale since the 2026-12-17 ship.

## 4. Unified API design sketch (excel 0.5.0)

One vocabulary: `Excel`, `Spreadsheet`, `Sheet`, `Cell`, `Row`, `Format`, `ReadLimits`,
`ExcelError`, `ExcelConfig`. Modules become private (`mod ods; mod reader; mod writer;`),
root re-exports only — kills dual paths and the `simple::` namespace. Class separation:
model (`spreadsheet.rs`), service (`excel.rs`), reader builder, writer builder, ODS codec
(internal), config/provider (laravel). No god-class: `Excel` gains only ODS verbs
mirroring existing ones.

**Model additions** (string rows become views, not a second Sheet):
- `Sheet::from_string_rows(name, rows, has_headers)`, `Spreadsheet::from_string_rows(..)`
- `Sheet::string_rows() -> Vec<Vec<String>>`, `Sheet::rows_as_maps() -> Vec<HashMap<String,String>>`
  (simple semantics: pad short, drop extra, last duplicate header wins — documented
  divergence from `Row::by_heading` first-wins)
- `Cell: From<i32/usize/…>` as needed so writer `add_row` accepts mixed literals.

**Reader builder** — `SpreadsheetReader` (simple's DX, typed returns):
`create(path)` / `from_bytes(bytes, format)`; options `no_header_row`, `use_headers`,
`header_on_row`, `trim_header_row`, `headers_to_snake_case`, `use_delimiter`,
`use_field_enclosure`, `from_sheet(index)`, `from_sheet_name`, `skip`, `take`,
`with_limits`; terminals `read() -> Spreadsheet`, `get_headers()`, `get_rows() -> Vec<HashMap<..>>`,
`sheet_names()`, `rows_lazy() -> CsvRows` (CSV only, same iterator contract).
Internally one read engine per format (calamine xlsx/xls, ODS codec for ods, csv crate),
header/skip/take applied once over the typed sheet — deleting simple's parallel
calamine/stringify path and typed's per-format near-duplicate bodies where feasible.

**Writer builder** — `SpreadsheetWriter`: `create(path)` (BOM) / `create_without_bom`,
`add_row`/`add_rows` over `impl Into<Cell>` (strings stay `Text` — explicit numbers via
`f64`/`i64`; see breakage), `add_row_map`, `add_header`, `no_header_row`,
`use_delimiter`, `use_field_enclosure`, `set_header_bold`, `add_new_sheet`,
`name_current_sheet`, `get_path`, `write()`, `write_to<W: Write>()`; dispatch by
extension csv/tsv/xlsx/**ods**. Engines: csv crate (row-streaming), rust_xlsxwriter
(`save_to_writer`), ODS codec. Hand-rolled XLSX zip writer deleted.
Service parity: `Excel::write_ods/save_ods`, `Spreadsheet::to_ods_bytes`,
`download_ods` under `laravel`; `Excel::read_path` convenience optional.

**ODS codec** (`src/ods.rs`, internal): spreadsheet-ods parser+writer adapted to unified
types. Cell mapping: `Text`→string cell (never float-inferred), `Number`, `Bool`↔boolean,
`Empty`↔empty cell, `DateTime(serial)`↔ISO date via `excel_serial_to_date_parts` + a new
inverse (time-only/duration ODS cells → `Text`, documented lossy), `Formula(String)`
written verbatim as `table:formula` with no/empty cached value, read back as formula text
(cached value dropped, matching calamine behaviour for xlsx). No formula-syntax
translation between Excel `=SUM(A1:A3)` and ODF `of:=SUM([.A1:.A2])` — document, as the
ODS crate does today. ODS reads switch from calamine to this codec (fidelity + caps);
calamine remains for xls/xlsx. Do **not** add a `Cell::Date(String)` variant beside
`DateTime(f64)` — that re-creates parallel vocabulary inside the enum.

**One `ReadLimits`**: typed fields + `max_file_bytes`, `max_uncompressed_bytes`,
`max_sheets` (all `usize/u64`, `0 = no limit`, builder methods in typed style);
`max_cells` documented as workbook-total. ODS codec's hard ceilings (content.xml,
per-sheet/workbook caps) remain as format ceilings regardless, like the XLSX
1,048,576×16,384 write limit — so ODS untrusted-file posture does not regress even with
default limits. `ExcelConfig` env keys unchanged; add none unless needed.

**One `ExcelError`**: existing 12 + `Unreadable/Unwritable{path,source}`,
`InvalidSheetName`, `InvalidCsvOptions`, `UncompressedTooLarge`, `Zip`, `Xml`
(quick-xml). `NoSuchSheet` absorbs `SheetNotFound`; `InvalidFormat` absorbs
`UnsupportedFormat`/`OdsError::Invalid`. Mark `#[non_exhaustive]` in 0.5 so future
variants stop breaking exhaustive matches.
**One `escape_csv_formula`**: free fn at root, simple's number-exempt semantics
(`-42` untouched, `-2+3` escaped); `Spreadsheet::escape_csv_formula` associated fn removed.

## 5. Breakage

- **`simple` users** (incl. via shim, which pins excel 0.4): `simple::*` and root
  `SimpleExcel*` names gone. Migration is mechanical: `SimpleExcelReader`→`SpreadsheetReader`
  (same builder method names), `SimpleExcelWriter`→`SpreadsheetWriter`,
  `SimpleExcel::read/write*`→reader/writer or `Excel`+`Spreadsheet::from_string_rows`,
  `simple::Sheet.rows`→`Sheet::string_rows()`, `SimpleExcelError`→`ExcelError` variants,
  `simple::ReadLimits` Option fields→`0=off` fields. Behaviour changes to call out:
  string cells no longer number-inferred on XLSX/ODS write (`"42"` writes as text;
  pass `42`/`42.0` for a number — simple XLSX canonical-number and ODS float inference
  both die); CSV `Text("-42")` no longer escaped (fix, but observable).
- **Typed users**: `pub mod` paths gone (root paths unchanged); exhaustive `ExcelError`
  matches break (new variants + `non_exhaustive`); `Spreadsheet::escape_csv_formula`
  moved to root fn with number exemption; ODS read results may differ (formula text
  preserved, dates via ISO→serial, trailing empty rows trimmed, hard caps enforced).
  Everything else additive.
- **spreadsheet-ods users**: crate deprecated then yanked (below). No drop-in shim is
  possible — `Sheet.rows: Vec<Vec<String>>` vs `Vec<Vec<Cell>>`, `Boolean/Date/Formula{..}`
  vs `Bool/DateTime/Formula(..)`, `Workbook/TypedWorkbook` vs `Spreadsheet`, `Ods::*`
  statics vs `Excel`/`SpreadsheetReader`. Migration table required in docs:
  `Ods::read`→`SpreadsheetReader::create(p).read()` + `string_rows()`,
  `read_typed*`→typed read, `write/write_bytes`→`SpreadsheetWriter`/`to_ods_bytes`,
  `Cell::Boolean`→`Bool`, `Cell::Date(iso)`→`DateTime(serial)`, limits field mapping.
- **Facade**: `spreadsheet_ods` feature + module + registry entry removed (breaking →
  facade 0.5.0); `excel` feature unchanged. Package count 67 → 66 (+ facade).
- Tests to port, not drop: simple_reader/writer/security/io (44 tests) and ODS io (11)
  + 25 in-lib ODS tests re-pointed at unified API; typed features/security/package (28)
  stay. Fixtures (`users.ods`, `simple-*.ods/xls`, hostile archives) carry over.

## 6. Removal sequence (deprecated crates are removed, not shimmed forever)

Crates.io names **cannot be deleted or reused**; a yanked version stays downloadable for
existing `Cargo.lock`s but is unselectable for new resolutions, and docs.rs pages remain.
So "removal" = final deprecation release → grace → yank all versions → delete from
facade/registry/docs/GitHub tree. The name stays reserved forever; that is unavoidable.

1. Ship **rupirate-excel 0.5.0** (unified, ODS write, migration guide in README/DOCUMENTATION)
   and **facade 0.5.0** without `spreadsheet_ods`.
2. Final deprecation releases, docs + `#[deprecated]` only, no new features:
   **rupirate-spreadsheet-ods 0.2.1** and **rupirate-simple-excel 0.2.1**, READMEs pointing
   at excel 0.5 with the migration table. (Shim keeps pinning excel 0.4 so it still
   compiles during grace; spreadsheet-ods code frozen as-is.)
3. Grace period: at least one facade release cycle, suggest **90 days** from excel 0.5.0
   (both crates shipped 2026-12-17; early adopters need a window, and old facade 0.4's
   `spreadsheet_ods` feature resolves spreadsheet-ods 0.2 for new locks until yanked).
4. **Yank** all versions of `rupirate-simple-excel` and `rupirate-spreadsheet-ods`.
   Existing lockfiles keep building; new dependents get a resolution error steering them
   to excel. Accept that new resolutions of facade ≤0.4 with `spreadsheet_ods` then fail —
   that is the intended forcing function, after grace.
5. Remove `rupirate-spreadsheet-ods/` and `deprecation/rupirate-simple-excel/` from the
   GitHub tree, workspace members, facade registry/docs, root README counts (67→66);
   excel docs drop all "which crate" comparisons. Keep a tombstone note in excel's
   CHANGELOG/docs naming the yanked crates and the migration path, since crates.io pages
   will outlive the tree.

Version bumps summary: excel 0.4.0→**0.5.0**, facade 0.4.0→**0.5.0**,
spreadsheet-ods 0.2.0→0.2.1 (final, then yank), simple-excel 0.2.0→0.2.1 (final, then yank).

## 7. Recommendation

**MERGE-UNIFY.** Three crates, one purpose; the only real gaps (ODS writing, lazy/header/
writer-builder DX, zip-bomb and ODS caps) absorb into excel at **+0 dependencies**
(82 plain before and after; `laravel` opt-in 309, never default; no `ods` feature needed).
`simple` is a whole parallel API (7 types/54 fns), not one method — per directive it dies
as vocabulary and survives as `SpreadsheetReader`/`SpreadsheetWriter`/`CsvRows` on the
typed model. Spreadsheet-ods' codec survives internalised; its crate, and the simple-excel
shim, are deprecated, yanked after grace, and removed. KEEP SEPARATE would need a purpose
difference that does not exist; UNIFY-INTERNAL-ONLY would leave three crates for excel,
which the directive explicitly rejects.

---

# Audit: rupirate-image + rupirate-image-optimizer

AUDIT ONLY. No code changed. Source, tests, Cargo.toml, README/DOCUMENTATION/CHANGELOG read for both crates, plus the `rupirate-spatie-image` deprecation shim, the facade wiring, and workspace-internal consumers.

Binding directives applied: one unified API vocabulary per merged package (parallel vocabularies/aliases are duplication; unique capabilities become methods/features on the unified API); framework integration is never a default feature; **one package for one purpose, and deprecated crates are removed, not shimmed indefinitely.**

## Verdict: MERGE-UNIFY

1. **Unify inside `rupirate-image` first.** The 0.4.0 merge of `rupirate-image-manipulation` into `rupirate-image` merged the *type* but deliberately kept both vocabularies ("One `Image` type carries both vocabularies… and they mix in a single chain", `rupirate-image/src/lib.rs:4-6`, `README.md:5`). That is exactly the duplication the directive now forbids: **~47 of 170 public methods are aliases, renames, or a second stateful vocabulary** (inventory below). They die in one breaking release.
2. **Merge `rupirate-image-optimizer` in as an opt-in `optimize` feature** of `rupirate-image`, with manipulation as the default feature so optimizer-only users keep today's tiny dependency tree. The optimizer's differences (external binaries, file-in-place, skip/timeout failure modes, SVG/AVIF) are implementation and deployment differences, not a different purpose: both packages exist to prepare images for an app — transform them, then shrink the encoded result. That does not meet the "purposes genuinely differ" bar for KEEP SEPARATE. The one real cost of merging (optimizer-only users dragged into the 86-crate `image` tree) is fully solved by feature-gating, at zero new dependencies for existing image users (numbers below).
3. **Remove both deprecated names on a schedule**: `rupirate-image-optimizer` gets one final deprecation release, then yank + removal from facade/registry/docs/GitHub tree; same for the already-deprecated `rupirate-spatie-image` shim. Crates.io names cannot be deleted (see Removal).

Package count effect: 67 → 66 live packages (optimizer gone), plus the spatie shim removed from the tree.

---

## 1. Public API surface (counted from source, pre-`#[cfg(test)]`)

### rupirate-image 0.4.0 — 170 public methods, 15 exported types + 2 consts

Exported from `src/lib.rs:59-71`: `ImageConfig`, `Image`, `ImageError`, `Format`, `Limits`, `MAX_IMAGE_DIMENSION`, `MAX_IMAGE_PIXELS`, `ImageManager`, `Orientation`, `AlignPosition` (deprecated), `CropPosition` (deprecated), `BorderType`, `Fit`, `Position`, `WatermarkOptions`, `WatermarkPosition`, and `ImageServiceProvider` (laravel feature only).

| Receiver | Methods | File |
|---|---|---|
| `Image` | 119 (47 core + 34 transform + 22 effects + 11 encode + 5 watermark) | core.rs, transform.rs, effects.rs, encode.rs, watermark.rs |
| `ImageManager` | 19 | manager.rs |
| `WatermarkOptions` | 8 | position.rs |
| `Format` | 8 | format.rs |
| `Limits` | 7 | limits.rs |
| `ImageConfig` | 6 | config.rs |
| `Orientation` | 3 | orientation.rs |

(`orientation::orientation_from_bytes`, orientation.rs:107, is `pub` in a private module and not re-exported — not public API.) Tests: 124 unit + 14 integration (`tests/manipulate.rs` 6, `tests/package.rs` 8). Deps: `image = "0.25"`, `thiserror = "2"`, optional `laravel-rust 0.4` behind `laravel`; `default = []` (Cargo.toml) — framework-free plain install, already compliant.

### rupirate-image-optimizer 0.1.6 — 43 public methods, 9 types, one file

`src/lib.rs` (2,024 lines; public API ends ~line 1,272): `ImageOptimizerError` (7 variants), `ImageFormat` (Jpeg/Png/Gif/Svg/Webp/Avif), `OutputStatus`, `OptimizerFailure`, `OptimizationReport`, `Optimizer`, `Tool` (7 tools), `ErrorHandler`, `OptimizerChain`, plus free fn `detect_format`. Tests: 25 unit + 10 integration. Deps: only `log` + `thiserror`; **no `image` dep, no features, no provider/config** ("no environment variables, no config file, and no service provider", README). Shells out via `std::process::Command` (lib.rs:33, 443) to jpegoptim, pngquant, optipng, svgo, gifsicle, cwebp, avifenc+avifdec.

### rupirate-spatie-image 0.2.0 — deprecation shim

`pub use rupirate_image::*;` behind a `#[deprecated]` attribute (deprecation/rupirate-spatie-image/src/lib.rs:64-66), depending on `rupirate-image 0.4` default-features off. Already deprecated; under the new directive it is removal-pending, not permanent.

Workspace consumers: no crate depends on either package. Facade: `image = ["dep:rupirate-image", "rupirate-image/laravel"]`, `image_optimizer = ["dep:rupirate-image-optimizer"]` (rupirate/Cargo.toml:64-65,149-150; registry.rs:107-108). Medialibrary only mentions the optimizer in a doc comment for its bytes-in/bytes-out hook (rupirate-medialibrary/src/library.rs:611) — no dependency to break.

## 2. Alias / duplicate-vocabulary inventory (rupirate-image)

The crate documents the duality itself: "Intervention-style — `read`/`open`, `resize`, `cover`, `encode`" vs "Spatie-style — `load`, `width_to`, `fit_mode`, `quality`, `format`, `save`" (core.rs:15-27). Every pair below, with evidence. Classes: **exact alias** (one-line delegation), **near-duplicate** (same outcome, different parameterisation/state), **generalisation** (one is the general form of the other — keep both only where the specific name is the canonical domain term).

### A. Construction: three stems for two operations (8 aliases die)

| Surviving | Dying | Evidence |
|---|---|---|
| `open`, `open_with_limits`, `open_unlimited`, `open_oriented` (path) | `load`, `load_with_limits`, `load_unlimited`, `load_oriented` | core.rs:184-245, each doc'd "the Spatie-style name for `open…`" |
| `from_bytes`, `from_bytes_with_limits`, `from_bytes_unlimited`, `from_bytes_oriented` (bytes) | `read`, `read_with_limits`, `read_unlimited`, `read_oriented` | core.rs:84-219; `from_bytes*` currently the alias (core.rs:124-141), promoted to canonical |

Why these survive: `open(path)` matches `std::fs::File::open` / `image::open`; `from_bytes` is the idiomatic Rust constructor name and says where the data comes from, which `read(bytes)` does not. Unify the byte parameter to `impl AsRef<[u8]>` (today `read*` takes `impl AsRef`, `from_bytes*` takes `&[u8]`). Manager mirrors the same duplication — `load`, `load_oriented`, `from_bytes` are aliases of `open`, `open_oriented`, `read` (manager.rs:102-119) — manager keeps `open*`/`from_bytes*` only (add `from_bytes_with_limits` to replace `read_with_limits`).

### B. Stateful output config vs typed config (the deepest duplication)

`Image` carries three pieces of mutable chain state — `quality: Option<u8>`, `format: Option<Format>`, `background: [u8;3]` (core.rs:53-62) — set by `quality()` / `format()` / `background()` (core.rs:449-481) with getters `jpeg_quality()` / `output_format()` / `background_color()` (core.rs:483-496), purely so that `to_bytes()`, `base64()`, `data_uri()`, `base64_raw()`, extension-inferred `save()`, and `Fit::Fill`/`FillMax` can read them later. Meanwhile the typed vocabulary already expresses all of it explicitly: `encode(Format::Jpeg { quality })`, `save_as(path, format)`, `pad(w, h, rgb)`. The interaction rules are the tell — precedence between chain quality and format quality, extension vs set format, is documented across core.rs:449-475 and encode.rs:101-120 and changed behaviour in 0.4 (shim README/lib.rs migration notes). Two vocabularies for one decision.

**Surviving: the typed, explicit one.** Die: `quality`, `format` (setter), `background`, the three getters, `to_bytes`, `base64`, `data_uri`, `base64_raw`. Keep: `encode(format)`, `encode_base64(format)`, `data_url(format)`, `save(path)` (extension inference is a unique capability; JPEG saves at the fixed default quality 90), `save_as(path, format)` (explicit quality lives here), `save_in_place`. `base64()` = `data_uri()` exactly (encode.rs:68-78, `base64` delegates to `data_uri`, which is `data_url(set-format-or-PNG)`); `base64_raw` = `encode_base64(set-format-or-PNG)` (encode.rs:80-82). Nothing unique is lost; every dying call has a one-line explicit rewrite. `ImageManager::encode(Option<Format>)` also dies — its own doc says "Prefer `encode_default` and `encode_as`" (manager.rs:145-157).

### C. Resize/fit: named verbs vs `Fit`/`fit_mode` (the whole second vocabulary)

Every `Fit` mode already has a named method, and vice versa:

| `fit_mode(Fit::…)` (transform.rs:203-233) | Named method | Note |
|---|---|---|
| `Contain` | `resize(w,h)` (transform.rs:69) | identical `inner.resize` |
| `Max` | `thumbnail(w,h)` (274) and `fit(w,h)` (197) and `scale_down(w,h)` (286) | `fit` = `fit_mode(Max)` delegation; `scale_down` = `thumbnail` delegation ("named for Intervention's `scaleDown`") |
| `Fill` | — (pad without upscale) | `pad_to(..., false)` + stateful `background` |
| `FillMax` | `pad(w,h,rgb)` (424) | `pad` always upscales; differs only in explicit colour vs stateful background |
| `Stretch` | `resize_exact(w,h)` (81) | near-identical; `resize_exact` round-trips through RGBA8, `Stretch` preserves pixel type |
| `Crop` | `cover(w,h)` (94) | `cover` = `focal_crop(w,h,0.5,0.5)`; `cover_to` is the same centre-crop-then-resize |

**Surviving: the named verbs** (`resize`, `resize_exact`, `cover`, `cover_down`, `thumbnail`, `pad`) — they are the CSS/Intervention domain terms users search for, and each states its behaviour in its name. Die: `fit`, `fit_mode`, and the `Fit` enum (position.rs:6-63, incl. its `Display`/`FromStr`). The one unique capability, `Fill` (pad to box without enlarging), becomes a method on the unified API: **`pad_down(w,h,rgb)`** — and with explicit colour arguments, the stateful `background()` dies with it (section B). Also die: `scale_down` (exact alias of `thumbnail`), `dpr` (exact alias of `scale`, transform.rs:137-140), `width_to`/`height_to` (Spatie names for `resize_width`/`resize_height`, transform.rs:142-195; implementations differ only in clamp order at over-limit sizes — unify on `resize_width`/`resize_height`, the `resize_*` verb family). Cost, stated plainly: config-string-driven fit selection (`"fill-max".parse::<Fit>()`) goes away; no workspace consumer uses it (only the crate's own test, tests/manipulate.rs:139). A caller with a config string matches on it once and calls the named method.

### D. Crop family

Keep: `crop` (strict, `Result` — the 0.4 canonical), `crop_clamped` (unique clamping semantics), `crop_position` (anchored window, unique), `focal_crop` / `focal_crop_zoom` (unique; `cover` is their centre special case but is the canonical term, generalisation not alias). Die: `manual_crop` — pure argument-order alias, `self.crop(x, y, width, height)` (transform.rs:365-368).

### E. Rotate/flip family (6 names for quarter turns + any-angle)

Keep: `rotate90`/`rotate180`/`rotate270` (exact, canonical), and one any-angle pair renamed to the plain verb: **`rotate(degrees: f32)`** (from `rotate_degrees`, transform.rs:571) and **`rotate_on(degrees, Option<rgb>)`** (from `rotate_degrees_on`, 577). Die: `rotate(u16) -> Result` (528; strict quarter-turn validation — the validation capability is the only loss, and `rotate90` etc. cover the valid cases), `rotate_quarter(i16) -> Result` (548; same validation, negative angles — covered by `rotate(-90.0)` exact path), `rotate_by` (647; exact alias of `rotate_degrees_on`, "the Spatie-style name"), `flip_both` (664; pixel-identical to `rotate180`, its own doc admits it). Keep `flip_horizontal`/`flip_vertical`.

### F. Effects

Die: `greyscale` (exact alias of `grayscale`, effects.rs:26-28, "upstream Spatie's spelling" — `grayscale` is the `image` crate's spelling and survives), `sharpen_amount(amount: u8)` (effects.rs:65-73; Spatie's 0-100 scale mapped to `sharpen(amount/20, 0)` — a second parameter vocabulary for `sharpen(sigma, threshold)`; migration is the formula, documented in the changelog). Everything else in effects.rs is unique (invert, blur, brightness, contrast, gamma, colorize, hue, saturation, opacity, flatten, fill, sepia, pixelate, trim, draw_*).

### G. Watermark: 5 methods, 1 options type

`watermark(mark, position, opacity)` (watermark.rs:20), `watermark_with_padding` (27), `watermark_at` (47, coordinates), `watermark_position` (53; = options with position only), `watermark_with_options` (60; full `WatermarkOptions` — position, padding_x/y, opacity, width, height; position.rs:255-344). **Surviving: `watermark(mark, WatermarkOptions)`** (rename of `watermark_with_options` — the options struct is the one vocabulary, sensible class separation already exists) **+ `watermark_at(mark, x, y, opacity)`** (coordinates are a genuinely different placement mode the options struct cannot express). Die: the other three; `watermark(mark, Position::BottomRight, 0.8)` rewrites to `watermark(mark, WatermarkOptions::new().opacity(0.8))` (BottomRight/10px are already the defaults).

### H. Border: default + typed variant

`border(size, rgb)` = `border_with_type(size, BorderType::Expand, rgb)` (transform.rs:442-449). `BorderType::{Overlay, Shrink}` are unique capabilities. **Surviving: one method `border(size, kind: BorderType, rgb)`**; `border_with_type` dies, `BorderType` stays. (Alternative — keep `border` as Expand-only and rename the typed one — still leaves two names for one operation; rejected under the directive.)

### I. Position type aliases (3 names for one enum)

`Position` is canonical (position.rs:65-84). `WatermarkPosition` is a **non-deprecated** type alias (position.rs:90, "keeps 0.3 code compiling") and is what `watermark`'s signature actually names; `CropPosition` and `AlignPosition` are deprecated aliases (position.rs:93-100). All three die; signatures name `Position`.

### J. Orientation / format introspection triples

- `Image::exif_orientation -> Option<u8>` (core.rs:247), `Image::orientation_of -> Option<Orientation>` (254), `Orientation::from_bytes` (orientation.rs:172) — three names, one answer. Keep `Orientation::from_bytes` + `Image::orient(Orientation)` (core.rs:287); die `exif_orientation`, `orientation_of`, and `apply_orientation(u8)` (297, magic-number form of `orient`). `Orientation::from_exif`/`to_exif` stay as the conversion pair.
- `Image::format_of(bytes)` (core.rs:264) is `Format::detect(bytes)` (format.rs:62). Die `format_of`; keep `Format::detect`. `dimensions_of` is unique, stays.

### K. Config deprecated aliases

`ImageConfig::default_format()` and `jpeg_quality()` are deprecated aliases of `parsed_default_format()` / `clamped_jpeg_quality()` (config.rs:74-92; the `parsed_`/`clamped_` names exist because the raw fields hold the plain names). Both die — they have carried deprecation since 0.3.0.

### L. Already unified — do not touch

- **Error type**: typed `ImageError` (6 variants, `#[non_exhaustive]`, error.rs) is canonical; `image::ImageError` appears only as `#[source]` and a `From` impl (error.rs:57-69). This is the model the optimizer merge should follow.
- **`Format::WebP`** spelling already won over `Webp` in 0.4 (format.rs:8-11).
- `Limits`, `ImageManager`/`ImageConfig`/`ImageServiceProvider` separation, `laravel` opt-in feature, atomic `save`, EXIF-orientation handling, `from_dynamic`/`inner`/`into_inner` escape hatch to `image::DynamicImage` (unique capability; note it leaks the `image` crate's types into the public API, as does `pixel() -> Rgba<u8>` — acceptable, documented, not duplication).

**Net internal unification: ~47 method names + `Fit` + 3 type aliases removed/renamed; 2 names added (`pad_down`, manager `from_bytes_with_limits`); 170 → ~125 public methods.** Every removal is a rename or a one-line explicit rewrite; no capability is lost except strict quarter-turn validation, config-string `Fit` parsing, and the 0-100 sharpen scale (formula given).

## 3. Optimizer: duplicated vs unique

### Duplicated concepts (must unify if merged — and they can)

| Concept | rupirate-image | rupirate-image-optimizer | Unified form |
|---|---|---|---|
| Format enum | `Format`: Png, Jpeg{quality}, Gif, **WebP**, Bmp, Tiff, Ico (format.rs:13-42) | `ImageFormat`: Jpeg, Png, Gif, Svg, **Webp**, Avif (lib.rs:89-102) | One `Format`, superset: add `Svg`, `Avif`; `WebP` spelling wins. Predicates `is_encodable()` / `is_optimizable()` state which operations accept which. `encode(Format::Svg)` → `ImageError::UnsupportedFormat` (already exists). |
| Format detection | `Format::detect` via `image::guess_format` + BMP-header validation (format.rs:62-74) | `ImageFormat::detect` hand-rolled magic sniff incl. SVG/AVIF (lib.rs:147-185) + `detect_format(path)` (187) | One `Format::detect` (optimizer sniffing + BMP validation); `detect_format` becomes `Format::detect_path` or dies into the chain. Note behaviour change: AVIF/SVG bytes now detect as `Some(..)` instead of `None`. |
| MIME / extension | `mime_type()`, `extension()`, `from_name`, `from_path` (format.rs:44-124) | `mime()`, `extensions()`, `from_extension` (lib.rs:106-145) | Image's names survive (`mime_type`, `extension`); add svg/avif arms. Optimizer's `extensions()` plural (jpg+jpeg) is the only extra datum — fold in or drop. |
| Error type | `ImageError` (typed, non_exhaustive) | `ImageOptimizerError`: Unreadable, UnsupportedType, BinaryNotFound, OptimizerFailed, Timeout, InvalidQuality, Io (lib.rs:41-86) | Fold into `ImageError` as new variants (`BinaryNotFound`, `OptimizerFailed`, `OptimizerTimeout`, `InvalidQuality`); `UnsupportedType` ≈ existing `UnsupportedFormat`; `Unreadable` merges (path type `String` vs `PathBuf` to settle). `#[non_exhaustive]` makes this non-breaking for matchers. One error vocabulary per package. |
| Quality | `Format::Jpeg{quality}`, default 90 | chain `with_quality(0..=100)`, per-tool defaults (jpeg 85, png 85, webp 90, avif cq 23; lib.rs:775-802) | Different scopes (encode-time vs tool args) — both stay, but defaults should be reconciled or explicitly documented as different (85 vs 90 today is a silent inconsistency a user of both packages trips on). |
| Atomic / safe write | `save` encodes then temp-file+rename (encode.rs:164+) | `safe_output` working-copy + publish-if-smaller (lib.rs:1016, 1133+) | Same idea, different granularity; implementations stay separate internally, concepts documented once. |

### Unique to optimizer (becomes the `optimize` module, unchanged in shape)

- `OptimizerChain` (default 7-tool chain, `empty`, `add_optimizer`, `set_options`, per-tool binary-path setters, `timeout` 60s/tool, `throws`/`on_error` policy, `safe_output`, `optimize` in place / `optimize_to`) — lib.rs:845-1272.
- `Optimizer` (custom tool: name/binary/args/formats/decode_binary), `Tool` enum with upstream default options, `OptimizationReport`/`OptimizerFailure`/`OutputStatus` (skipped-missing-binary and failed-but-continued are first-class report data), `ErrorHandler`.
- Formats manipulation cannot touch: **SVG** (vector, svgo) and **AVIF** (avifdec+avifenc); animated GIF via gifsicle (manipulation decodes first frame only).
- Failure modes with no manipulation analogue: binary missing → skip, non-zero exit → record-and-continue, timeout → kill. Process execution is also a distinct deployment/security surface (binaries must be installed; README apt/npm instructions).

### Unique to image

Everything pixel-level: decode under `Limits`, transforms, effects, watermark, encode/save, EXIF orientation, manager/config/provider. The optimizer never decodes a pixel and has no in-memory API at all — it is file-path in, file-path out.

### Same purpose or genuinely different?

Different *stage*, same *purpose*. Manipulation changes what the image is (dimensions, pixels, format); optimization changes how many bytes the encoded file takes, ideally without changing what it looks like. In a real pipeline they are consecutive steps on the same asset (medialibrary's optimizer hook exists precisely to run after conversions). The optimizer's distinguishing traits — external binaries, skip-on-missing, SVG/AVIF, in-place files — are implementation and deployment properties. Under the binding directive ("KEEP SEPARATE needs proof purposes genuinely differ, not just different implementations"), that is not proof of a different purpose. The historical split mirrors Spatie's `spatie/image` vs `spatie/image-optimizer` — upstream packaging history, which this ecosystem has already overridden once (the spatie-image merge) and explicitly does not copy ("never a provider-named split copied from Laravel PHP history" is the standing bar). The current README line "no `optimize()` — lossless shrinking belongs to `rupirate-image-optimizer`" (rupirate-image/README.md:121) records the old decision, not a purpose proof.

The strongest KEEP-SEPARATE argument is dependency weight, and it is real but solvable — next section. Second strongest: a user who only optimizes should not compile the codec stack. Feature-gating solves that too. What merging must *not* do is invent a pixel-level `Image::optimize()` that pretends the chain operates on decoded images; the chain stays file-based under `rupirate_image::optimize::`.

## 4. Unified API design sketch

### Feature matrix (framework never default; optimizer-only stays light)

```toml
[features]
default = ["manipulate"]
manipulate = ["dep:image"]              # the Image API, manager, config
optimize = ["dep:log"]                  # OptimizerChain etc., no codec stack
laravel = ["dep:laravel-rust", "manipulate"]  # provider registers ImageManager
[dependencies]
image = { version = "0.25", optional = true }
log = { version = "0.4", optional = true }
thiserror = "2"
laravel-rust = { version = "0.4", default-features = false, optional = true }
```

- Plain install (`rupirate-image = "0.5"`): manipulation, framework-free — same as today.
- Optimizer-only: `rupirate-image = { version = "0.5", default-features = false, features = ["optimize"] }` — must be spelled out in the migration guide, because forgetting `default-features = false` silently pulls the codec tree.
- Both: `features = ["optimize"]` on a plain install.
- `laravel` implies `manipulate` (provider needs `ImageManager`); it does **not** imply `optimize`. No optimizer provider/config is invented in this merge (optimizer has none today); env-backed binary paths are a possible later addition, not merge scope.

Module layout: `src/optimize.rs` (or `optimize/` ) gated `#[cfg(feature = "optimize")]`, re-exported as `pub mod optimize`. Shared always-compiled types: `Format`, `ImageError`. Two cfg seams to handle honestly: `Format::from_image_format`/`to_image_format` and `ImageError`'s `image::ImageError` sources exist only under `manipulate` — gate those methods/variant fields, or box the source. `Format::detect` must not depend on `image::guess_format` if it is to work optimize-only; the optimizer's hand-rolled sniffing (plus image's BMP validation) becomes the one implementation, which also removes a hidden coupling.

### Surviving vocabulary (summary of section 2)

Construct `open*`/`from_bytes*`; resize `resize`/`resize_exact`/`resize_width`/`resize_height`/`scale`/`thumbnail`/`cover`/`cover_down`/`pad`/`pad_down`; crop `crop`/`crop_clamped`/`crop_position`/`focal_crop`/`focal_crop_zoom`; `border(size, BorderType, rgb)`; `rotate90/180/270`, `rotate(f32)`, `rotate_on(f32, Option<rgb>)`, `flip_horizontal/vertical`; `grayscale`, `sharpen(sigma, threshold)`; `watermark(mark, WatermarkOptions)`, `watermark_at`; output `encode`/`encode_base64`/`data_url`/`save`/`save_as`/`save_in_place` with quality only inside `Format::Jpeg{quality}`; types `Position` (only), `BorderType`, `WatermarkOptions`, `Format` (superset incl. `Svg`/`Avif`), `ImageError` (superset incl. optimizer variants), `Limits`, `Orientation`, `ImageConfig`, `ImageManager`; optimizer types under `optimize::` (`OptimizerChain`, `Optimizer`, `Tool`, `OptimizationReport`, `OptimizerFailure`, `OutputStatus`, `ErrorHandler`) with `ImageFormat` and `ImageOptimizerError` dead.

### Dependency counts (`cargo tree --offline --edges normal`, unique crate names)

Measured today; "after" is the union arithmetic (optimizer's tree is a subset of image's — `log` and `thiserror` are already in it):

| Install | Unique names incl. self | Excl. self |
|---|---|---|
| `rupirate-image` plain (today) | 87 | 86 |
| `rupirate-image --features laravel` (today) | 341 | 340 |
| `rupirate-image-optimizer` (today) | 8 | 7 |
| Merged, plain (manipulate) | 87 | 86 |
| Merged, plain + `optimize` | 87 | 86 (zero new) |
| Merged, optimize-only (`default-features=false`) | 8 | 7 (identical to today) |
| Merged, `laravel` + `optimize` | 341 | 340 |

So: existing image users pay nothing; optimizer-only users pay nothing **if** they use the documented opt-out; the only regression risk is a migrated optimizer user who adds `features = ["optimize"]` without `default-features = false` and silently goes 8 → 87. The deprecation shim (below) prevents this for shim users by depending on the light configuration itself.

## 5. Breakage, version bumps, removal path

### Version bumps

- `rupirate-image` **0.4.0 → 0.5.0** (0.x minor = breaking): alias removals, signature changes (`watermark`, `border`, `rotate`), `Format` gains variants (breaking for exhaustive matchers despite `Format` not being `non_exhaustive` — consider marking it so now), new `optimize` feature, `manipulate` becomes a default feature (plain-install behaviour unchanged).
- `rupirate-image-optimizer` **0.1.6 → 0.2.0 final deprecation release**, then yank/removal (below). No 0.3, ever.
- `rupirate-spatie-image`: **no new release**. It already points at image 0.4; a 0.2.1 re-exporting 0.5 would just re-export the breakage. It goes straight to yank/removal on the same schedule.
- Facade `rupirate`: `image` feature unchanged in shape (still `dep:rupirate-image` + `laravel`, version req → 0.5); `image_optimizer` feature rewired to `["dep:rupirate-image", "rupirate-image/optimize"]` with `pub use rupirate_image::optimize as image_optimizer;` so facade users' code and feature name keep working through the transition — then the facade feature/module is itself deprecated and removed in the following facade minor, per "deprecated will be removed". Registry entry for `image-optimizer` deleted; `image` entry updated (version 0.5.0, description no longer "read or load… encode or save" dual-vocabulary wording).

### Breakage inventory (who breaks, how badly)

- **Image alias users**: compile errors, all mechanical renames/rewrites (section 2 gives each). Largest rewrites: stateful `quality().format().to_bytes()` chains → `encode(Format::…)`; `fit_mode(Fit::Fill, w, h)` after `background(rgb)` → `pad_down(w, h, rgb)`; `watermark(mark, pos, opacity)` → options builder. Docs/tests carry the dual vocabulary heavily (DOCUMENTATION.md mentions `load` 10×, `read` 23×, `quality` 33×, `fit_mode` 5×…) — docs rewrite is a real chunk of the work, not an afterthought.
- **Optimizer users**: import path change `rupirate_image_optimizer::` → `rupirate_image::optimize::`; `ImageFormat::Webp` → `Format::WebP`, other variants gain/lose nothing; `ImageOptimizerError` matches → `ImageError` variants; Cargo.toml change with the `default-features = false` trap above. Behaviour identical (same tools, defaults, report shape).
- **Shim users** (`rupirate-spatie-image`): already on a deprecated crate; migration is the image rename table.
- **Nobody in-workspace breaks**: no internal dependents; medialibrary's hook is a closure type, unaffected.

### Removal sequence (deprecated = removed, with the crates.io reality stated plainly)

**Crates.io names cannot be deleted.** There is no delete operation for a published crate or version; the name `rupirate-image-optimizer` (and `rupirate-spatie-image`) remains reserved forever, its crates.io page remains, and already-published versions remain downloadable by existing `Cargo.lock` files even after yanking. Yank only prevents *new* version resolution selecting that version. So "removal" means: stop publishing, deprecate loudly, yank, and remove every trace from facade, registry, docs, and the GitHub tree — the registry name itself is permanent.

1. Publish `rupirate-image` **0.5.0** with the unified vocabulary + `optimize` feature. Verify clean installs of all four configurations in the dep table, incl. optimize-only at 8 names.
2. Publish `rupirate-image-optimizer` **0.2.0** as a pure deprecation shim: `#[deprecated] pub use rupirate_image::optimize::*;` plus type aliases `ImageFormat = Format`-equivalents where they can be expressed, depending on `rupirate-image = { version = "0.5", default-features = false, features = ["optimize"] }` so shim users keep the light tree. README becomes the migration guide (exact Cargo.toml, import path, `Webp`→`WebP`, error-type mapping). Same release: facade rewired as above.
3. **Grace period**: one facade release cycle or ~90 days from 0.5.0, whichever is later (proposed; user's call). During grace, shim compiles with deprecation warnings; nothing new is added to it.
4. **Yank**: `cargo yank --version 0.2.0 rupirate-image-optimizer`, then yank the last real release 0.1.6 (and, for a clean removal, the remaining 0.1.x line — existing lockfiles keep building; fresh resolution is forced to migrate, which is the point). Same for `rupirate-spatie-image` 0.2.0 and 0.1.5, whose unified replacement has been live since 0.4.0 — its grace clock can run from the same 0.5.0 date so both removals land together.
5. **Remove from the tree**: delete `rupirate-image-optimizer/` and `deprecation/rupirate-spatie-image/` from the workspace and GitHub, remove facade `image_optimizer` feature/module and registry entry (facade minor bump), remove workspace member entry, update root README/package counts and medialibrary's doc comment to name `rupirate-image`'s `optimize` feature. Crates.io pages for both names stay up forever showing yanked versions — unavoidable, and the final shim README (visible on the yanked 0.2.0 page) is the permanent signpost to `rupirate-image`.

## 6. Recommendation restated

**MERGE-UNIFY.** One package (`rupirate-image` 0.5.0) for the one purpose (preparing images: manipulate + optimize), one vocabulary inside it (~47 alias/dual-vocabulary names removed, unique capabilities kept as methods: `pad_down`, `watermark_at`, `BorderType`, `WatermarkOptions`), optimizer as opt-in `optimize` feature with manipulation as the default feature so no existing user pays extra dependencies, `laravel` still opt-in and never default, and both deprecated names (`rupirate-image-optimizer`, `rupirate-spatie-image`) put on the publish-shim → grace → yank → tree-removal path above, with the permanent crates.io name reservation stated plainly to users in the migration guide.

---

# Audit: rupirate-pdf + rupirate-dompdf + rupirate-pdf-to-text (+ browsershot's role)

Audit only — no code changed. Source, tests, Cargo.toml, README/DOCUMENTATION/CHANGELOG read
firsthand 2026-12-18. Binding directives applied: one unified API vocabulary per purpose
(parallel vocabularies are duplication; unique capabilities become methods/features;
duplicates die); framework integration is NOT a default feature; **one package for one
purpose, deprecated crates get a removal path, not indefinite shims.**

## Verdict: PARTIAL — MERGE-UNIFY generation, KEEP extraction and browsershot separate

- **MERGE-UNIFY `rupirate-dompdf` (0.3.0) into `rupirate-pdf` (0.3.0 → 0.4.0)** as one
  HTML/view → PDF generation crate with engine features `chrome` (headless Chrome via
  `rupirate-browsershot`) and `printpdf` (in-process, no browser), plus opt-in `laravel`.
  Chrome-vs-printpdf is an *implementation* difference, not a purpose difference: both take
  HTML/a MiniJinja view plus paper/orientation/margins/header-footer/metadata and produce
  PDF bytes/save/download/inline. That is exactly the duplication the directive kills.
- **KEEP `rupirate-pdf-to-text` (0.2.0) separate** — extraction is a genuinely different
  purpose (proof in §5), not a different implementation of generation.
- **KEEP `rupirate-browsershot` (0.1.6) separate** — its purpose is headless-Chrome
  capture (screenshots first), not PDF generation (§6). The unified crate's `chrome`
  feature depends on it, exactly as `rupirate-pdf` does today.
- **`rupirate-dompdf` is removed**, not shimmed forever: final deprecation release, then
  yank, then removal from facade/registry/docs/GitHub tree (§8). Crates.io names cannot
  be deleted — stated plainly there.

Net: 4 crates → 3, one per purpose: **generate** (`pdf`), **extract** (`pdf-to-text`),
**capture with Chrome** (`browsershot`).

## 1. Public API surface today (counted from source)

Counts: `pub` types and `pub fn`/methods in `src/*.rs`, excluding `#[cfg(test)]` modules.

| Crate | Version | src lines | pub types | pub fns/methods | Tests (`#[test]`/`#[tokio::test]`) |
|---|---|---|---|---|---|
| rupirate-pdf | 0.3.0 | 2,241 (pdf.rs 1,271, meta.rs 527, page_css.rs 231, commands.rs 101, lib/config/provider 111) | 12 | 69 | 57 (27 unit + 30 integration) |
| rupirate-dompdf | 0.3.0 | 1,270 (dompdf.rs 977, paper.rs 189, rest 104) | 7 | 41 | 14 |
| rupirate-pdf-to-text | 0.2.0 | 1,371 (lib.rs 838, layout.rs 533) | 5 | 37 | 31 |
| rupirate-browsershot | 0.1.6 | 2,021 (single lib.rs) | 4 | 42 | 51 |

**rupirate-pdf** (`src/lib.rs` re-exports 14 names; modules `commands/config/meta/page_css/pdf/provider` are also `pub`):
types `PdfRenderer` (service, 7 methods: `new/from_defaults/html/url/view/chrome_path/paper_size`),
`Pdf` (consuming fluent builder, 38 methods), `PdfSource` (`Html/Url/View`), `Format`
(11 variants, 3 methods), `Orientation`, `Unit` (5 variants), `Margins`, `PdfMetadata`
(8 methods), `PdfError` (15 variants), `PdfConfig` (7 env fields), `PdfServiceProvider`,
plus leaked internals `PrintInjection/page_rule/inject` (page_css.rs) and
`apply_metadata` (meta.rs), consts `PAPER_SIZES/PAGE_NUMBER/TOTAL_PAGES`, free fn
`inlined_image`, console command `pdf:make` (commands.rs). All outputs **async**:
`bytes/save/download/inline/base64`. No Cargo features at all; `laravel-rust 0.4`
(default-features off), `rupirate-browsershot 0.1`, `base64`, `serde`, `serde_json`,
`thiserror`, `tokio(rt,fs)` are unconditional (Cargo.toml:33-39). Note it does **not**
enable laravel-rust's `minijinja` feature (only its dev-dependency does) — view rendering
relies on the host app enabling it.

**rupirate-dompdf** (re-exports 7 names; modules `config/dompdf/paper/provider` pub):
types `Dompdf` (factory service, 5 methods: `new/config/load_html/load_file/load_view`),
`Document` (`&mut self` builder, 21 methods, `set_*` vocabulary), `DocumentMetadata`
(6 methods), `PaperSize` (14 variants, 3 methods), `Orientation` (3 methods),
`DompdfConfig` (5 env fields), `DompdfServiceProvider`. All outputs **sync**:
`render/output/save/download/stream/warnings`. **No error type of its own** — everything
returns `laravel::Result` with stringly `laravel::Error::msg` (dompdf.rs:60,68,349,465…).
No Cargo features; `laravel-rust 0.4` **with `minijinja`**, `printpdf 0.13`
(png/jpeg/gif/webp/bmp), `serde(derive)` unconditional. No standalone entry point:
`Document::new` is private and `Dompdf::new` needs a `DompdfConfig` (a `Section` derive
with no `Default`), so in practice it only works inside a Laravel Rust app — unlike
`Pdf::from_html` which works framework-free in intent (but still drags laravel-rust in).

**rupirate-pdf-to-text** (re-exports 5 types + 3 free fns; `layout` module private):
`Pdf` (loaded document, 29 methods: 8 loaders incl. password/limits variants, `text*` ×9,
`words*` ×3, `metadata*` ×6, `page_count/limits`), `ReadLimits` (6 methods), `Metadata`
(10 pub fields), `Word` (bounding box), `PdfToTextError` (6 variants), free
`extract_text/extract_text_limited/extract_text_with_password`. **Framework-free already**:
only `lopdf 0.42` + `thiserror`. No provider, no config, no paper/margins/header concepts.

**rupirate-browsershot**: `Browsershot` builder (40 methods), `BrowsershotError`,
`OutputKind`, `ScreenshotType`, free `default_chrome_binary/resolve_chrome_binary`.
Framework-free: `thiserror`, `image` (png/jpeg only), `base64`. Screenshots are the
headline (`screenshot/screenshot_bytes/base64_screenshot/window_size/device_scale_factor/
jpeg_quality/hide_scrollbars/body_html/chrome_version`); PDF is 4 of 42 methods
(`pdf/save_pdf/pdf_bytes/base64_pdf`).

Internal consumers: none of the four is depended on by any other rupirate crate except
`rupirate-pdf → rupirate-browsershot` and the facade (`rupirate/Cargo.toml:54,82,83`;
features `dompdf/pdf/pdf_to_text/browsershot`, registry entries `rupirate/src/registry.rs:89,97,125,126`).

## 2. Duplicated vs unique (file-level evidence)

### Duplicated concept, parallel vocabulary — must die in the merge

| Concept | rupirate-pdf | rupirate-dompdf | Evidence |
|---|---|---|---|
| Paper size type | `Format`, 11 variants (A0–A6, Letter, Legal, Tabloid, **Ledger**) | `PaperSize`, 14 variants (same 10 + B4, B5, Executive, Folio; `ledger` is an *alias* of Tabloid) | pdf.rs:84-156; paper.rs:9-90. Dimensions for the 10 shared sizes are byte-identical values (A4 210×297, Letter 215.9×279.4…). `name()` casing differs: `"A4"` vs `"a4"`. **Ledger semantics conflict**: pdf `Ledger` = 431.8×279.4 (landscape Tabloid), dompdf `"ledger"` = Tabloid portrait 279.4×431.8 |
| Orientation | `Orientation::{Portrait,Landscape}`, no helpers | Same enum + `from_name/try_from_name/apply` | pdf.rs:158-162; paper.rs:92-123 |
| Custom paper | `custom_paper_size(w,h,Unit)`, cap 5,080 mm | `set_paper_custom_mm(w,h)`, cap 5,080 mm | pdf.rs:516, validate ~887; dompdf.rs:224, render ~395. Same cap, same validation, two vocabularies |
| Margins | `Margins` struct + `margins()/margins_unit()` + `Unit` | bare tuple `set_margins_mm(t,r,b,l)`, no type | pdf.rs:165-233,534-551; dompdf.rs:232. Same fit-inside-page validation both sides |
| Metadata (write) | `PdfMetadata`: title/author/subject/**keywords: Option\<String\>**/creator/**creation_date**, `is_empty()` | `DocumentMetadata`: same five minus creation_date, **keywords: Vec\<String\>** | meta.rs:15-85; dompdf.rs:101-150. Identical builder-method names, incompatible field types |
| Header/footer | `header_html/footer_html` + `header_view/footer_view` (fixed-position divs, page_css.rs:78-231); `PAGE_NUMBER/TOTAL_PAGES` placeholders that **appear literally** — Chrome CLI cannot substitute them (pdf.rs:235-242) | `set_header_text/set_footer_text` (plain text stamps) + `set_page_numbers(bool)` (real numbers) + `set_skip_first_page_header_footer` | pdf.rs:553-587; dompdf.rs:238-261. Same slot in the document, different payload type and different page-number honesty |
| Sources | `html/url/view` on renderer + `Pdf::from_html/from_url/from_view` | `load_html/load_file/load_view` on factory (+ replace-on-Document) | pdf.rs:322-355,466-481; dompdf.rs:53-72,200-212. View is eager (`laravel::view(...).render()` now, dompdf.rs:69) vs deferred (`PdfSource::View` + serialize-error deferred to render, pdf.rs:333-355) |
| Outputs | `bytes/save→PathBuf/download/inline/base64`, name preset via `.name()` | `render/output` (alias pair!), `save→()`, `download(filename)`, `stream(filename)` | pdf.rs:663-843; dompdf.rs:349-511. `stream`≡`inline`, `output`≡`render`≡`bytes`: three names, one operation |
| HTML size cap | `max_html_bytes`, default 10,000,000, `0` disables | identical semantics/default | config.rs both; pdf.rs:500; dompdf.rs:304 |
| Config/provider | `PdfConfig`/`PdfServiceProvider`, env `PDF_*` (7 fields) | `DompdfConfig`/`DompdfServiceProvider`, env `DOMPDF_*` (5 fields) | config.rs/provider.rs both crates; providers are the same 32-line shape |
| Download filename sanitization | validated name, `InvalidName` error | sanitized silently (quotes/CRLF dropped, RFC 5987) | pdf.rs:670,721; dompdf.rs:481-511 |
| Silent no-ops | `scale/page_ranges/tagged/document_outline` recorded, never applied; for URL sources paper/margins/header/footer also not applied — disclosed via `unsupported_options()` | `set_font_embedding` + `DOMPDF_FONT_EMBEDDING` accepted and ignored (printpdf 0.13 always embeds) | pdf.rs:589-696,739-772; dompdf.rs:280-286, config.rs. Both crates already carry dishonest options; a merge must not multiply them |
| Example views | `resources/views/pdf/{invoice,header}.html` | `resources/views/invoice.html` | shipped in both crates |

The "which one should you use?" boundary notes added 2026-12-15 (both lib.rs, both
READMEs, browsershot's too) describe the split honestly — but under the one-purpose
directive they are documentation of duplication, not a justification for it.

### Unique to Chrome engine (become `chrome`-gated methods/options)
URL source + SSRF guards (`allow_private_network/allow_file_urls/block_domain(s)`,
pdf.rs:624-661), `user_agent/proxy_server`, `chrome_path/no_sandbox/timeout_secs/
virtual_time_budget_ms`, header/footer **HTML and views**, storage `disk()` (laravel),
`inlined_image` data-URI helper, `pdf:make` command, metadata patching by incremental
update on the finished PDF (meta.rs:89+, classic-xref only), `when/unless` builder
conditionals, base64 output, typed `PdfError` incl. browser-failure mapping from
`BrowsershotError` (pdf.rs:49-76).

### Unique to printpdf engine (become `printpdf`-gated methods/options)
No-browser rendering (the whole point), `load_file`, registered assets
`add_image(src,bytes)/add_font(family,bytes)` (dompdf.rs:332-347; remote images never
fetched — no HTTP client in tree), `default_font`, real page numbers + skip-first-page,
header/footer **text**, PDF/A-3 marking `set_pdf_a` (dompdf.rs:321; honestly documented
as unvalidated), renderer `warnings()`, HTML `<title>` → document-title fallback
(dompdf.rs apply_metadata), hostile-HTML guards (512-level nesting cap, image/font
count+byte caps, dompdf.rs:361-385).

### Genuinely conflicting semantics the unified vocabulary must resolve, not paper over
1. **Async vs sync**: pdf outputs are `async` (Chrome on `spawn_blocking`, pdf.rs:774-795);
   dompdf is sync `&mut`. One vocabulary = async outputs for both engines (printpdf
   renders synchronously inside the async fn; see §4 caveat). Dompdf callers gain `.await`.
2. **Builder ownership**: consuming `self` (pdf) vs `&mut self` + `set_*` (dompdf).
   Survivor: consuming fluent (pdf shape); every `set_x` becomes `x`.
3. **Errors**: typed `PdfError` vs `laravel::Result` strings. Survivor: typed `PdfError`
   for both engines (new variants for printpdf render failure and unsupported-for-engine).
4. **Header/footer payload**: HTML (chrome) vs text+page-numbers (printpdf). These are
   not the same capability with two names — neither engine can do the other's. One
   vocabulary with two explicitly-named methods (`header_html` / `header_text`,
   `page_numbers`) and a hard error on the wrong engine (§4), replacing today's silent
   literal `PAGE_NUMBER` and recorded-but-ignored options.
5. **Ledger**: keep both `Tabloid` and `Ledger` as distinct variants (pdf semantics);
   dompdf's `ledger`→Tabloid alias changes page rotation — listed as breakage (§7).

## 3. Dependency counts (cargo tree, unique names, incl. the crate itself)

Method: `cargo tree --offline -p <crate> --edges normal --prefix none`, names deduplicated
(the established method; it reproduces image=87/excel=81 incl. self). Projected rows are
from a scratch crate outside the workspace with exactly the projected dependency set
(offline, same registry cache); the scratch method was validated against the current
crates — isolated `pdf/dompdf/pdf-to-text/browsershot` = 289/345/71/26 incl. the scratch
crate itself, i.e. workspace count + 1, so the two methods are directly comparable.
Note workspace `cargo tree -p printpdf` (183) is inflated by feature unification from
other workspace members and is **not** used; the scratch numbers are the honest
plain-install numbers.

| Install | Unique names | What dominates |
|---|---|---|
| rupirate-pdf plain today | **288** | laravel-rust tree (~275 names) forced on everyone, incl. `Pdf::from_html` standalone users |
| rupirate-dompdf plain today | **344** | laravel-rust (~277) + printpdf/azul-layout/fontconfig/image/lopdf-0.47 |
| rupirate-pdf-to-text plain | **70** | lopdf 0.42; framework-free |
| rupirate-browsershot plain | **25** | image (png/jpeg), base64, thiserror; framework-free |
| **Unified pdf, plain (default = [])** | **14** | thiserror + serde + serde_json core only — types/builder, no engine, no framework |
| Unified pdf `+chrome` | **35** | + browsershot (25-name tree) + tokio(rt,fs) + base64 |
| Unified pdf `+printpdf` | **125** | printpdf engine is heavy even framework-free (azul-layout, rust-fontconfig, image formats, lopdf 0.47) — feature-gating it is essential |
| Unified pdf `+chrome+printpdf` | **128** | both engines share most of the tree; second engine is nearly free once printpdf is in |
| Unified pdf `+chrome+laravel` | ≈288 | same dep set as today's rupirate-pdf — facade users see no change |
| Unified pdf `+printpdf+laravel` | ≈344 | same dep set as today's rupirate-dompdf (+serde_json, already in laravel tree) |
| (Hypothetical) unified `+extract` only | 75 | lopdf 0.42 — vs 70 for pdf-to-text standalone today |
| (Hypothetical) `+printpdf+extract` | 137 | **two lopdf versions in one tree** (0.42 for extraction, 0.47 inside printpdf) |

Conclusions: (a) yes, one crate with engine features unifies generation **without**
forcing Chrome or printpdf deps on anyone — plain install drops from 288/344 to 14, and
each engine is pay-only-if-enabled; (b) the single biggest win is not the merge itself
but making `laravel` opt-in, which both generation crates violate today; (c) printpdf's
125-name tree is the reason `default` must be `[]`, not `["printpdf"]`, and why the
facade must not enable both engines by default (§4).

## 4. Unified API design sketch (rupirate-pdf 0.4.0)

One vocabulary, survivor names from `rupirate-pdf`; `Dompdf`/`Document`/`DocumentMetadata`/
`Format`/`set_*`/`stream`/`output` die. Framework-free core; `laravel` feature adds
provider/config-section/view/download/inline/disk/command (image/excel precedent:
plain `ImageConfig` struct + `#[cfg_attr(feature="laravel", derive(Section))]`,
`rupirate-image/src/config.rs:15`; facade re-enables `laravel`).

```toml
[features]
default = []                       # plain install: 14 names, no engine, no framework
chrome   = ["dep:rupirate-browsershot", "dep:tokio", "dep:base64"]
printpdf = ["dep:printpdf"]        # png/jpeg/gif/webp/bmp as today
laravel  = ["dep:laravel-rust"]    # laravel-rust with minijinja (dompdf's setting wins)
# no `all` feature (facade rule)
```

```rust
pub enum Engine { #[cfg(feature="chrome")] Chrome, #[cfg(feature="printpdf")] PrintPdf }

PdfRenderer::new(config) / PdfRenderer::from_defaults()     // service, as today
renderer.html(s) / renderer.url(s) / renderer.file(path)   // file: dompdf's load_file, both engines
renderer.view(name, data)                                   // laravel feature only
Pdf::from_html / from_url / from_file                       // standalone, framework-free

pdf.engine(Engine::PrintPdf)                                // per-document; default from config
   .paper_size("A4") / .paper(PaperSize::A4)                // ONE paper type (below)
   .custom_paper_size(w, h, Unit::Millimeter)
   .orientation(Orientation::Landscape) / .landscape(true)
   .margins(Margins::all(15.0)) / .margins_unit(...)
   .header_html(..) / .footer_html(..)                      // chrome
   .header_view(..) / .footer_view(..)                      // chrome + laravel
   .header_text(..) / .footer_text(..)                      // printpdf
   .page_numbers(true).skip_first_page_header_footer(true)  // printpdf (real numbers)
   .metadata(PdfMetadata::new().title(..).keywords(["a","b"]))  // ONE metadata type
   .max_html_bytes(n).name("invoice.pdf").when(..).unless(..)
   // chrome options: chrome_path/no_sandbox/timeout_secs/virtual_time_budget_ms/
   //   allow_private_network/allow_file_urls/user_agent/proxy_server/block_domain(s)
   // printpdf options: add_image/add_font/default_font/pdf_a(true)
   .bytes().await / .save(path).await / .base64().await     // async, both engines
   .download().await / .inline().await                      // laravel feature
   .bytes_with_warnings().await                             // printpdf warnings, no &mut state
```

Design rules that keep it honest:
- **One `PaperSize`** (dompdf's name and 14 variants + pdf's distinct `Ledger` = 15),
  `from_name` case-insensitive accepting both crates' aliases (`us-letter`, `ledger`→
  `Ledger`), `name()` canonical `"A4"` casing, `dimensions_mm()`. `Format` and
  `PAPER_SIZES` die (or `PAPER_SIZES` survives as `PaperSize::ALL` — pick one).
  `Orientation` keeps dompdf's `from_name/try_from_name/apply`. `Margins`+`Unit` keep
  pdf's typed shape; dompdf's tuple dies.
- **One `PdfMetadata`**: title/author/subject/creator/creation_date `Option<String>`,
  `keywords: Vec<String>` (dompdf shape; chrome patcher joins with `", "`). HTML
  `<title>` fallback (printpdf behaviour) applies on both engines. Chrome applies via
  existing incremental-update patcher (meta.rs moves over unchanged); printpdf via
  info dictionary. `DocumentMetadata` dies.
- **Wrong-engine options are errors, not silent no-ops**: `PdfError::UnsupportedForEngine
  { option, engine }` at `bytes()` validation — e.g. `url()` source, `header_html`,
  SSRF guards on printpdf; `header_text`, `page_numbers`, `add_font`, `pdf_a` on chrome.
  This replaces `unsupported_options()` + recorded-but-ignored `scale/page_ranges/
  tagged/document_outline` (dropped until an engine can actually do them — breakage,
  §7), the literal `PAGE_NUMBER/TOTAL_PAGES` placeholders (dropped), and dompdf's
  ignored `set_font_embedding` (dropped). If a future Chrome driver (CDP) can do page
  numbers/scale, they return as real methods.
- **Engine selection**: `PdfConfig.engine` (env `PDF_ENGINE=chrome|printpdf`, default
  chrome when compiled, else printpdf) + per-document `.engine(..)`. Naming an engine
  that isn't compiled in is a render-time `PdfError`, never a panic. With neither engine
  feature, the crate still compiles (types/config/builder) and `bytes()` errors
  `PdfError::NoEngine` — same shape as socialite-providers refusing to boot with no
  driver, but at render time.
- **Async everywhere**: printpdf render is CPU-bound sync work inside an async fn and
  will block the executor thread (dompdf today blocks the handler the same way, so no
  regression; document it, recommend `spawn_blocking` in hot paths). `tokio` is only a
  `chrome`-feature dep (for `spawn_blocking` + async fs), so printpdf-only installs
  don't pay for it.
- **Config**: one `PdfConfig`, env `PDF_*` (pdf's names survive): `PDF_ENGINE`,
  `PDF_CHROME_PATH`, `PDF_PAPER_SIZE`, `PDF_LANDSCAPE`, `PDF_TIMEOUT_SECS`,
  `PDF_VIRTUAL_TIME_BUDGET_MS`, `PDF_NO_SANDBOX`, `PDF_MAX_HTML_BYTES`,
  `PDF_DEFAULT_FONT` (printpdf). `DOMPDF_*` names die with a mapping table in the
  migration doc (`DOMPDF_PAPER→PDF_PAPER_SIZE`, `DOMPDF_ORIENTATION→PDF_LANDSCAPE`,
  `DOMPDF_DEFAULT_FONT→PDF_DEFAULT_FONT`, `DOMPDF_MAX_HTML_BYTES→PDF_MAX_HTML_BYTES`,
  `DOMPDF_FONT_EMBEDDING`→dropped). Plain struct + `Default` framework-free;
  `Section` derive under `laravel`.
- **Facade**: `pdf = ["dep:rupirate-pdf", "rupirate-pdf/chrome", "rupirate-pdf/laravel"]`
  preserves today's facade DX exactly (Chrome default engine, provider registered).
  New facade feature `pdf_printpdf = ["dep:rupirate-pdf", "rupirate-pdf/printpdf",
  "rupirate-pdf/laravel"]` for the no-browser path — enabling both engines in the
  facade `pdf` feature would force the 125-name printpdf tree on every facade pdf user
  for a capability most won't call. Registry/CLI: `dompdf` entry removed, `pdf` entry
  description becomes engine-neutral, `pdf-printpdf` entry added. Facade 0.4.0 → 0.5.0
  (feature removal is breaking).
- **Internals stop leaking**: `page_css`/`meta` become private modules (today
  `PrintInjection/page_rule/inject/apply_metadata` are pub surface nobody should depend
  on); `commands` stays pub under `laravel` (`pdf:make` gains `--engine`).
- Tests: pdf's 57 + dompdf's 14 move over, re-pointed at the unified builder; engine
  tests cfg-gated per feature; the stub-Chrome harness (tests/stub_chrome.rs, 23 tests)
  carries over unchanged. Add capability-matrix tests: every option × wrong engine errors.

## 5. Extraction: different purpose — keep `rupirate-pdf-to-text` separate

Proof it is not the same purpose with a different implementation:
- **Opposite direction, disjoint inputs/outputs**: generation consumes HTML/view/URL and
  emits PDF bytes; extraction consumes an existing PDF (path/bytes, possibly encrypted,
  possibly hostile) and emits text/words/metadata. No shared builder state exists to unify.
- **Zero shared vocabulary**: extraction has no paper, margins, orientation, header/footer,
  engine, or config; generation has no password, page-range extraction, layout
  re-assembly, word bounding boxes, or `ReadLimits`. The only overlap is metadata *field
  names* — and even there the shapes differ on purpose (write-side builder vs read-side
  `Metadata` with producer/modification_date/page_count/version, lib.rs:176-198).
  Shared code between the crates today: none.
- **Name collision inside one crate**: both define the headline type `Pdf` — generator
  builder vs loaded document. An `extract` feature forces `pdf::extract::Pdf` next to
  `pdf::Pdf`, two types one name apart in one crate: worse DX than two crates, and a
  parallel vocabulary of exactly the kind the directive bans.
- **Different trust boundary**: extraction parses untrusted files (password handling,
  `ReadLimits::untrusted()`, layout-parser hardening); generation renders trusted HTML.
  Keeping the parser in its own crate keeps its audit surface and its `lopdf` version
  independent — merging would put **two lopdf versions** (0.42 extraction, 0.47 inside
  printpdf) in one tree (137 names, §3) and couple extraction's security updates to
  printpdf's release cadence.
- **Already framework-free and right-sized**: 70 names, no provider/config; as a feature
  it would cost 75 and gain the user nothing (no shared types to reuse).
- Upstream shape agrees (Spatie `pdf-to-text` is its own package), but that is
  corroboration, not the argument; the four points above stand without it.

Boundary wording (replace the current which-one notes in pdf/pdf-to-text lib.rs + READMEs):
> `rupirate-pdf` **generates** PDFs from HTML, a view, or a URL (Chrome or printpdf
> engine). `rupirate-pdf-to-text` does the opposite job: it **extracts** text, layout,
> word positions, and metadata from PDFs that already exist. They share no API because
> they share no task; depend on the one whose direction you need, or both.

## 6. Browsershot: different purpose — keep separate, stays the chrome engine's dep

`rupirate-browsershot`'s purpose is driving headless Chrome to capture pages:
screenshots (PNG/JPEG, viewport, device scale, scrollbars, delay), DOM dump
(`body_html`), Chrome version probe, raw-flag escape hatch with capture-flag protection.
PDF output is 4 of its 42 public methods. Folding it into `rupirate-pdf` would either
bury screenshot vocabulary inside a PDF crate (wrong purpose, undiscoverable) or force
the screenshot API to be re-exported as a parallel module — the duplication pattern
again. It is also already framework-free and small (25 names), and `rupirate-pdf`'s
`chrome` feature depending on it is the same internal-dependency shape as today
(facade users never see it unless they enable the `browsershot` facade feature for
screenshots). No version change needed; docs-only boundary note update (0.1.7 if a
release is wanted for the wording):

> `rupirate-browsershot` is the low-level headless-Chrome capture engine: screenshots
> and PDFs you drive yourself. `rupirate-pdf` builds on it (its `chrome` feature) with
> a document-shaped builder — paper, margins, headers/footers, metadata — and adds a
> no-browser `printpdf` engine. Use browsershot for screenshots; use pdf for documents.

## 7. Breakage and migration (all in one breaking wave)

`rupirate-pdf` 0.3.0 → **0.4.0** (pre-1.0 minor = breaking):
- Plain install no longer includes Chrome engine or Laravel integration:
  `rupirate-pdf = "0.4"` alone renders nothing; direct users add
  `features = ["chrome", "laravel"]` (or `printpdf`). Facade users unaffected
  (`pdf` facade feature enables both, §4).
- `Format` → `PaperSize` (variants superset; `Ledger` kept distinct), `format()` →
  `paper()`, `meta()` → `metadata()`, `PdfMetadata.keywords` `Option<String>` →
  `Vec<String>`, `PAGE_NUMBER/TOTAL_PAGES` consts removed, `scale/page_ranges/tagged/
  document_outline/unsupported_options` removed (were no-ops), `page_css`/`meta`
  modules private, wrong-engine options now error instead of being silently ignored
  (URL-source paper/margins/header/footer on chrome included).

`rupirate-dompdf` users migrate to `rupirate-pdf` with `printpdf` feature (facade:
`dompdf` feature → `pdf_printpdf`):
- `Dompdf::load_html/load_view/load_file` → `PdfRenderer::html/view/file` (or
  `Pdf::from_html/from_file` standalone — new capability, dompdf had none);
  `Document` consuming builder: `set_paper(p,o)` → `paper(p).orientation(o)`,
  `set_paper_by_name` → `paper_size(name)`, `set_paper_custom_mm` →
  `custom_paper_size(w,h,Unit::Millimeter)`, `set_margins_mm` → `margins(Margins{..})`,
  `set_header_text/set_footer_text/set_page_numbers/set_skip_first_page_header_footer`
  → same names minus `set_`, `set_metadata(DocumentMetadata)` →
  `metadata(PdfMetadata)`, `set_default_font/set_pdf_a/add_image/add_font` → minus
  `set_`, `set_max_html_bytes` → `max_html_bytes`, `set_warnings` → dropped
  (`bytes_with_warnings()`), `set_font_embedding` → dropped (was a no-op),
  `render()/output()` → `bytes().await`, `save()` → `save().await` (now returns
  `PathBuf`), `download(name)` → `name(name).download().await`, `stream(name)` →
  `name(name).inline().await`, `warnings()` → `bytes_with_warnings().await`.
- Errors: `laravel::Result` → `Result<_, PdfError>` (handlers using `?` into
  `laravel::Result` need `PdfError: Into<laravel::Error>` — provide that impl under
  the `laravel` feature so `?` keeps working).
- Behaviour deltas to call out in the migration doc: `ledger` now means Ledger
  (rotated vs dompdf's Tabloid alias); unknown paper/orientation names now error
  instead of silently keeping current values (`set_paper_by_name` semantics die);
  `DOMPDF_*` env vars renamed (§4); outputs are async.

Facade `rupirate` 0.4.0 → **0.5.0**: `dompdf` feature/module removed, `pdf` feature
re-pointed at `rupirate-pdf/chrome+laravel`, `pdf_printpdf` feature added, registry
entries updated. `pdf_to_text`/`browsershot` facade features unchanged.
`rupirate-pdf-to-text` and `rupirate-browsershot`: no API change (optional docs-only
patch releases for boundary wording: 0.2.1 / 0.1.7).

## 8. Removal path for rupirate-dompdf (deprecated will be removed)

Plain fact first: **a crates.io name cannot be deleted.** `rupirate-dompdf` will exist
on crates.io forever; what removal means is: no new versions, all versions yanked so
nothing new can resolve them, and the crate gone from the facade, registry, docs, and
GitHub tree. Yanked versions remain downloadable for existing `Cargo.lock` builds —
yanking breaks new resolution, not existing locked builds — which is what makes the
sequence safe.

1. **T0 — ship the replacement and the deprecation notice together.**
   `rupirate-pdf` 0.4.0 (unified) and facade 0.5.0 publish first. Then
   `rupirate-dompdf` **0.4.0, the final release**: same code as 0.3.0 plus
   `#[deprecated]` on every public type/method pointing at `rupirate-pdf`'s `printpdf`
   feature, README/lib docs replaced with the migration table (§7). It does **not**
   depend on the new `rupirate-pdf` — a re-export/adapter shim would keep the parallel
   `Dompdf/Document/set_*` vocabulary alive inside the survivor's dependency graph,
   which is what is being removed. (This differs from the simple-excel/spatie-image
   shims, which re-export an unchanged API; here the API itself is unified away, so an
   honest deprecation release beats a fake-compatible shim.)
2. **T0 — remove from the living tree.** Facade `dompdf` feature/module/registry entry
   gone in 0.5.0 (above); workspace member `rupirate-dompdf` deleted from the GitHub
   tree (the final-release source is preserved by the crates.io upload and git
   history); root README/package lists/docs updated; `deprecation/` gets **no** new
   long-lived shim directory for dompdf.
3. **T0 + grace (recommend 90 days, or the next facade minor, whichever is later) —
   yank.** Yank `rupirate-dompdf` 0.4.0 and every earlier version. Not at T0: facade
   0.4.0's `dompdf` feature resolves `rupirate-dompdf 0.3`, and yanking 0.3 immediately
   would break new resolutions of the still-current facade for users who haven't
   upgraded — the grace period is for them, not for the crate. After the yank, new
   `cargo add rupirate-dompdf` fails, existing lockfiles keep building, and the
   crates.io page stands as a tombstone pointing (via the 0.4.0 README) at
   `rupirate-pdf`.
4. **No name reuse, no transfer.** The name stays parked under the same owner;
   nothing else is ever published under it.

Same sequence is the template for any future merged-away crate in this program.

## 9. Recommendation restated

**PARTIAL**: merge-unify `dompdf` into `pdf` (one generation package, `chrome`/`printpdf`
engine features, `laravel` opt-in, default `[]`, plain install 288/344 → 14 names,
+chrome 35, +printpdf 125, both 128); keep `pdf-to-text` (extraction ≠ generation:
opposite direction, zero shared vocabulary, `Pdf` name collision, untrusted-parser
boundary, dual-lopdf cost) and `browsershot` (Chrome capture ≠ PDF generation;
screenshots are its purpose) as their own packages with the boundary wording in §5–6;
remove `rupirate-dompdf` via final deprecation release → facade/tree removal → yank
after grace, accepting the crates.io name itself can never be deleted.

---

# Audit: Mailcoach — mailer vs SDK vs newsletter driver

Audit only; no code changed. Source read: all `src/`, `Cargo.toml`, READMEs/changelogs of
`rupirate-mailcoach-mailer` 0.3.0, `rupirate-mailcoach-sdk` 0.3.0, `rupirate-newsletter` 0.1.0
(driver + shared driver core/transport), plus facade wiring (`rupirate/Cargo.toml`, `src/lib.rs`,
`src/registry.rs`). Binding directive applied: **one package for one purpose; deprecated crates
are removed, not shimmed indefinitely.**

## Verdict

**MERGE-UNIFY into `rupirate-mailcoach-sdk`** (survivor), mail transport behind a non-default
`mailer` feature. **`rupirate-mailcoach-mailer` is deprecated and removed** (sequence below).
**Newsletter's Mailcoach driver stays in `rupirate-newsletter` and does not depend on the SDK** —
its purpose genuinely differs (proof in §5), it is not merely a different implementation.

Why this is one purpose, not two: the SDK already contains the mailer's entire purpose.
`Mailcoach::send_transaction_mail` (`rupirate-mailcoach-sdk/src/client.rs:1067`) posts to the
same `transactional-mails/send` endpoint the mailer exists for
(`rupirate-mailcoach-mailer/src/transport.rs:365`). The mailer is a framework-mail adapter over
one SDK endpoint, not a distinct product. Two crates = two configs, two providers, two endpoint
normalizers, two token checks, two error parsers for one Mailcoach account (details §3).
DEPEND-INTERNALLY (mailer crate kept, depending on SDK) was rejected: it fixes code duplication
but keeps two packages, two providers, two config vocabularies for one purpose, which the
directive forbids. It also doesn't work as-is (§4).

## 1. Public API surface (counted from source)

### rupirate-mailcoach-mailer 0.3.0 — 1,063 src lines, 6 pub modules
- Root exports: **5 types** (`MailcoachMailerConfig`, `MailcoachOptions`, `PayloadParts`,
  `MailcoachMailerServiceProvider`, `MailcoachTransport`), **3 free fns** (`build_payload`
  [deprecated since 0.3.0], `build_payload_from`, `format_address`), **6 consts**
  (`MAX_REPLACEMENTS`, `MAX_REPLACEMENTS_BYTES`, `MAX_ATTACHMENTS_BYTES`, `DEFAULT_TIMEOUT`,
  `MAX_ADDRESSES`, `MAX_TIMEOUT`).
- Methods: `MailcoachTransport` 4 (`new`, `with_timeout`, `timeout`, `endpoint`) + framework
  `Transport::send`; `MailcoachOptions` 6 (`new`, `replacement`, `mailer`, `fake`, `store`,
  `validate`). Plus 1 console command (`mailcoach-mailer:send-test`, `src/commands.rs`).
- Direct deps (5): `laravel-rust 0.4` (default-features=false), `serde`, `serde_json`,
  `base64`, `url`. No features. Does not depend on the SDK.

### rupirate-mailcoach-sdk 0.3.0 — 2,618 src lines, 8 pub modules
- Root exports: **35 types** — `Mailcoach` client, **7 concept types** (`Lists`, `Subscribers`,
  `Campaigns`, `Templates`, `AutomationMails`, `Automations`, `Transactional`),
  `MailcoachSdkConfig`, `MailcoachSdkServiceProvider`, `ListOptions`, `CreateSubscriber`,
  `CreateCampaign`, **16 resource types** (`EmailList`, `Subscriber`, `Campaign`, `Tag`,
  `Template`, `AutomationMail`, `TransactionalMail`, `TransactionalMailTemplate`,
  `CampaignOpen/Click/Unsubscribe/Bounce`, `Paginated`, `Links`, `Meta`, `Single`),
  **6 error types** (`Error`, `ConfigError`, `ApiError`, `ApiErrorKind`, `DecodeError`,
  `RetryAfter`); 1 const (`MAX_TIMEOUT`).
- Methods: `Mailcoach` **70 pub fns** (58 async): 5 construction/accessors
  (`new/try_new/with_timeout/endpoint/timeout`), 7 concept accessors (`lists_api()` …),
  6 custom-endpoint (`request/get/post/put/patch/delete`), 2 pagination
  (`next_page/previous_page`), **50 flat resource methods**. Concepts add **50 delegating
  async methods** mirroring those 50 exactly. `CreateSubscriber`/`CreateCampaign` 17 builder
  fns, `ListOptions` 5, resources 6, error 3.
- Direct deps (6): `laravel-rust 0.4` (default-features=false), `serde`, `serde_json`, `url`,
  `thiserror`, `httpdate`. No features.

### rupirate-newsletter Mailcoach driver — `src/drivers/mailcoach.rs`, 478 lines
- 1 type (`drivers::Mailcoach`, re-exported at root under feature `mailcoach`, on by default),
  3 pub fns (`new`, `with_transport`, `with_timeout`), 7 `NewsletterDriver` trait methods
  (`subscribe`, `unsubscribe`, `get_subscriber`, `add_tags`, `remove_tags`,
  `delete_subscriber`, `lists`). Config via `NewsletterConfig`
  (`NEWSLETTER_PROVIDER/API_KEY/LIST/ENDPOINT`), not `MAILCOACH_*`.
- Direct deps: `laravel-rust`, `serde`, `serde_json` (+ optional `md-5`/`base64` for Mailchimp
  only; `mailcoach = []` feature adds nothing).

## 2. What is unique (must survive the merge)

Mailer-only, no SDK equivalent:
- Framework mail integration: `Transport::send` over a rendered `Email` — address formatting
  (`src/payload.rs`), header/tag refusal, recipient/address caps, template-vs-body rule
  (`transport.rs` send impl), attachment reading + base64 + 25 MiB cap + inline `content_id`
  (`encode_attachments`), `MailcoachOptions` as a `TransportOption`, the send-test command,
  provider registering the `mailcoach` mailer driver.
- Send-result semantics: extracts the message UUID into `SentMessage`, treats 204/empty body
  (`store: false`) as accepted-without-UUID, ignores bodies >1 MiB / implausible UUIDs.
- Queue error semantics: keeps the framework HTTP error as the `laravel::Error` source via
  `ensure_successful()` (`transport.rs:381`) so the queue classifies 4xx (except 408/409/429)
  as permanent rejection; server message attached as context.
- Domain-style config: bare `MAILCOACH_DOMAIN` host (scheme/path stripped, punycoded, port
  kept, `normalize_domain` transport.rs:185) and `MAILCOACH_API_BASE_URL` path-prefix form.

SDK-only: everything else — lists/tags/subscribers/campaigns+stats/templates/automations/
transactional log+templates, pagination with same-origin link validation, custom endpoints,
typed errors with `Retry-After`, `ListOptions`, typed create builders, identifier traversal
checks. None of this is in the mailer.

## 3. Duplicated code / vocabulary (file evidence)

Same concept implemented twice, in both crates:

| Concept | Mailer | SDK |
|---|---|---|
| Token validation (empty / whitespace / control) | `check_token`, transport.rs:168 | `Mailcoach::check_token`, client.rs:164 — same rules |
| Base-URL validation (http(s), host, no creds/query/fragment, never echo value) | `normalize_base_url`, transport.rs:226 | `normalize_endpoint`, client.rs:136 — same checks; SDK additionally appends `/api`, mailer appends `/api/transactional-mails/send` (and would double `/api` if base already ends in it) |
| Timeout policy | `DEFAULT_TIMEOUT` 30s (transport.rs:44), `MAX_TIMEOUT` 600s clamp (:50, :93), zero rejected at send | 30s (`error.rs:332`, crate-private), `MAX_TIMEOUT` 600s clamp (client.rs:36, :102), zero rejected at `try_new` |
| Timeout→framework span conversion | `timeout_span`, transport.rs:117 | `timeout_span`, client.rs:251 — identical body incl. 1ms clamp comment |
| HTTP send chain | `client::post(url).token(..).accept_json().json(..).total_timeout(..).configure_transport(redirect none)` transport.rs:365 | `send_request`, client.rs:273 — same chain for every verb |
| API error parsing (`message` + `errors{field:[..]}`, canonical-reason fallback, 500-char cap, control chars→space) | `rejection_message`, transport.rs:252 | `ApiError::from_response` + `clean_message`, error.rs:220/:340 — same parsing and cleaning; SDK additionally caps stored body 64 KiB, fields 50×20, parses `Retry-After` |
| Config section + redacted `Debug` | `MailcoachMailerConfig`, config.rs (46 lines) | `MailcoachSdkConfig`, config.rs (40 lines) — same `MAILCOACH_API_TOKEN` + `MAILCOACH_TIMEOUT_SECONDS` env names; endpoint env differs (`MAILCOACH_DOMAIN`/`MAILCOACH_API_BASE_URL` vs `MAILCOACH_URL`), so installing both means configuring the same account twice, inconsistently |
| Service provider skeleton | provider.rs (50 lines) | provider.rs (45 lines) — `config.discover` + register + command discovery, twice |
| Response-size cap | 1 MiB, over-cap = ignore body (transport.rs:52) | 16 MiB, over-cap = `DecodeError` (client.rs:39) — same concept, divergent policy |
| No-retry / no-redirect rationale | lib.rs + transport.rs docs | client.rs docs — same policy, stated twice |

Also a parallel vocabulary **inside** the SDK: the 50 flat resource methods on `Mailcoach` and
the 50 concept-accessor methods (`concepts.rs`, added 0.3.0) are two names for every operation
("one implementation, two ways to reach it" — concepts.rs module doc). Under the
one-vocabulary directive one of these must die; see §6.

## 4. Why the mailer cannot simply call the SDK today

`send_transaction_mail(fields) -> Result<(), Error>` (client.rs:1067) goes through `act()`
(client.rs:405), which discards the response body and maps non-2xx to typed `ApiError`. Using
it from the transport would lose (a) the message UUID, (b) the 204/empty-body distinction, and
(c) the framework HTTP error as source that queue permanent-vs-retry classification depends
on. Endpoint semantics also differ (bare domain, path prefix). So the merge needs one internal
client primitive, not a call to the public method — which is an argument for one crate (the
primitive can stay `pub(crate)`) over DEPEND-INTERNALLY (it would have to become public API).

## 5. Newsletter driver: duplicated endpoints, different purpose — keep, don't depend

Duplication is real but shallow. All 6 endpoint shapes in `drivers/mailcoach.rs` exist in the
SDK: `POST email-lists/{id}/subscribers` (:305; SDK `create_subscriber`),
`GET email-lists/{id}/subscribers?filter[email]=` (:148; SDK `find_by_email`),
`POST subscribers/{uuid}/unsubscribe` (:344), `DELETE subscribers/{uuid}` (:397),
`POST|DELETE subscribers/{uuid}/tags` (:470; SDK `add_tags`/`remove_tags`),
`GET email-lists` (:413). It also has a **third** `normalize_base_url` (:187, hand-rolled, no
`url` crate) and builds its own `Authorization: Bearer` header (:78).

But the purpose differs in kind, and depending on the SDK would break newsletter invariants:
- **Purpose**: provider-agnostic list membership with consent semantics (double opt-in stays
  `Pending`, unsupported features fail closed, unsubscribe idempotent and never deletes,
  returned-email verification before acting on a UUID, status mapping) across 4 providers
  behind one API. The SDK is Mailcoach's full REST surface with Mailcoach's own semantics
  (e.g. `find_by_email` takes the first match unverified; `unsubscribe_email` posts directly).
  Removing the driver would amputate a provider from newsletter; absorbing newsletter into the
  SDK is nonsense (Mailchimp/Brevo/MailerLite are not Mailcoach).
- **Transport injection**: newsletter drivers run over `NewsletterTransport` with a recording
  `NewsletterFake` (`src/transport.rs`); the SDK hardwires the framework HTTP client. Depending
  on the SDK deletes the fake for the Mailcoach driver only — a parallel test vocabulary.
- **Stricter endpoint policy**: newsletter requires https (http only for loopback), refuses
  cloud-metadata hosts and single-label hosts (`mailcoach.rs:187`); the SDK allows plain http
  to any host (self-hosted/internal installs). The SDK policy is correct for an API client and
  wrong for newsletter's SSRF posture; unifying means weakening one.
- **Error vocabulary**: newsletter errors never echo provider bodies (`DriverCore::execute`,
  drivers/mod.rs:159; sanitized machine code only, 256 KiB cap, 10s default/60s max timeout);
  SDK `ApiError` deliberately carries message, field errors, and raw body. Mapping SDK errors
  into `NewsletterError` would re-implement the mapping layer the dependency was meant to save.
- The genuinely shared part is already shared: HTTP execution, status mapping, JSON-object
  parsing live in `DriverCore`/`FrameworkTransport` for all four drivers. The Mailcoach-specific
  remainder (endpoint strings, body shapes, subscriber parsing, endpoint validation) is most of
  the 478 lines and is consent/verification logic, not HTTP plumbing.
- Docs already state the boundary correctly (`newsletter/src/lib.rs`, `drivers/mailcoach.rs`
  header: membership here, campaigns/templates/automations/transactional in the SDK). Only the
  name collision `newsletter::Mailcoach` vs `sdk::Mailcoach` needs the existing cross-pointers.

Revisit only if the SDK ever gains transport injection + a strict-endpoint mode; then the
driver could delegate endpoint calls while keeping consent logic. Not now.

## 6. Unified design sketch (survivor: `rupirate-mailcoach-sdk`)

One crate, one client, one config, one provider, one error vocabulary.

```toml
[features]
default = []                       # API client; plain install unchanged for SDK users
mailer = ["dep:base64"]            # framework mail transport (NOT default)

[dependencies]
laravel-rust = { version = "0.4", default-features = false }
serde, serde_json, url, thiserror, httpdate   # as today
base64 = { version = "0.22", optional = true }
```

Honesty note on "framework integration not a default feature": neither crate has a
framework-free core today — the SDK's transport *is* `laravel::http::client`, its config a
framework `Section`, and the mail transport is a framework `Transport` impl by definition.
Gating the whole framework behind a feature would require rewriting the client on a direct
HTTP stack (new deps, new auth/redirect/timeout code) — not justified by this merge and not
proposed. What the gate does achieve: SDK-only users compile zero mail-transport code, and
the added framework-mail integration is opt-in, matching the merged image/excel precedent in
spirit. If a framework-free core is ever wanted, it is a separate program for the whole
ecosystem, not this merge.

Structure:
- `client.rs` keeps the single HTTP core: `check_token`, `normalize_endpoint` (extended to
  accept the mailer's two legacy forms — bare domain → `https://{host}/api`, base URL with
  path prefix → `{prefix}/api`, fixing the mailer's `/api/api` double-append), `timeout_span`,
  `send_request`, `ApiError::from_response`/`clean_message` as the only error parser.
- New `pub(crate)` primitive, e.g. `Mailcoach::post_transactional(payload) -> Result<Response, Error>`
  (or returning the raw response), used by both public `send_transaction_mail` and the
  transport. Transport keeps its own `ensure_successful()` wrapping so the framework HTTP
  error stays the queue-visible source, and its UUID/204 handling. `rejection_message` dies;
  its text comes from `ApiError` formatting.
- `#[cfg(feature = "mailer")] pub mod mailer` (or `transport`/`options`/`payload`/`commands`
  modules gated as a group): `MailcoachTransport`, `MailcoachOptions`, `PayloadParts`,
  `build_payload_from`, `format_address`, caps, send-test command — moved verbatim where
  possible, re-exported at root under the feature. Deprecated 9-arg `build_payload` is **not**
  carried over (already deprecated in 0.3.0; removal is the point).
- One config: `MailcoachConfig { url, domain, api_base_url, token, timeout_secs }` resolving
  precedence `api_base_url` > `url` > `domain`, so existing `MAILCOACH_DOMAIN` /
  `MAILCOACH_API_BASE_URL` / `MAILCOACH_URL` deployments all keep working in 0.4.0; legacy
  endpoint fields documented deprecated, removed in 0.5.0 leaving `MAILCOACH_URL` only.
  `MailcoachSdkConfig`/`MailcoachMailerConfig` do not both survive (see §7).
- One provider: `MailcoachServiceProvider` registers the `Mailcoach` singleton and, with
  `mailer`, the `mailcoach` mailer driver + command discovery.
- One method vocabulary: deprecate the 50 flat resource methods in 0.4.0 in favour of the
  concept accessors (`lists_api()` etc., the grouped shape added in 0.3.0), remove in 0.5.0.
  Construction, custom-endpoint verbs, and pagination stay on `Mailcoach`. This is a real
  break for SDK users and should be called out as its own line item — but bundling it with
  the merge means one breaking release, not two. (If the user prefers upstream-flat as the
  survivor instead, invert: concepts die. Either way one vocabulary dies; keeping both
  violates the directive.)
- `send_transaction_mail`: keep signature in 0.4.0 to avoid gratuitous breakage; optionally
  return the sent UUID (`Result<Option<String>, Error>`) in 0.5.0 when the flat methods go.

### Dependency counts (`cargo tree --offline --edges normal`, unique names, root included)

| Install | Before | After |
|---|---|---|
| mailer only | 275 | — (crate removed) |
| SDK only | 275 | 275 (`default = []`) |
| SDK + mailer feature | 276 (both crates) | **275** |
| newsletter default (4 drivers) | 276 | 276 (unchanged) |
| newsletter, mailcoach driver only | 275 | 275 (unchanged; +SDK would be 276) |

The framework tree dominates: both crates' direct deps (`base64`, `thiserror`, `httpdate`,
`url`, …) are already transitive via `laravel-rust`, so the union of the two trees differs by
exactly one name — the other crate. Feature-gating therefore saves compile/code surface, not
dependency names; do not sell it as a dep-count win. Direct deps: 5 (mailer) + 6 (SDK) → 6 +
1 optional.

## 7. Breakage, deprecation, and removal sequence

Crates.io names **cannot be deleted** and a published version cannot be unpublished. "Removed"
means: deprecated final release → yank → removal from facade/registry/docs/GitHub tree. The
name `rupirate-mailcoach-mailer` stays reserved forever; yanked versions remain downloadable
for existing `Cargo.lock` builds but cannot be newly selected by Cargo.

1. **Publish `rupirate-mailcoach-sdk` 0.4.0** (0.x minor = breaking): `mailer` feature with the
   transport, unified `MailcoachConfig`/`MailcoachServiceProvider` (legacy env vars still
   read), flat resource methods `#[deprecated]`. `MailcoachSdkConfig` and
   `MailcoachSdkServiceProvider` kept as `#[deprecated]` type aliases for this one release.
2. **Facade `rupirate` 0.5.0** (breaking): `mailcoach_mailer` feature now maps to
   `rupirate-mailcoach-sdk/mailer` and `rupirate::mailcoach_mailer` re-exports the SDK's mailer
   surface for this one release, marked deprecated; registry entry for mailcoach-mailer marked
   deprecated pointing at mailcoach-sdk. (Alternative: drop the feature immediately in 0.5.0 —
   cleaner, harsher; the one-release mapping is the migration bridge, not a permanent shim.)
3. **Publish final `rupirate-mailcoach-mailer` 0.3.1**: `#[deprecated]` on all public items,
   README/DOCUMENTATION banner with the exact migration (`rupirate-mailcoach-sdk` +
   `features = ["mailer"]`, provider/config rename, env vars unchanged), changelog entry
   stating the removal date. No re-export shim dependency on the SDK — a shim crate is exactly
   the indefinite-deprecated pattern being abolished; the deprecation release points, it does
   not proxy.
4. **Migration window**: one facade release cycle (propose: until facade 0.6.0 or ~60 days
   after 0.4.0, whichever is later — user's call, but name a date in the 0.3.1 changelog).
5. **Removal**: yank `rupirate-mailcoach-mailer` 0.3.1 and all earlier versions (new resolves
   can no longer pick it; lockfile builds unaffected); remove the crate from the workspace
   `Cargo.toml` members, facade features/modules/registry (`rupirate/src/registry.rs:112`),
   CLI package registry, docs and READMEs; `git rm` the directory from the GitHub tree (history
   and tags remain). Facade drops the `mailcoach_mailer` feature/module in the same release.
6. **`rupirate-mailcoach-sdk` 0.5.0**: remove deprecated aliases, legacy config fields
   (`domain`/`api_base_url`), and the 50 flat methods. End state: one Mailcoach package,
   one config, one provider, one method vocabulary.
7. **Newsletter**: no code change, no version bump required; docs cross-reference updated to
   mention the SDK's `mailer` feature where transactional mail is pointed to (patch release
   only if docs are republished for another reason).

User-visible breakage summary: mailer users change crate + enable `mailer` feature + rename
provider/config types (env vars keep working through 0.4.x); SDK users rename provider/config
(aliases cover one release) and migrate flat calls to concept accessors by 0.5.0; facade users
rename feature `mailcoach_mailer` → `mailcoach_sdk` + `mailer`. Nobody's Mailcoach account,
token, or endpoint configuration changes.

## Recommendation

**MERGE-UNIFY** mailer into `rupirate-mailcoach-sdk` behind a non-default `mailer` feature;
deprecate and remove `rupirate-mailcoach-mailer` per §7; **KEEP** newsletter's driver separate
with no SDK dependency. Rationale: the mailer's purpose is a strict subset of the SDK's
(same endpoint, already exposed), the duplicated plumbing is itemized in §3, dep cost of
merging is zero unique names (276 → 275 for combined users), and the only real work is one
`pub(crate)` send primitive preserving UUID + queue error semantics (§4). Newsletter passes
the genuinely-different-purpose test on consent semantics, transport faking, endpoint policy,
and error vocabulary (§5) — merging or depending there would destroy invariants to save
endpoint strings.

---

# Audit: rupirate-socialite + rupirate-socialite-providers

**Verdict: MERGE-UNIFY into `rupirate-socialite`.** One purpose — OAuth social
login for Laravel Rust (drivers + the Socialite-style flow over the framework's
`laravel::auth::social`) — currently split across two crates, two service
providers, two config sections, and two registration vocabularies. The split
mirrors Laravel PHP history (`laravel/socialite` vs the SocialiteProviders
pack), not a difference of purpose. Every argument for the split (driver-only
users avoiding routes/deps, opt-in providers, no-default safety) is fully
answered by Cargo features inside one crate, and the dependency evidence below
shows merging forces **zero** new transitive dependencies on anyone.

Audit only; no code changed. Versions read: `rupirate-socialite` 0.3.0,
`rupirate-socialite-providers` 0.1.0, facade `rupirate` 0.4.0.

## Public API surface

### rupirate-socialite (977 src lines, 5 public modules)

Root re-exports: `Socialite`, `ProfileResponse`, `SocialiteConfig`,
`SocialiteServiceProvider`, plus framework re-exports `Driver`, `SocialError`,
`Provider`, `Token`, `SocialUser` (`src/lib.rs:47-60`).

| Type | Surface |
|---|---|
| `Socialite` (`src/socialite.rs`) | 7 methods: `new`, `routes_enabled`, `prefix`, `drivers()` (static), `driver`, `redirect`, `user` |
| `ProfileResponse` | 6 pub fields, `From<User>`, `Serialize` (token-free JSON DTO for the default callback) |
| `SocialiteConfig` (`src/config.rs`) | 3 fields (`routes`, `prefix`, `facebook_graph_version` ← `SOCIALITE_ROUTES`/`SOCIALITE_PREFIX`/`FACEBOOK_GRAPH_VERSION`), 3 methods (`normalized_prefix`, `prefix_error`, `facebook_version`) |
| `SocialiteServiceProvider` (`src/provider.rs`) | `config`/`register`/`boot`; registers `Socialite` singleton, extends `"facebook"`, registers throttled routes, boot-validates Graph version + prefix |
| `drivers::Facebook` (`src/drivers/facebook.rs`) | `new`, `Default`, `from_config`, `with_version`, `with_scopes`, `version`, const `DEFAULT_GRAPH_API_VERSION = "v27.0"`. **No `NAME` const** |
| `http::{redirect, callback}` (`src/http.rs`) | 2 pub handler fns; per-login nonce (session+cookie, constant-time via `subtle`), 60/min throttle, audit logging, generic 502 on provider error |

Own public types: **5**. Own public methods/fns: **~17**. No Cargo features at
all — Facebook and routes are always compiled (routes only runtime-toggleable
via env). Drivers: framework Google/GitHub/Microsoft (not owned) + owned
Facebook (`email`, `public_profile`).

### rupirate-socialite-providers (1,602 src lines, 4 public modules, `profile` private)

Root re-exports: `SocialiteProvidersConfig`, `SocialiteProvidersServiceProvider`,
`Providers`, and each driver type cfg-gated by its feature (`src/lib.rs:57-81`).
Features: `default = []`, one per provider (`discord`, `gitlab`, `linkedin`,
`spotify`, `twitch`, `bitbucket`); provider refuses to boot with none enabled.

| Type | Surface |
|---|---|
| `Providers` (`src/providers.rs`) | 2 methods: `register(&mut Drivers)`, `names()` |
| `SocialiteProvidersConfig` (`src/config.rs`) | 1 field (`gitlab_url` ← `GITLAB_URL`), 1 method (`gitlab_base_url`) |
| `SocialiteProvidersServiceProvider` (`src/provider.rs`) | `config`/`register`/`boot`; discovers config, calls `Providers::register`, boot-validates GitLab URL (cfg `gitlab`) + no-provider refusal |
| 6 drivers (`src/drivers/*.rs`) | Each: `NAME` const, `new`, `Default`, `with_scopes`. GitLab adds `at(base_url)`, `from_config` |

Own public types: **9** (3 + 6 drivers). Own public methods: **~17**.

Driver inventory (all implement framework `Driver`: `authorize_url`,
`token_url`, `scopes`, `user`):

| Driver | Default scopes | Profile source |
|---|---|---|
| `DiscordDriver` | `identify`, `email` | custom map, CDN avatar construction |
| `GitLabDriver` | `openid`, `profile`, `email` | OIDC userinfo, self-hosted via `GITLAB_URL` |
| `LinkedInDriver` | `openid`, `profile`, `email` | OIDC userinfo |
| `SpotifyDriver` | `user-read-private`, `user-read-email` | custom map, email unverified |
| `TwitchDriver` | `openid`, `user:read:email` | OIDC userinfo |
| `BitbucketDriver` | `account`, `email` | custom map + separate emails endpoint |

Tests: 32 `#[test]`/`#[tokio::test]` across both crates (incl. socialite's
red-team suite), all against framework fakes; neither crate has had a live
provider round-trip (stated in both READMEs).

## Duplicated vs unique (file-level evidence)

### Duplicated — same concept, two vocabularies

1. **Verbatim private helpers.** `string_field` (8 lines), `plausible_email`
   (17), and `check_scopes` (14) are **byte-identical** in
   `rupirate-socialite/src/drivers/facebook.rs` and
   `rupirate-socialite-providers/src/profile.rs` (verified by extraction +
   diff). The https-avatar validation and string-or-number ID parsing are
   near-duplicates (inline in Facebook's `map_profile` vs `avatar_field` /
   `id_field` / `require_id` in `profile.rs`).
2. **Profile fetching, divergently.** Providers has one hardened path
   (`profile.rs::fetch_json`: shared `Client::for_provider()`, token in header,
   streamed body with 1 MiB cap, status-named errors, non-object rejection).
   Facebook hand-rolls its own fetch (`facebook.rs` `Driver::user`):
   `ensure_successful().send().await…response.json()` — **no size cap**, no
   status in the error. The Facebook driver is the weaker implementation of
   the same concept; merging deletes it in favour of `fetch_json`.
3. **Registration.** Socialite hardcodes
   `app.social().extend("facebook", Facebook::from_config)`
   (`provider.rs`) and lists drivers via `Socialite::drivers()` — a static
   `["google","github","microsoft","facebook"]` that **cannot list the
   providers crate's drivers** (documented limitation, `socialite.rs:49-59`).
   Providers has `Providers::register` + `Providers::names()`. A user with
   both crates registers two service providers and gets no single true driver
   list.
4. **Config + provider boilerplate.** Two `Section` structs, two
   `ServiceProvider`s, identical `config.discover(env!("CARGO_CRATE_NAME"), env)`
   lines, identical boot-validate-then-`laravel::Error::msg` pattern, identical
   `from_config` fall-back-to-default pattern (Facebook Graph version / GitLab
   URL). Env vars don't overlap (`SOCIALITE_*`, `FACEBOOK_GRAPH_VERSION` vs
   `GITLAB_URL`); OAuth client vars are the framework's
   `{PROVIDER}_CLIENT_ID/SECRET/REDIRECT_URI` in both.
5. **Naming.** `Facebook` (no `NAME`) vs `DiscordDriver`/`GitLabDriver`/…
   (with `NAME`). Same concept, two naming vocabularies.
6. **Facade/CLI friction.** The split leaks into the facade: two modules
   (`rupirate/src/lib.rs:234-238`), `socialite` + `socialite_providers` + 6
   `socialite_providers_*` forwarding features (`rupirate/Cargo.toml:184-209`),
   two registry entries (`rupirate/src/registry.rs:142-143`), and bespoke
   warning/doctor logic for the no-default-driver trap
   (`rupirate/src/cli/commands/mutate.rs:613-634`, `doctor.rs:96-188`).
   That special-casing exists only because the purpose is split.
7. **Docs boundary tax.** Each README/DOCUMENTATION (114+408 and 100+240
   lines) spends its opening explaining the other crate and where Facebook
   lives; providers' quick-start makes users hand-write the exact
   redirect/callback routes that socialite already ships.

### Already unified by the framework (nothing to reconcile)

- **Profile types:** neither crate defines one; both map into framework
  `Profile`/`User`/`Email`, with the same honest-verification rule (Facebook
  and Spotify emails unverified).
- **Error handling:** neither defines an error type; both return framework
  `social::Error::Provider(String)` from drivers and `String` from config
  validation.
- **Login flow:** state, PKCE, session, code exchange are the framework's in
  both. `Socialite::{driver,redirect,user}` are thin wrappers over
  `social::{provider,redirect,user}`.

### Unique (becomes features/methods, none deleted)

- Socialite: routes + nonce + throttle + `ProfileResponse` + `Socialite`
  service + Facebook driver + Graph-version config.
- Providers: 6 drivers + `profile.rs` hardened fetch/OIDC mapping + GitLab
  self-hosted URL config + opt-in feature discipline.

### Challenge to the merge — and why it fails

- *"Driver-only users shouldn't pay for routes/framework deps."* Both crates
  already hard-depend on `laravel-rust = { version = "0.4", default-features =
  false }`; there is **no framework-free core** on either side (the `Driver`
  trait, `Section`, `ServiceProvider` are the framework). The
  "framework integration is not a default feature" rule has nothing to attach
  to here. Routes are a product feature, and they gate cleanly (below).
- *"Independent cadence (Graph sunsets vs driver pack)."* One crate with
  per-provider features versions fine; a Graph bump is a patch release either
  way, and `FACEBOOK_GRAPH_VERSION` already decouples users from it.
- *"Mirrors upstream PHP."* That is the duplication the directive targets.
  Purpose is identical: social-login drivers + flow. KEEP SEPARATE would need
  a purpose difference; there is none.

## Unified design sketch

One crate: **`rupirate-socialite` 0.4.0**. `rupirate-socialite-providers`
gets a removal path (next section), not a permanent shim.

### Feature layout

```toml
[features]
default = ["routes", "facebook"]   # preserves 0.3.0 plain-install behaviour exactly
routes = ["dep:serde", "dep:subtle", "dep:log"]  # http.rs, ProfileResponse, nonce, throttle
facebook = []
discord = []
gitlab = []
linkedin = []
spotify = []
twitch = []
bitbucket = []

[dependencies]
laravel-rust = { version = "0.4", default-features = false }
serde_json = "1"
serde = { version = "1", features = ["derive"], optional = true }
subtle = { version = "2", optional = true }
log = { version = "0.4", optional = true }
```

- Driver-only install: `rupirate-socialite = { version = "0.4",
  default-features = false, features = ["discord"] }` — compiles no
  `http.rs`, no nonce/throttle, and drops the three direct deps above.
- Extra providers stay opt-in with no default among them, exactly as today;
  `facebook` is default only for 0.3.0 compatibility. Facebook remains in
  socialite (settled decision) — now as one feature among seven.
- `Socialite` service, `SocialiteConfig`, `SocialiteServiceProvider` are
  always present (the flow wrappers are useful driver-only);
  `http` module + `ProfileResponse` are `#[cfg(feature = "routes")]`.

### One vocabulary

- **Drivers:** `Facebook` → `FacebookDriver` with `NAME = "facebook"`,
  joining `DiscordDriver` etc. under `drivers::`, all re-exported at root
  cfg-gated. Deprecated type alias `Facebook = FacebookDriver` for one minor
  (0.4), removed in 0.5. All drivers use `profile.rs::fetch_json` and the
  shared field helpers — the verbatim copies in `facebook.rs` die.
- **Registration:** the one `SocialiteServiceProvider` registers every
  enabled driver (facebook via `from_config`, gitlab via `from_config`, rest
  via `new`). `Providers` struct dies in the merged crate;
  `Socialite::drivers()` becomes cfg-built and finally truthful:
  `google, github, microsoft` + every enabled driver. Manual registration
  stays possible per-driver via `app.social().extend(name, …)` as today.
- **Config:** one `SocialiteConfig` with all four fields (`routes`, `prefix`,
  `facebook_graph_version`, `gitlab_url`), fields unconditional (feature-varying
  struct shape is worse), validation cfg-scoped: Graph version only if
  `facebook`, GitLab URL only if `gitlab`, prefix only if `routes`.
  `SocialiteProvidersConfig` does not enter the merged crate (the removal shim
  aliases it, below).
- **Boot refusal, transformed:** refuse only when the build can do nothing —
  `#[cfg(not(any(feature = "routes", feature = "facebook", …all drivers)))]`.
  With routes or any driver enabled the provider is useful (framework
  Google/GitHub/Microsoft always exist), so the old blanket refusal must not
  carry over. This preserves the trap protection for
  `default-features = false` + no driver.
- **Facade:** `socialite` feature + `socialite_discord`, `socialite_gitlab`,
  … forwarding features; one registry entry; CLI warn/doctor special cases
  deleted (the trap they guard is gone — `socialite` alone is a working
  install). `socialite_providers*` features/module removed in the same facade
  release (see timing), not aliased indefinitely.

### Dependency counts (measured)

`cargo tree --offline --edges normal --prefix none --format '{p}'`, unique
crate names, verified both in-workspace and from isolated copies of each crate
(identical results):

| Install | Unique names (incl. self) |
|---|---|
| `rupirate-socialite` 0.3.0 plain | 275 |
| `rupirate-socialite-providers` 0.1.0 plain (no feature) | 275 |
| providers `--features discord` / `--all-features` | 275 |
| Both crates together (today's full install) | 277 |
| **After merge:** socialite 0.4 plain (routes+facebook) | **275** |
| **After merge:** socialite 0.4 driver-only (`default-features=false, discord`) | **275** (projected; same tree) |

The two trees are **identical except the crate's own name** (diff of unique
name sets: only `rupirate-socialite` vs `rupirate-socialite-providers`).
`log`, `serde`, and `subtle` are already transitive deps of providers via
`laravel-rust` (verified with `cargo tree -i`), so even an ungated merge would
force **zero** new transitive crates on driver-only users; gating `routes`
additionally removes them as *direct* deps. Merging also removes one crate
from the both-installed tree (277 → 275). Framework deps are not forced by
the merge — they were already mandatory on both sides.

## Breakage, version bumps, and removal path

Per directive: one package per purpose; the deprecated crate is **removed**,
not shimmed forever.

### Version bumps

- `rupirate-socialite` **0.3.0 → 0.4.0** (pre-1.0 minor = breaking allowed):
  new features, `gitlab_url` field added to `SocialiteConfig` (breaks struct
  literals), `Facebook` → `FacebookDriver` (alias kept one minor),
  `Socialite::drivers()` list grows when extra drivers enabled, Facebook
  profile fetch gains the 1 MiB cap + status-named errors.
- `rupirate-socialite-providers` **0.1.0 → 0.2.0**: final deprecation release
  (below), then yanked and removed.
- Facade `rupirate` **0.4.0 → 0.5.0**: `socialite_providers` module + 7
  features removed, `socialite_*` driver features added, registry/CLI
  updated. Breaking feature removal is why this is a minor, not a patch.

### Migration for providers users (mechanical)

```toml
# before
rupirate-socialite-providers = { version = "0.1", features = ["discord"] }
# after
rupirate-socialite = { version = "0.4", default-features = false, features = ["discord"] }
# or facade: rupirate = { version = "0.5", features = ["socialite_discord"] }
```

`DiscordDriver` etc. keep names/paths shape (`rupirate_socialite::DiscordDriver`);
`SocialiteProvidersServiceProvider` → `SocialiteServiceProvider`;
`Providers::names()` → `Socialite::drivers()`; `GITLAB_URL` unchanged.
Users who had both crates delete one dependency and one provider registration,
and gain routes covering discord/gitlab/… for free.

### Deprecation → yank → removal sequence

Plain fact first: **a crates.io crate name can never be deleted or reused.**
`rupirate-socialite-providers` will exist on crates.io forever; what removal
means is: no maintained releases, yanked versions, and absence from the
facade, registry, docs, and GitHub tree. Yanked versions remain downloadable
by existing `Cargo.lock` files; yanking only stops *new* resolutions.

1. **Ship `rupirate-socialite` 0.4.0** with all seven driver features.
   Verify a clean install of plain and driver-only shapes.
2. **Ship `rupirate-socialite-providers` 0.2.0**, the final release: a thin
   re-export shim depending on `rupirate-socialite` with
   `default-features = false` and forwarding features
   (`discord = ["rupirate-socialite/discord"]`, …), re-exporting the six
   drivers under their existing names, `SocialiteProvidersServiceProvider` /
   `SocialiteProvidersConfig` as deprecated aliases, and a `Providers`
   wrapper delegating to the merged registration. README + crate description
   state plainly: deprecated, merged into `rupirate-socialite`, removal date,
   migration snippet. (crates.io has no formal deprecate flag; the final
   release's README/description + `#[deprecated]` attributes are the signal.)
   Point its documentation links at socialite's docs, since its own GitHub
   directory is going away.
3. **Yank 0.1.0** once 0.2.0 is verified live, so any new resolution lands on
   the deprecation notice instead of the silent old crate. Existing lockfiles
   keep working.
4. **Ship facade 0.5.0** in the same window: `socialite_providers*` gone,
   `socialite_*` in, registry entry and CLI special cases deleted, docs
   updated to one package.
5. **Migration window: one facade release cycle or 90 days, whichever is
   later**, announced in the 0.2.0 changelog/README with the exact date.
6. **At the window's end: yank 0.2.0**, delete `rupirate-socialite-providers/`
   from the GitHub tree and workspace members, and remove remaining doc
   references. The name stays reserved on crates.io with all versions yanked;
   that tombstone is the floor — nothing further can be deleted.

The `Facebook` alias inside socialite follows the same discipline: deprecated
in 0.4.0, removed in 0.5.0.

## Recommendation

**MERGE-UNIFY** into `rupirate-socialite` 0.4.0 with per-provider features
(`default = ["routes", "facebook"]`), one config, one provider, one driver
vocabulary (`*Driver` + `NAME`), shared hardened profile fetch for all seven
drivers, and the removal sequence above for `rupirate-socialite-providers`
(final 0.2.0 deprecation release → yank 0.1.0 → facade 0.5.0 drops it →
yank 0.2.0 + GitHub/workspace removal after the announced window).

Reasons, in order: (1) identical purpose — social-login drivers + flow — split
only by PHP-ecosystem history; (2) verbatim duplicated helpers and a weaker
duplicate profile fetch in Facebook; (3) two providers/configs/registration
vocabularies, with `Socialite::drivers()` structurally unable to tell the
truth; (4) measured zero dependency cost — both trees are the same 275 unique
names, framework already mandatory on both sides, routes gate cleanly for
driver-only users; (5) the split already costs bespoke facade/CLI/docs
machinery that merging deletes outright.

---

# Webhook audit: rupirate-webhook-client + rupirate-webhook-server

Audit only. Read from source, tests, `Cargo.toml`, README/DOCUMENTATION/CHANGELOG
of both crates (both live at 0.1.0), plus the signing code in
`rupirate-cashier` and `rupirate-mailbox`. No code changed.

## Verdict: MERGE-UNIFY into one new package, `rupirate-webhook`

One package for one purpose: **webhooks**. Sending and receiving are two
directions of one protocol pair, not two purposes — these two crates were
built as a matched pair (the receiver verifies exactly the scheme the sender
signs, same headers, same secret rules), and today they present **parallel
vocabularies for the same concepts**: two different types both named
`SigningSecret`, two different enums both named `WebhookError`, the same three
header constants defined twice, the same payload-cap constants defined twice
with different hard caps. An application that both sends and receives (the
normal SaaS shape) cannot pass one secret object to both sides and must alias
imports to tell the two `WebhookError`s apart. That is the duplication the
merge directive targets.

The genuinely distinct subsystems (outbound HTTP + SSRF + retries vs inbound
endpoint + store/dedup/process) stay distinct **inside** the package as
`send` and `receive` feature-gated modules sharing one scheme/secret/error
core. Feature gates, not crate boundaries, provide direction isolation — and
the dependency evidence below shows isolation currently buys nothing anyway.

Naming note: the current names are Spatie-inherited and inverted against
intuition (`-client` receives, `-server` sends). Neither name is a fit
survivor for a unified package, so the survivor is a new crate,
`rupirate-webhook` (name availability on crates.io to be verified at ship
time; fallback is keeping `rupirate-webhook-server` as survivor with a
`receive` feature, accepting the misleading name). Both old crates then get
the deprecation-then-removal path in §5. Net ecosystem count: 67 → 66
packages + facade.

## 1. What each side is

| | rupirate-webhook-client (receive) | rupirate-webhook-server (send) |
|---|---|---|
| Version | 0.1.0 | 0.1.0 |
| Source / tests | 1,673 LOC src, 790 LOC tests (21 tests) | 1,605 LOC src, 427 LOC tests (13 tests) |
| Root re-exports | 24 names | 23 names |
| Public items (all modules) | 13 structs, 4 enums, 3 traits, 11 consts, 43 `pub fn`, 9 `pub mod` | 16 structs, 1 enum, 3 traits, 14 consts, 54 `pub fn`, 11 `pub mod` |
| Entry point | `WebhookReceiver::receive` / `receive_request(&mut Request)` | `Webhooks::send(WebhookCall)` |
| Direction-specific core | `HmacValidator` + `PayloadOnlyValidator` (`SignatureValidator` trait), `Processors`/`WebhookProcessor`, `WebhookStore`/`InMemoryWebhookStore`/`StoredWebhook`, `ProcessMode` inline/deferred, throttled `POST /webhooks` endpoint (`http.rs`, 38 LOC) | `HmacSigner` (`Signer` trait), `RetryPolicy` (bounded attempts, exponential backoff, capped `Retry-After`), `DestinationPolicy` (SSRF: HTTPS/public only, no redirects), `Sender`/`FrameworkSender`/`WebhookFake`, `DeliveryLog`/`InMemoryDeliveryLog` |
| Config / provider | `WebhookClientConfig` (`WEBHOOK_CLIENT_*`, 10 fields), `WebhookClientServiceProvider` | `WebhookServerConfig` (`WEBHOOK_SERVER_*`, 9 fields), `WebhookServerServiceProvider` |
| Direct deps | laravel-rust 0.4 (no features), hmac, sha2, serde, serde_json, log, tokio | same + `url` |

Both are framework-coupled today: `laravel-rust` is an unconditional
dependency in both, though actual framework use is narrow (see §4).

## 2. Duplicated vs unique, file-level evidence

### Duplicated — same concept, two vocabularies (must become one)

- **The signing scheme itself.** Sender: `signer.rs` `HmacSigner::sign`
  builds `<timestamp>.<id>.<event>.<payload>`, header
  `x-webhook-signature: t=<unix>,v1=<hex>`. Receiver: `validator.rs`
  `HmacValidator::validate` reconstructs the identical byte layout by hand
  and parses the identical header format (`parse_signature_header`, strict:
  one `t`, 1–4 `v1`). The signed-message construction exists in two places
  with **no cross-crate interop test** — neither crate dev-depends on the
  other; each test suite re-implements the signer in a local `sign()` helper
  (`tests/package.rs`, `tests/redteam.rs` on both sides). Interop is by
  convention and doc comment ("the scheme rupirate-webhook-client verifies"),
  so the two sides can drift silently. In one crate this is one
  `scheme` module with one message-construction function used by both
  directions, plus a real send→receive round-trip test.
- **HMAC primitive.** `src/hmac.rs` in both crates: identical module doc,
  identical `mac()` helper; client adds `verify()` + `decode_hex()`, server
  adds `sign()` (hex encode). Two halves of one 50-line module.
- **`SigningSecret`.** `secret.rs` both sides: same 16–512 byte bounds
  (`MIN_SECRET_BYTES`/`MAX_SECRET_BYTES` consts defined twice), same
  control-character refusal, same redacted `Debug` — but **different types**,
  and the error messages have already drifted (client: one combined message
  via `InvalidDelivery`; server: four specific messages via `Invalid`).
  Client additionally has `SigningSecrets` (rotation set, max 4) which the
  send side lacks entirely.
- **`WebhookError`.** `error.rs` both sides, same name, disjoint variants:
  receive has `MissingSecret`, `InvalidSignature`, `PayloadTooLarge`,
  `MalformedPayload`, `InvalidDelivery`, `ProcessingFailed`, `StoreFull`
  (+ `http_status()`, `public_message()`); send has `Invalid`,
  `DestinationRefused`, `DeliveryFailed{..}` (+ `is_retryable()`,
  `into_laravel_error()`). `Invalid` vs `InvalidDelivery` is the same concept
  with two names.
- **Header constants.** `SIGNATURE_HEADER`/`ID_HEADER`/`EVENT_HEADER`
  (`x-webhook-signature`/`x-webhook-id`/`x-webhook-event`) defined in both
  `validator.rs` and `signer.rs`; server's `call.rs` additionally hard-codes
  the same three strings in `RESERVED_HEADERS`.
- **Payload caps.** `DEFAULT_MAX_PAYLOAD_BYTES` = 256 KiB in both
  (`receiver.rs`, `call.rs`); `HARD_MAX_PAYLOAD_BYTES` defined in both with
  **different values** (receive 5 MiB, send 1 MiB) — a sender can never
  produce a payload near the receiver's hard cap, and nothing documents why.
- **Id/event/header validation.** Event-name rule (1–128 chars,
  alphanumerics + `._-:`) implemented in `receiver.rs::validate_event` and
  again in `call.rs::validate`; delivery-id rule in both with different
  minimums (receive 4, send 8); header-name rule in `validator.rs::
  valid_header_name`, `call.rs::validate`, and `webhooks.rs::send` (signer
  header check) — three copies.
- **Clock + bounded in-memory collections.** Identical `now_seconds()` in
  `receiver.rs` and `webhooks.rs`; `InMemoryWebhookStore` (HashMap+VecDeque,
  capacity clamp 1..=100_000, prune) and `InMemoryDeliveryLog` (VecDeque,
  same clamp, prune) are the same bounded-collection pattern;
  `MAX_STORE_CAPACITY` and `MAX_LOG_CAPACITY` are both 100_000.
- **Config/provider shape.** Both: env `Section` struct with a `secret`
  field, builder method validating every bound, provider that panics at boot
  on invalid config and registers one `Arc` instance. Same pattern, two
  prefixes, two providers to register for an app doing both directions.

### Unique — genuinely direction-specific (becomes feature-gated modules)

- Receive only: timestamp tolerance + replay handling (300 s default,
  clamp 0–3600), secret rotation, `PayloadOnlyValidator` (spatie payload-only
  shape), store-then-process with dedup/claim leases, processors, deferred
  draining, `receive_request`/`RawDelivery::from_request` raw-body extraction,
  throttled endpoint.
- Send only: retry/backoff/`Retry-After`, SSRF destination policy (the only
  reason for the `url` dependency), per-call secret/headers/timeout,
  fresh-signature-per-attempt with stable id, delivery log, `WebhookFake`.
- Retry exists only on the send side; the receiver's counterpart is
  reprocessing on sender retry (`Failed`/lease-expired redelivery). No
  duplicated retry logic.

### Cashier / mailbox signing code (brief, checked)

The same primitives exist a third and fourth time, but they serve different
purposes and should **not** be folded into the webhook package:

- `rupirate-cashier`: `webhook.rs` (Stripe: `t=`/`v1=` parse, tolerance,
  HMAC over `<t>.<payload>`) and `paddle.rs` (Paddle: `t=`/`h1=`, HMAC over
  `<t>:<payload>`) each carry their own `hex_decode`; request-based helpers
  (`verify_and_parse_request`, `handle_request`) mirror the receiver's.
  Provider schemes are billing's purpose; cashier must not depend on the
  generic webhook crate to verify Stripe.
- `rupirate-mailbox`: `drivers/mod.rs` has `verify_hmac_hex`,
  `verify_hmac_base64`, its own `decode_hex`, `check_freshness`;
  `secret.rs` has a third secret type (`Secret`, ≤1024 bytes, trims — rules
  differ from `SigningSecret` for provider-credential reasons). Inbound
  email is its own purpose.

Each copy is ~30–60 lines of primitive. The right long-term fix is the
framework exposing its (currently doc-hidden) HMAC helper publicly, at which
point all four crates delete their copies; creating a public
signing-primitives package or cross-depending cashier/mailbox on
`rupirate-webhook` would add coupling for no user-facing gain. Boundary
wording for cashier/mailbox docs already exists and is correct ("Stripe and
Paddle deliveries belong to rupirate-cashier").

## 3. Dependency evidence (`cargo tree --offline`, unique names, normal edges)

| Tree | Unique crate names (incl. root) |
|---|---|
| `rupirate-webhook-client` today | 275 |
| `rupirate-webhook-server` today | 275 |
| Union of both (app using both) | 276 — the sets are identical except the root crate itself; `url`/`idna`/`icu_*` are already in the receiver's tree transitively via laravel-rust |
| Unified `rupirate-webhook`, `laravel` feature on | 275 (same set, one root) |
| Unified, core only, `send` (no framework) | 56 |
| Unified, core only, `receive` (no framework) | 27 |

(Core-only numbers measured with a scratch crate carrying the same direct
deps/features: hmac, sha2, serde+derive, serde_json, log, tokio
rt/sync/time, ± url. `url` adds 29 names in core-only mode, 0 when the
framework is present.)

Conclusion: today the crate split saves a single-direction user **zero**
dependencies, because both crates unconditionally pull laravel-rust and the
send side's only extra direct dep (`url`) is already transitive. The real
dependency win available is making the framework opt-in, which the merge
should do (next section) — that takes a plain install from 275 names to
27–56.

## 4. Unified design sketch: `rupirate-webhook`

```toml
[features]
default = ["send", "receive"]        # both directions, NO framework
send = ["dep:url"]                   # WebhookCall, Webhooks, RetryPolicy,
                                     # DestinationPolicy, Sender, DeliveryLog
receive = []                         # WebhookReceiver, validators, store,
                                     # processors, RawDelivery byte form
laravel = ["dep:laravel-rust"]       # providers, env config, endpoint,
                                     # receive_request, FrameworkSender
```

Framework integration is **not** a default feature. This is feasible because
framework use is narrow and already isolated: `provider.rs` + `config.rs`
(Section derive) + `http.rs` + `RawDelivery::from_request` /
`receive_request` on the receive side; `provider.rs` + `config.rs` +
`FrameworkSender` (`sender.rs`) + `into_laravel_error` + `laravel::str::
random` id generation on the send side. Core send works through the `Sender`
trait (custom transport or `WebhookFake`); core receive works through
`receive(RawDelivery)`. The facade's `webhook` feature enables
`send + receive + laravel`, so Laravel Rust apps see no change in effort.

One vocabulary, shared core (always compiled, direction-independent):

- `SigningSecret` + `SigningSecrets` — one type both directions accept;
  send side gains rotation-set support for free (sign with current, verify
  with any). One set of bounds/messages (keep the server's specific
  messages).
- `WebhookError` — one enum: receive variants + `DestinationRefused` +
  `DeliveryFailed`, with `InvalidDelivery` folded into `Invalid(String)`;
  `http_status()`/`public_message()` (receive) and `is_retryable()` (send)
  on the same type; `into_laravel_error` behind `laravel`.
- Header constants once; `RESERVED_HEADERS` built from them.
- One payload-cap vocabulary: `DEFAULT_MAX_PAYLOAD_BYTES` 256 KiB shared;
  hard caps kept per direction but named for it
  (`send::HARD_MAX_PAYLOAD_BYTES` 1 MiB, `receive::HARD_MAX_PAYLOAD_BYTES`
  5 MiB) with the asymmetry documented, or unified at 1 MiB — decide at
  build time; either way it stops being an accident.
- One `scheme` module: signed-message construction, header format/parse,
  `sign` + constant-time `verify`, hex codec. `HmacSigner` (send) and
  `HmacValidator` (receive) remain as direction-named types over it — those
  names are clear, not parallel vocabulary. `Signer` / `SignatureValidator`
  traits likewise stay direction-specific.
- Shared validation helpers (event name, delivery id with one minimum —
  8, matching generated ids; receiver accepting 4–7 today is a loosening to
  drop or keep explicitly), `now_seconds`, bounded-collection helper.
- Modules: `webhook::send::{Webhooks, WebhookCall, …}`,
  `webhook::receive::{WebhookReceiver, RawDelivery, …}`, shared types at
  crate root. Type names otherwise unchanged to keep migration mechanical.
- One `WebhookServiceProvider` (laravel feature) registering whichever
  directions are enabled; env config unified under `WEBHOOK_*`
  (`WEBHOOK_SECRET` shared by both directions, `WEBHOOK_PREVIOUS_SECRET`,
  `WEBHOOK_SEND_*` / `WEBHOOK_RECEIVE_*` for the rest). The built-in
  endpoint, throttle, and `receive_request` path carry over unchanged.
- Tests: both suites move over (34 tests), plus the missing send→receive
  round-trip interop test and feature-matrix builds
  (`--no-default-features`, `send` only, `receive` only, `+laravel`).

## 5. Breakage, versions, deprecation and removal path

Both crates are live at 0.1.0; per the directive the deprecated crates are
**removed**, not shimmed indefinitely. Crates.io names and published versions
**cannot be deleted** — the name, the crate page, and every published
`.crate` file remain forever, and existing `Cargo.lock` files keep resolving
yanked versions. Removal therefore means: stop publishing, yank, and erase
from facade/registry/docs/GitHub tree, leaving only the crates.io tombstone.

Sequence:

1. **Publish `rupirate-webhook` 0.1.0** (verify name availability first).
   Facade **0.5.0** (breaking, pre-1.0 minor): remove `webhook_client` /
   `webhook_server` features and modules, add `webhook` feature + module;
   registry goes from two entries to one; `cargo rupirate` catalog updated.
2. **Final deprecation releases** `rupirate-webhook-client` 0.1.1 and
   `rupirate-webhook-server` 0.1.1: thin re-export shims over
   `rupirate-webhook` (`receive+laravel` / `send+laravel` respectively) so
   re-exported types are the *same* types, every item `#[deprecated]` with a
   note naming the replacement path, README replaced with a migration banner
   (this is what the crates.io page will show). Simultaneously **yank both
   0.1.0s** so `^0.1` resolves to the deprecation release and new adopters
   land on the pointer, not the dead code.
3. **Migration window with a fixed end** — set at ship time, e.g. the next
   facade minor after 0.5.0 or 90 days, whichever is later; not open-ended.
   During it, the shims get no fixes except security.
4. **Removal**: yank both 0.1.1s; delete `rupirate-webhook-client/` and
   `rupirate-webhook-server/` from the GitHub tree and workspace members
   (history retains them); remove their docs links everywhere (facade
   DOCUMENTATION table, cashier/mailbox cross-links repointed to
   `rupirate-webhook`). What remains is only the crates.io tombstone: name
   reserved forever, yanked versions still downloadable by existing
   lockfiles, page showing the deprecation README. That residue is
   unavoidable and should be stated plainly wherever the removal is
   announced.

User-facing breakage (all mechanical, one-time):

- Dependency + import path: `rupirate_webhook_client::X` →
  `rupirate_webhook::receive::X` (shared types at root);
  `rupirate_webhook_server::X` → `rupirate_webhook::send::X`;
  facade `rupirate::webhook_client`/`webhook_server` → `rupirate::webhook`.
- Env vars `WEBHOOK_CLIENT_*` / `WEBHOOK_SERVER_*` → `WEBHOOK_*` /
  `WEBHOOK_SEND_*` / `WEBHOOK_RECEIVE_*`; provider registration collapses
  from two providers to `WebhookServiceProvider`.
- `WebhookError::InvalidDelivery` → `Invalid`; exhaustive matches on
  `WebhookError` gain the other direction's variants.
- Wire protocol unchanged: same headers, same signature scheme, same
  defaults — a 0.1.0 sender still verifies against the unified receiver and
  vice versa, so mixed-version fleets interoperate during migration.
- Direct (non-facade) users who want the old behavior exactly enable
  `features = ["receive", "laravel"]` or `["send", "laravel"]`.

## 6. Why not the alternatives

- **KEEP SEPARATE** would need proof of two purposes. The evidence points
  the other way: one protocol pair, designed interop, shared secret/header/
  error/config vocabulary already duplicated, inverted confusing names, and
  zero dependency isolation in practice (275 = 275). Direction is a feature
  axis, not a purpose axis.
- **SHARED-INTERNAL** (a third internal crate for scheme/secret/error) adds
  a package to save ~150 lines, keeps the parallel public vocabularies and
  the two names users must choose between, and violates one-package-per-
  purpose in the other direction. Rejected.
- Folding cashier/mailbox verification in: rejected in §2 — billing and
  inbound email are genuinely different purposes; only the primitive is
  shared, and the framework is its eventual home.

---

# Sweep audit — remaining packages (beyond the six main groups)

Audit only, 2026-12-18. Source/Cargo.toml read; no code changed.
Binding directive applied: **one package for one purpose; deprecated crates are
removed, not shimmed forever.** KEEP SEPARATE below means the purposes
genuinely differ, with the proof stated — not merely different implementations.

## Removal path for every MERGE-UNIFY verdict

1. Survivor ships the unified API first (feature-gated so plain installs do
   not grow; framework integration never a default feature).
2. Loser gets **one final deprecation release**: `#[deprecated]` on its public
   API where feasible, README/docs pointer to the survivor and migration notes.
3. After that release, yank the loser's versions where appropriate (yank
   blocks new resolves; existing `Cargo.lock` files still build), and remove
   it from the facade, CLI registry, docs, and the GitHub tree.
4. **Crates.io names cannot be deleted or reused** — a removed crate's name
   stays permanently reserved and its yanked versions remain listed. Removal
   means no new releases, no facade/docs presence, no maintenance — not
   erasure from crates.io.

Dep counts: `cargo tree --offline --edges normal`, unique crate names.
Note the framework tree dominates: any crate depending on `laravel-rust`
already sits at ~275–285 unique names, so merging two framework crates is
nearly free; the counts that matter are the framework-free cores.

## Summary

| Pair / cluster | Verdict |
|---|---|
| horizon + pulse | **MERGE-UNIFY** (horizon → pulse) |
| captcha + honeypot | **MERGE-UNIFY** (honeypot → captcha) |
| translatable + localization | **MERGE-UNIFY** (translatable → localization) |
| og-image + image | **MERGE-UNIFY** (og-image → image) |
| sitemap internal crawler/robots | **INTERNAL-DEDUP** (use rupirate-crawler + rupirate-robots-txt) |
| crawler / site-search robots copies | **INTERNAL-DEDUP** (use rupirate-robots-txt) |
| medialibrary image handling | **INTERNAL-DEDUP** (use rupirate-image core; ffmpeg optional) |
| suspicious-login location | **INTERNAL-DEDUP, optional** (geoip-backed Locator adapter) |
| site-search vs framework search | KEEP SEPARATE (boundary already correct) |
| auth cluster (sanctum/passport/fortify/passkeys/impersonate) | KEEP SEPARATE (five distinct purposes) |
| settings vs tenancy TenantStore | KEEP SEPARATE |
| feed vs sitemap | KEEP SEPARATE |
| backup vs db-dumper | KEEP SEPARATE (already deduped correctly) |
| analytics vs pulse | KEEP SEPARATE |
| comments vs tags vs model-states | KEEP SEPARATE |
| browsershot, db-dumper, robots-txt (optional candidates) | KEEP SEPARATE (proof below) |
| health vs pulse/horizon/ssl-certificate | KEEP SEPARATE |

Net from this sweep: **−4 packages** (horizon, honeypot, translatable,
og-image removed after deprecation), plus three internal dedups that delete
hand-rolled copies without removing a package.

---

## 1. horizon vs pulse — MERGE-UNIFY (horizon → pulse)

Evidence: identical dependency sets in both Cargo.tomls (laravel-rust
database+sqlite, log, serde, serde_json, subtle); dep counts 283 + 283,
union 284 — merging costs one crate name. `pulse/src/recorders/queues.rs`
and `horizon/src/queues.rs` are both 79 lines and near-identical (same
`QueueDepth`/`Queues` over `QueueManager::sizes`; horizon adds
`oldest_pending_at`/`approximate`). Both ship a token-gated dashboard
(`dashboard.rs` 222 vs 237 lines, same `subtle` constant-time gate, different
header name), both record job durations (pulse `recorders/slow_jobs.rs`,
horizon `metrics.rs` throughput buckets), both aggregate into the app DB.

Reason: the purpose is one — *observability of the running app behind one
dashboard*. Queue depth, slow jobs, and throughput are cards in that
dashboard, not a second product; today a user installs two dashboards, two
tokens, two aggregate stores, and gets queue depth twice. Horizon's unique
parts (failed-job inspection with redacted payloads, supervisor pool
commands, prune/summary commands) become pulse's queue-operations module.
Gate the recorders by feature (`queues` vs `requests`/`queries`) so a
queue-only install does not record routes. Horizon then follows the removal
path above.

## 2. captcha vs honeypot — MERGE-UNIFY (honeypot → captcha)

Evidence: both are form bot/spam protection with the same two integration
points — a validation rule (`captcha/src/rule.rs` `CaptchaRule`,
`honeypot/src/rule.rs` `HoneypotRule`, both `laravel::validation::ValidationRule`)
and middleware (`middleware.rs` in both). Captcha = external providers
(reCAPTCHA/Turnstile/hCaptcha, feature-gated drivers in `src/providers/`);
honeypot = self-hosted hidden field + signed time token (`honeypot.rs`,
hmac/sha2). Dep counts 275 + 278, union 279.

Reason: one purpose — *prove a form submission is human* — with two
strategies a user routinely combines on the same form. They belong as
drivers of one package exactly like captcha's three providers already are:
`honeypot` becomes a fourth, feature-gated driver (its hmac/sha2/hex/subtle/
getrandom and the minijinja template-helper feature stay behind that feature
so provider-only installs do not grow). One rule type, one middleware, one
config. Honeypot follows the removal path.

## 3. translatable vs localization — MERGE-UNIFY (translatable → localization)

Evidence: both define their own incompatible validated `Locale` type with
the same BCP-47 normalization (`translatable/src/locale.rs` 359 lines,
`localization/src/locale.rs` 196 lines — same parse/language/parent logic,
different error types), so an app using both cannot pass one crate's locale
to the other. Localization = message catalogs/plurals, negotiation, localized
URLs, hreflang (`catalog.rs`, `negotiator.rs`, `routes.rs`, no database);
translatable = per-locale model attributes as JSON with fallback chains
(`translatable.rs`, `translations.rs`, database+sqlite). Dep counts
283 + 275, union 284.

Reason: one purpose — *the app in more than one language* — and the split
actively harms it via two `Locale` types. Survivor is localization with one
unified `Locale`; translatable becomes a feature-gated module
(`translatable` feature pulling database+sqlite, off by default so
catalog/URL-only installs stay database-free). Translatable follows the
removal path.

## 4. sitemap's internal crawler vs rupirate-crawler — INTERNAL-DEDUP

Evidence: `sitemap/src/crawler.rs` is 1,046 hand-rolled lines (same-host
link following, robots, nofollow, `<base href>`, bounded concurrency via
framework HTTP) duplicating `rupirate-crawler` (4,223 lines: `crawler.rs`,
`parser.rs`, `profile.rs`, `queue.rs`, `throttle.rs`, `ssrf.rs`). Sitemap's
own `robots.rs` (413 lines) even documents itself as vendored because
robots-txt "is not published yet" — that reason is now stale; robots-txt
0.2.0 is live. Site-search already proves the pattern: it depends on
rupirate-crawler and wraps the blocking crawl in `spawn_blocking`
(tokio rt only).

Reason: sitemap's purpose is *generating sitemap XML*; crawling is an input
method, and the ecosystem already has exactly one crawler. Sitemap should
depend on rupirate-crawler behind a `crawl` feature (off by default —
manual sitemap users currently pull only laravel + thiserror + flate2 and
must not inherit reqwest/regex/url), adapting `CrawlOptions`/`has_crawled`
onto the crawler's Observer/profile API, and delete `crawler.rs` +
`robots.rs`. No package removed; ~1,450 duplicated lines deleted.

## 5. robots handling in crawler / site-search vs rupirate-robots-txt — INTERNAL-DEDUP; robots-txt KEEP SEPARATE

Evidence: three robots implementations — `crawler/src/robots.rs` (367
lines, near-copy of sitemap's including meta/X-Robots-Tag nofollow),
`site-search/src/crawl.rs` `robots_tag_noindex` (hand-rolled header parse),
and the canonical `rupirate-robots-txt` (2,740 lines: `txt.rs` parser +
builder/generator, `meta.rs`, `headers.rs`, combined `Robots` checker,
framework-free; deps thiserror/reqwest/url).

Reason: robots-txt is the one package for the robots purpose and the other
two are partial copies that will drift on RFC 9309 edge cases. Crawler
should depend on robots-txt (reqwest/url already in its tree; net add is
nothing it does not already carry) and delete its `robots.rs`; site-search
gets it transitively via crawler or directly for the header check.
Robots-txt itself stays: parsing/**generating** robots.txt and checking
meta/header directives is a standalone SEO purpose used without crawling,
and merging it into crawler would force regex + the crawl engine on
robots-only users — a wrong merge.

## 6. medialibrary + og-image image handling vs rupirate-image

### medialibrary — INTERNAL-DEDUP (use rupirate-image core)
Evidence: medialibrary depends on the raw `image` crate and hand-rolls
conversions in `media.rs` (~500 lines of resize/crop/watermark/encode:
`resize_to_fill`, `imageops::overlay`, Jpeg/WebP encoders, decode limits)
plus format-name mapping in `jobs.rs` — all of which rupirate-image already
provides as a framework-free core (`transform.rs`, `watermark.rs`,
`encode.rs`, `limits.rs`; default features = [], 87 unique deps, no
laravel-rust). `render.rs` also shells out to `ffmpeg` directly for video
frames, duplicating rupirate-ffmpeg's `thumbnail.rs`.

Reason: medialibrary's purpose is *attaching files/conversions to models*;
pixel manipulation is rupirate-image's purpose. Depend on rupirate-image
core (no `laravel` feature needed — medialibrary already has the framework)
and delete the hand-rolled ops; optionally put the video-frame path behind
a feature using rupirate-ffmpeg. The `pdftoppm` first-page path has no
sibling equivalent and stays.

### og-image — MERGE-UNIFY (og-image → image)
Evidence: og-image (2,042 lines) renders a 1200×630 title/subtitle image
from scratch on `image` + `ab_glyph` (`og_image.rs` 1,616 lines: canvas,
text layout/drawing, PNG/JPEG/WebP/SVG encode, caching), while
rupirate-image already has canvas creation (`Image::solid`), drawing
primitives (`effects.rs` rectangles/circles/lines — but no text), and the
same encoders. Og-image also hard-depends on laravel-rust for its
provider/http/commands, so even its pure rendering cannot be used
framework-free today. Dep counts: image 87 (framework-free), og-image 346.

Reason: rendering text onto an image *is* image manipulation — the missing
primitive in rupirate-image is `draw_text`, and OG is a preset (size +
layout) on top of it. Merge as: `text` feature in rupirate-image
(ab_glyph optional, off by default so the 87-dep core does not grow),
an `og` preset module, and og-image's provider/http/commands behind
image's existing non-default `laravel` feature. Og-image follows the
removal path. (This also gives medialibrary/codes a text primitive instead
of a third renderer.)

## 7. site-search vs framework search — KEEP SEPARATE

Evidence: `site-search/src/lib.rs` documents the boundary itself: framework
`laravel::search` searches your own models (database/Meilisearch/Typesense,
sync on writes); site-search crawls rendered pages into an in-memory
inverted index (`search.rs`, `html.rs`, `crawl.rs` on rupirate-crawler) for
content with no model behind it. The trait collision was already fixed
(`Indexable`, with `Searchable` deprecated alias noting the framework owns
that name).

Reason: purposes genuinely differ — model search vs rendered-page search —
and the crate neither duplicates the framework engine nor hides the
boundary. Keep; the only action is the robots dedup in §5.

## 8. Auth cluster — KEEP SEPARATE (all five, plus suspicious-login)

Evidence and distinct purposes:
- **sanctum** (1,866 lines): first-party personal access tokens with
  abilities/expiry + SPA cookie auth on the framework RequestGuard
  (`models.rs`, `guard.rs`, `middleware.rs`).
- **passport** (13,504 lines): a full OAuth2 **server** — authorization
  codes + PKCE, client credentials, refresh, scopes, introspection,
  DPoP/mTLS/SAML (`passport.rs`, `jwt.rs`, `dpop.rs`). Its
  `personal_access_token` overlaps sanctum's concept, but as one grant
  inside an OAuth server.
- **fortify** (2,400 lines): headless session-auth flows — registration,
  throttled login, password reset, email verification, TOTP 2FA
  (`two_factor.rs`).
- **passkeys** (2,444 lines): WebAuthn ceremonies/credential store
  (`ceremony.rs`, `verify.rs`, ring); explicitly hands the session login
  back to the framework guard/fortify.
- **impersonate** (1,120 lines): admin log-in-as with session safety and
  audit events (`impersonation.rs`).
- **suspicious-login** (5,490 lines): login risk detection (new
  device/location scoring, blocking), not an auth mechanism.

Reason: five different purposes (API tokens / OAuth delegation / session
flows / passwordless credentials / admin impersonation), each composing
with the framework guard rather than reimplementing it. Merging sanctum
into passport is the canonical wrong merge: it would force JWT/RSA/OAuth
machinery on every simple-token user. The one real overlap — passport PATs
vs sanctum PATs — is a choose-one documentation point ("installing both
for personal tokens is duplication in your app"), not a package merge.

## 9. settings vs tenancy TenantStore — KEEP SEPARATE

Evidence: settings (2,794 lines) is typed, cached, optionally encrypted
app settings with groups, locked keys, migrations, and pluggable stores
(`settings.rs`, `stores.rs` Database/Memory/Redis, `encrypted.rs`,
`migrator.rs`). `tenancy/src/store.rs` TenantStore is 222 lines: a string
KV table inside the **current tenant's own database**, erroring when no
tenant is current, so isolation and tenant deletion come from the database
boundary itself.

Reason: purposes differ — application configuration vs per-tenant data
isolation. TenantStore's value is precisely that it lives in the tenant DB
with zero settings machinery; routing it through settings would couple
tenancy to settings' cache/encryption/migration surface and still need the
tenant-connection logic. Keep both. (If a user wants typed settings per
tenant, settings' `SettingsStore` trait is the seam — an adapter in the
app, not a merge.)

## 10. feed vs sitemap — KEEP SEPARATE

Evidence: feed (1,904 lines) renders RSS/Atom/JSON syndication
(`feed.rs` Feed/FeedItem/Enclosure, `registry.rs`); sitemap (3,804 lines)
renders sitemap urlsets/indexes with image/video/news extensions and the
crawl input (§4). Only shared code is a ~15-line XML escaper each
(`feed.rs:997`, `sitemap.rs:715`).

Reason: different protocols, different consumers (subscribers/readers vs
search engines), different content models. A merged "XML publishing"
package would be a grab-bag, not one purpose. Keep; the escaper is
helper-level duplication (see §16), not a merge reason.

## 11. backup vs db-dumper — KEEP SEPARATE (already correct)

Evidence: backup already depends on rupirate-db-dumper
(`backup/Cargo.toml`, `database.rs:19` uses `MysqlDumper`/`PostgresDumper`/
`MongoDumper`) and adds archiving, cleanup, monitoring, notifications
(`archive.rs`, `cleanup.rs`, `monitor.rs`). Db-dumper is framework-free
(only dep: thiserror) and dumps MySQL/Postgres/SQLite/Mongo via CLI tools.

Reason: this is the target pattern, not a problem: one package for dumping,
one for backup orchestration, composed by dependency. Merging db-dumper
into backup would force laravel-rust + zip + reqwest on dump-only users.
Keep both. Same logic keeps **browsershot** separate (§15).

## 12. analytics vs pulse — KEEP SEPARATE

Evidence: analytics (2,285 lines) is a GA4 Data API client — service-account
auth (`service_account.rs`, jsonwebtoken), property reports (visitors,
pageviews, referrers in `reports.rs`), `AnalyticsPeriod` date ranges. Pulse
records the app's own performance internally; it has no visitor/pageview
concepts at all.

Reason: external marketing analytics vs internal performance observability
— different data, different source, different audience. Keep. Minor note:
`analytics/src/period.rs` (179 lines) hand-rolls a date range while
rupirate-period exists, but it is GA4-string formatting, not interval
algebra; adding the dep buys nothing. Not a dedup.

## 13. comments vs tags vs model-states — KEEP SEPARATE

Evidence: comments = polymorphic threaded discussion with moderation and
reactions (`comment.rs`, `moderation.rs`, `reactions.rs`); tags = typed
ordered labelling of any model (`taggable.rs`, `store.rs`); model-states =
typed state machines with transition guards/hooks (`has_states.rs`,
`transitions.rs`). Same for the neighbouring model-trait crates scanned:
sortable (order column), nestedset (tree ranges), sluggable (unique slugs),
activitylog (model-change audit diffs) — each one model behaviour.

Reason: these share only the "trait on a model" shape, which is the
framework's extension pattern, not a purpose. Merging them creates a
model-features grab-bag every user pays for in tables and config. Keep all.

## 14. Full-list scan — other smells checked

- **health vs pulse/horizon/ssl-certificate — KEEP.** Health is up/down
  checks with thresholds, stored results and alerting (`checks/` database,
  cache, queue, disk, http, heartbeat); pulse is performance metrics;
  ssl-certificate is a framework-free cert fetch/validate (rustls +
  x509-parser). Health's queue check is a third small copy of queue-depth
  reading, but ~30 lines against the framework manager does not justify a
  dependency on pulse. An optional ssl check inside health via
  ssl-certificate is a feature idea, not duplication.
- **suspicious-login vs geoip — INTERNAL-DEDUP (optional).**
  `suspicious-login/src/location.rs` defines a `Locator` trait with only
  Cloudflare-header and no-op implementations and tells apps to implement
  geolocation themselves — while rupirate-geoip is exactly that purpose.
  Ship an optional `geoip` feature adapter; keep both packages (risk
  detection vs geolocation).
- **newsletter's Mailcoach driver vs mailcoach-sdk — flag for the mailcoach
  group audit.** `newsletter/src/drivers/mailcoach.rs` (478 lines)
  hand-rolls Mailcoach list API calls and documents composing with
  mailcoach-sdk for everything else. If the mailcoach pair merges into one
  SDK, newsletter's driver should consume it instead of its own HTTP layer.
- **permission "audit logging" vs activitylog — docs overclaim, not
  duplication.** Permission's README/description claim audit logging of
  grants/revokes, but there is no audit code in `permission/src/`. Either
  implement via activitylog events or drop the claim; activitylog itself
  (model-change diffs) is a distinct purpose and stays.
- **codes' hand-rolled PNG encoder — KEEP.** `codes/src/png.rs` (139
  lines) deliberately avoids the `image` dependency tree for flat
  two-colour codes; that is dep discipline, not a duplicated purpose.
- **money vs cashier — no overlap.** Cashier does not use rupirate-money
  (amounts are provider-shaped); money (minor units, allocation, exchange)
  is its own purpose. Optional future composition, not duplication.
- **Everything else scanned** (activitylog, cashier, csp, ffmpeg, geoip,
  holidays/opening-hours — already composed via optional dep, mailbox,
  markdown, mcp, nestedset, newsletter, opening-hours, period, permission,
  phone, push-notifications, query-builder, response-cache, scramble,
  sluggable, smtp, sortable, ssl-certificate, tenancy): one purpose each,
  no second implementation of a sibling's purpose found. Mailbox/smtp/
  newsletter/push are inbound-webhook / SMTP transport / list management /
  push channels — distinct. Scramble (OpenAPI from routes) vs mcp (MCP
  server) vs query-builder (filter params) — distinct.

## 15. Coordinator's optional candidates — recap

- **browsershot — KEEP.** Framework-free low-level Chrome engine
  (screenshots + PDFs, only thiserror/image/base64); rupirate-pdf already
  depends on it, and crawler's `JavaScriptRenderer` trait points at it.
  Merging into pdf loses screenshots and forces laravel-rust on engine
  users. One purpose, correctly composed.
- **og-image — MERGE into image** (§6).
- **db-dumper — KEEP** (§11).
- **robots-txt — KEEP as canonical; others dedup into it** (§5).
- **horizon — MERGE into pulse** (§1).

## 16. Helper-level duplication (not package merges)

Noted for completeness; none justifies a package merge or a new
"support" crate (which would itself violate one-purpose): `secret.rs`
redacted-secret wrappers in 7 crates (captcha, geoip, mailbox, newsletter,
push-notifications, webhook-client, webhook-server), token-gated dashboard
auth in pulse/horizon/health (partly resolved by §1), SSRF/private-host
guards reimplemented in crawler, medialibrary download, webhook-server
destination, newsletter mailcoach driver, and XML/HTML escapers in
feed/sitemap/og-image/markdown. These are ~50-line patterns per crate;
the fix, if wanted, is framework-level helpers in laravel-rust, not
ecosystem restructuring.
