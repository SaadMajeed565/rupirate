# rupirate

Native Rust packages for [Laravel Rust](https://laravel.com/rust): the Laravel PHP ecosystem, rebuilt as Rust crates. Auth, billing, permissions, media, tenancy, PDFs, spreadsheets and more — 38 packages behind one dependency.

Not affiliated with Laravel or Taylor Otwell.

## Quick start

Add the facade with only the features you need. Each feature enables one package; nothing is compiled that you do not enable, and there is no `all` feature.

```toml
[dependencies]
rupirate = { version = "0.3.1", features = ["sanctum", "permission", "medialibrary"] }
```

```rust
use rupirate::sanctum::{Sanctum, SanctumConfig};
```

Prefer a single crate? Every package also works on its own, for example `cargo add rupirate-sanctum`. Code examples in each package guide use the facade paths; direct-install users replace `rupirate::<module>::` with `rupirate_<name>::`.

## Packages

| Package | Version | What it does | Docs |
|---|---|---|---|
| [rupirate-activitylog](rupirate/rupirate-activitylog/) | 0.2.1 | Audit log of model changes with diffs | [Guide](rupirate/rupirate-activitylog/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-activitylog) |
| [rupirate-analytics](rupirate/rupirate-analytics/) | 0.2.1 | Google Analytics 4 reporting | [Guide](rupirate/rupirate-analytics/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-analytics) |
| [rupirate-backup](rupirate/rupirate-backup/) | 0.2.1 | App and database backups to local disk | [Guide](rupirate/rupirate-backup/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-backup) |
| [rupirate-browsershot](rupirate/rupirate-browsershot/) | 0.1.5 | Headless-Chrome screenshots and PDFs via the Chrome CLI | [Guide](rupirate/rupirate-browsershot/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-browsershot) |
| [rupirate-cashier](rupirate/rupirate-cashier/) | 0.4.1 | Subscriptions and billing for Laravel Rust: a fluent wrapper over the Stripe HTTP API… | [Guide](rupirate/rupirate-cashier/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-cashier) |
| [rupirate-crawler](rupirate/rupirate-crawler/) | 0.1.5 | A small web crawler: fetch pages, follow links, observe responses | [Guide](rupirate/rupirate-crawler/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-crawler) |
| [rupirate-db-dumper](rupirate/rupirate-db-dumper/) | 0.1.5 | Dump MySQL, PostgreSQL, SQLite and MongoDB databases via their CLI tools | [Guide](rupirate/rupirate-db-dumper/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-db-dumper) |
| [rupirate-dompdf](rupirate/rupirate-dompdf/) | 0.2.1 | PDFs from HTML for Laravel Rust, in the spirit of barryvdh/laravel-dompdf — rendered with… | [Guide](rupirate/rupirate-dompdf/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-dompdf) |
| [rupirate-excel](rupirate/rupirate-excel/) | 0.2.1 | Spreadsheet import/export for Laravel Rust: XLSX/XLS/ODS/CSV/TSV read, XLSX/CSV/TSV write,… | [Guide](rupirate/rupirate-excel/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-excel) |
| [rupirate-feed](rupirate/rupirate-feed/) | 0.2.1 | RSS, Atom and JSON feeds | [Guide](rupirate/rupirate-feed/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-feed) |
| [rupirate-holidays](rupirate/rupirate-holidays/) | 0.1.5 | Holiday calendars: country and year to holiday dates, regions, business days, and custom… | [Guide](rupirate/rupirate-holidays/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-holidays) |
| [rupirate-honeypot](rupirate/rupirate-honeypot/) | 0.2.1 | Spam protection for forms with a honeypot field and a time check | [Guide](rupirate/rupirate-honeypot/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-honeypot) |
| [rupirate-image](rupirate/rupirate-image/) | 0.2.1 | Image manipulation for Laravel Rust: read an image, chain operations on it, encode it | [Guide](rupirate/rupirate-image/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-image) |
| [rupirate-image-optimizer](rupirate/rupirate-image-optimizer/) | 0.1.5 | Optimize images via CLI tools | [Guide](rupirate/rupirate-image-optimizer/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-image-optimizer) |
| [rupirate-mailcoach-mailer](rupirate/rupirate-mailcoach-mailer/) | 0.2.1 | Transactional mail through Mailcoach | [Guide](rupirate/rupirate-mailcoach-mailer/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-mailcoach-mailer) |
| [rupirate-mailcoach-sdk](rupirate/rupirate-mailcoach-sdk/) | 0.2.1 | Mailcoach API client | [Guide](rupirate/rupirate-mailcoach-sdk/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-mailcoach-sdk) |
| [rupirate-medialibrary](rupirate/rupirate-medialibrary/) | 0.3.1 | Attach files and image conversions to models | [Guide](rupirate/rupirate-medialibrary/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-medialibrary) |
| [rupirate-og-image](rupirate/rupirate-og-image/) | 0.2.1 | Open Graph images for Laravel Rust: render 1200x630 social-share images (PNG or SVG) with a… | [Guide](rupirate/rupirate-og-image/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-og-image) |
| [rupirate-opening-hours](rupirate/rupirate-opening-hours/) | 0.1.5 | Business opening-hours logic: is it open now, when does it open next | [Guide](rupirate/rupirate-opening-hours/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-opening-hours) |
| [rupirate-passport](rupirate/rupirate-passport/) | 0.3.1 | A full OAuth2 server for Laravel Rust: authorization codes (+PKCE), client credentials,… | [Guide](rupirate/rupirate-passport/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-passport) |
| [rupirate-pdf](rupirate/rupirate-pdf/) | 0.2.1 | PDF from HTML, a view, or a URL via headless Chrome, Browsershot-style, for Laravel Rust | [Guide](rupirate/rupirate-pdf/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-pdf) |
| [rupirate-pdf-to-text](rupirate/rupirate-pdf-to-text/) | 0.1.5 | Extract plain text from PDF files | [Guide](rupirate/rupirate-pdf-to-text/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-pdf-to-text) |
| [rupirate-period](rupirate/rupirate-period/) | 0.1.5 | Date periods and intervals: overlap, contains, boundaries | [Guide](rupirate/rupirate-period/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-period) |
| [rupirate-permission](rupirate/rupirate-permission/) | 0.4.1 | Database-backed roles and permissions with checks, route middleware, and audit logging | [Guide](rupirate/rupirate-permission/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-permission) |
| [rupirate-response-cache](rupirate/rupirate-response-cache/) | 0.2.1 | Full-page response caching for Laravel Rust: cache GET/HEAD responses in the app cache and… | [Guide](rupirate/rupirate-response-cache/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-response-cache) |
| [rupirate-robots-txt](rupirate/rupirate-robots-txt/) | 0.1.5 | Parse robots.txt, robots meta tags and X-Robots-Tag headers | [Guide](rupirate/rupirate-robots-txt/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-robots-txt) |
| [rupirate-sanctum](rupirate/rupirate-sanctum/) | 0.4.1 | API-token authentication for Laravel Rust, in the spirit of laravel/sanctum — personal… | [Guide](rupirate/rupirate-sanctum/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-sanctum) |
| [rupirate-scramble](rupirate/rupirate-scramble/) | 0.2.1 | Auto-generated OpenAPI documentation for Laravel Rust, in the spirit of dedoc/scramble:… | [Guide](rupirate/rupirate-scramble/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-scramble) |
| [rupirate-settings](rupirate/rupirate-settings/) | 0.2.1 | Typed, cached key-value settings for Laravel Rust, backed by the database | [Guide](rupirate/rupirate-settings/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-settings) |
| [rupirate-simple-excel](rupirate/rupirate-simple-excel/) | 0.1.5 | Simple spreadsheet read/write: CSV, XLSX, XLS, and ODS | [Guide](rupirate/rupirate-simple-excel/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-simple-excel) |
| [rupirate-site-search](rupirate/rupirate-site-search/) | 0.2.1 | Site search for Laravel Rust: index pages and models in an in-memory inverted index and… | [Guide](rupirate/rupirate-site-search/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-site-search) |
| [rupirate-sitemap](rupirate/rupirate-sitemap/) | 0.2.1 | XML sitemaps for Laravel Rust: build urlsets and sitemap indexes by hand or by crawling the… | [Guide](rupirate/rupirate-sitemap/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-sitemap) |
| [rupirate-spatie-image](rupirate/rupirate-spatie-image/) | 0.1.5 | Image manipulation with a Spatie-style fluent API | [Guide](rupirate/rupirate-spatie-image/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-spatie-image) |
| [rupirate-spreadsheet-ods](rupirate/rupirate-spreadsheet-ods/) | 0.1.6 | ODS spreadsheet read/write | [Guide](rupirate/rupirate-spreadsheet-ods/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-spreadsheet-ods) |
| [rupirate-ssl-certificate](rupirate/rupirate-ssl-certificate/) | 0.1.5 | Fetch and validate SSL certificates for a host | [Guide](rupirate/rupirate-ssl-certificate/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-ssl-certificate) |
| [rupirate-suspicious-login](rupirate/rupirate-suspicious-login/) | 0.2.1 | Detect logins from new devices or locations for Laravel Rust, Spatie Suspicious Login style | [Guide](rupirate/rupirate-suspicious-login/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-suspicious-login) |
| [rupirate-tenancy](rupirate/rupirate-tenancy/) | 0.5.1 | Multi-tenancy for Laravel Rust, in the spirit of stancl/tenancy: tenant identification,… | [Guide](rupirate/rupirate-tenancy/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-tenancy) |
| rupirate-socialite | 0.2.2 | OAuth login providers (Google, GitHub, Microsoft, Facebook) | [crates.io](https://crates.io/crates/rupirate-socialite) |

The facade itself is [`rupirate` 0.3.1](rupirate/rupirate/) — [full guide](rupirate/rupirate/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate).

## How it is built

- Rust-native layout, not a PHP port of the file structure: a thin provider for wiring, logic in framework-free services, config as a typed section with env defaults.
- Every package ships tests, a README, a full guide and a changelog.
- Packages fill gaps in Laravel Rust rather than duplicating what the framework already does.

## License

MIT. See [LICENSE](rupirate/LICENSE).
