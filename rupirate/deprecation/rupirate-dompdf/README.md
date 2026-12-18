# rupirate-dompdf — deprecated, merged

PDF generation merged into [rupirate-pdf](https://crates.io/crates/rupirate-pdf) 0.4.0: the printpdf engine this crate carried is its `printpdf` feature, next to the `chrome` engine, on one `Pdf` builder vocabulary. This final release is a pointer only and carries no API.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-dompdf = "0.3"

# After (no browser; add "laravel" for the provider/views/downloads)
rupirate-pdf = { version = "0.4", default-features = false, features = ["printpdf"] }
```

Through the facade, `pdf_printpdf` replaces `dompdf` (the bare `pdf` feature is the Chrome engine plus Laravel Rust). The pdf documentation carries the call-by-call migration table.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-dompdf/LICENSE).
