# rupirate-spreadsheet-ods — deprecated, merged

ODS spreadsheet read/write merged into [rupirate-excel](https://crates.io/crates/rupirate-excel) 0.5.0, where ODS is always on. This final release is a pointer only and carries no API; no drop-in shim is possible because the row/cell model is the unified typed one.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-spreadsheet-ods = "0.2"

# After (framework-free; add features = ["laravel"] only for the provider)
rupirate-excel = "0.5"
```

Migration map: `Ods::read` -> `SpreadsheetReader::create(path).read()` plus `string_rows()` for strings; typed reads -> the typed reader; `write`/`write_bytes` -> `SpreadsheetWriter` / `to_ods_bytes`; `Cell::Boolean` -> `Bool`, `Cell::Date(iso)` -> `DateTime(serial)`. The full table is in the excel documentation. Through the facade, `excel` replaces `spreadsheet_ods`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-spreadsheet-ods/LICENSE).
