//! Deprecated: use `rupirate-excel` instead.
//!
//! `rupirate-simple-excel` merged into
//! [`rupirate-excel`](https://crates.io/crates/rupirate-excel), first
//! as its `simple` module (0.4.0) and now into the one unified API
//! (0.5.0, where `simple` is gone). This final 0.2.1 release is a
//! re-export shim over the 0.4 `simple` module so existing code
//! keeps compiling during the grace window; migrate to
//! `rupirate-excel = "0.5"` (`SpreadsheetReader`/`SpreadsheetWriter`,
//! `Sheet::string_rows()`). After a ~90-day grace window from the
//! unified publish, all versions are yanked on the maintainer's
//! word.
//!
//! Migrate by changing the dependency and the import path; no
//! signatures changed:
//!
//! ```toml
//! # Before
//! rupirate-simple-excel = "0.2"
//!
//! # After (framework-free; add `features = ["laravel"]` only for the
//! # Laravel Rust provider and download responses)
//! rupirate-excel = "0.5"
//! ```
//!
//! ```ignore
//! // Before
//! use rupirate_simple_excel::{Sheet, SimpleExcelReader};
//!
//! // After
//! use rupirate_excel::simple::{Sheet, SimpleExcelReader};
//! // `SimpleExcel`, `SimpleExcelReader`, `SimpleExcelWriter`, and
//! // `SimpleExcelError` are also re-exported at the `rupirate_excel`
//! // root; `Sheet` and `ReadLimits` live only under `simple::`,
//! // because the root already has typed types with those names.
//! ```

#[deprecated(
    since = "0.2.0",
    note = "rupirate-simple-excel merged into rupirate-excel 0.4.0 as its `simple` module; use `rupirate_excel::simple` instead"
)]
pub use rupirate_excel::simple::*;
