//! Deprecated: `rupirate-spreadsheet-ods` merged into `rupirate-excel` and is removed.
//!
//! This final 0.3.0 release is a pointer only: it carries no
//! API. ODS read/write is always on in `rupirate-excel` 0.5.0, on its one typed API. No drop-in shim is possible: `Sheet.rows: Vec<Vec<String>>` became typed cells (`Sheet::string_rows()` for the string view), `Cell::Boolean`/`Cell::Date` became `Bool`/`DateTime`, and the `Ods::*` statics became `SpreadsheetReader`/`SpreadsheetWriter` (or `Excel`). The excel migration table maps every call. Through the facade, `excel` replaces `spreadsheet_ods`.
//!
//! This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.
