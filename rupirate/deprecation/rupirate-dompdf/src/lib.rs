//! Deprecated: `rupirate-dompdf` merged into `rupirate-pdf` and is removed.
//!
//! This final 0.4.0 release is a pointer only: it carries no
//! API. PDF generation is one package now: `rupirate-pdf` 0.4.0 with engine features — `chrome` for headless Chrome, `printpdf` for the in-process engine this crate carried. No re-export shim is offered: the API itself was unified away (one `Pdf` builder vocabulary for both engines), so a fake-compatible shim would keep the parallel vocabulary alive. Through the facade, `pdf_printpdf` replaces `dompdf`.
//!
//! This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.
