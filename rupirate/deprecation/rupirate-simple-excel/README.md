# rupirate-simple-excel (deprecated)

**This crate is deprecated.** It merged into
[rupirate-excel](https://crates.io/crates/rupirate-excel), first as its
`simple` module (0.4.0) and now into the one unified API (0.5.0, where
the `simple` module is gone: `SimpleExcelReader` is `SpreadsheetReader`,
`SimpleExcelWriter` is `SpreadsheetWriter`, string rows come from
`Sheet::string_rows()`). This 0.2.1 release is the final one: a
re-export shim over the 0.4 `simple` module so existing code keeps
compiling during the grace window. After a ~90-day grace window from the unified publish (facade 0.5.0), all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor. Migrate to
`rupirate-excel = "0.5"`; the excel documentation carries the full
migration table.

## Migration

Change the dependency:

```toml
# Before
[dependencies]
rupirate-simple-excel = "0.2"

# After — a plain install is framework-free. Add
# `features = ["laravel"]` only if you want the Laravel Rust provider
# and download responses from the typed API.
[dependencies]
rupirate-excel = "0.5"
```

Change the import path. No signatures changed:

```rust
// Before
use rupirate_simple_excel::{ReadLimits, Sheet, SimpleExcel, SimpleExcelReader, SimpleExcelWriter};

// After
use rupirate_excel::simple::{ReadLimits, Sheet, SimpleExcel, SimpleExcelReader, SimpleExcelWriter};
```

`SimpleExcel`, `SimpleExcelReader`, `SimpleExcelWriter`, and
`SimpleExcelError` are also re-exported at the `rupirate_excel` root,
so `use rupirate_excel::SimpleExcelReader;` works too. `Sheet` and
`ReadLimits` live only under `rupirate_excel::simple::`, because the
crate root already has typed types with those names. `CsvRows` and
`escape_csv_formula` are likewise under `rupirate_excel::simple::`.

Everything else is the same: read CSV, XLSX, XLS, and ODS as rows of
strings; write CSV and XLSX; fluent reader/writer builders; lazy CSV
streaming; read limits for untrusted files. For typed cells, formulas,
dates, and chunked imports, use the typed API at the `rupirate_excel`
root.

## Documentation

See the `simple` module section of
[DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-excel/DOCUMENTATION.md)
in `rupirate-excel`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-simple-excel/LICENSE).
