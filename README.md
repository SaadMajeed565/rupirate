# rupirate

Native Rust packages for [Laravel Rust](https://laravel.com/rust). Auth, billing, permissions, media, tenancy, PDFs, spreadsheets, and more: 57 packages behind one dependency, each behind its own feature, so you compile only what you enable.

## Quick start

Add the facade with only the features you need. Each feature enables one package; nothing is compiled that you do not enable, and there is no `all` feature.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["sanctum", "permission", "medialibrary"] }
```

```rust
use rupirate::sanctum::{Sanctum, SanctumConfig};
```

Prefer a single crate? Every package also works on its own, for example `cargo add rupirate-sanctum`. Code examples in each package guide use the facade paths; direct-install users replace `rupirate::<module>::` with `rupirate_<name>::`.

## Dependency manager

The facade also ships a `cargo rupirate` command for managing these packages in your project: list, add, remove, update, outdated, info, search, doctor, and init, editing your `Cargo.toml` while preserving its comments and formatting. Versions default to the latest lines, and you set a chosen version manually when you need one:

```bash
cargo install rupirate --features cli
cargo rupirate add sanctum medialibrary
cargo rupirate list
cargo rupirate update sanctum            # update one package to the latest line
cargo rupirate update sanctum --to 0.3.1   # pin or downgrade to a chosen version
cargo rupirate add sanctum --version 0.3.1 # install at a chosen version
cargo rupirate doctor
```

Naming a removed package answers with its survivor instead of a bare error, and `doctor` flags removed features and direct dependencies with the same pointer.

## Packages

| Package | Version | What it does | Docs |
|---|---|---|---|
| [rupirate-activitylog](rupirate/rupirate-activitylog/) | 0.3.1 | Audit log of model changes with diffs | [Guide](rupirate/rupirate-activitylog/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-activitylog) |
| [rupirate-analytics](rupirate/rupirate-analytics/) | 0.3.1 | Google Analytics 4 reporting | [Guide](rupirate/rupirate-analytics/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-analytics) |
| [rupirate-backup](rupirate/rupirate-backup/) | 0.3.1 | App and database backups to local disk | [Guide](rupirate/rupirate-backup/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-backup) |
| [rupirate-browsershot](rupirate/rupirate-browsershot/) | 0.1.7 | Headless-Chrome screenshots and PDFs via the Chrome CLI | [Guide](rupirate/rupirate-browsershot/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-browsershot) |
| [rupirate-captcha](rupirate/rupirate-captcha/) | 0.2.1 | reCAPTCHA, Turnstile and hCaptcha bot checks plus a self-hosted honeypot strategy, with validation rules and middleware | [Guide](rupirate/rupirate-captcha/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-captcha) |
| [rupirate-cashier](rupirate/rupirate-cashier/) | 0.5.1 | Subscriptions and billing over Stripe and Paddle, plus verified webhooks | [Guide](rupirate/rupirate-cashier/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-cashier) |
| [rupirate-codes](rupirate/rupirate-codes/) | 0.1.1 | QR codes and 1D barcodes as SVG and PNG, with signed image URLs | [Guide](rupirate/rupirate-codes/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-codes) |
| [rupirate-comments](rupirate/rupirate-comments/) | 0.1.1 | Polymorphic comments: threaded replies, moderation, reactions, spam hooks | [Guide](rupirate/rupirate-comments/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-comments) |
| [rupirate-crawler](rupirate/rupirate-crawler/) | 0.2.1 | A small web crawler: fetch pages, follow links, observe responses | [Guide](rupirate/rupirate-crawler/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-crawler) |
| [rupirate-csp](rupirate/rupirate-csp/) | 0.1.1 | Content-Security-Policy headers with nonces, report-only mode and violation reporting | [Guide](rupirate/rupirate-csp/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-csp) |
| [rupirate-db-dumper](rupirate/rupirate-db-dumper/) | 0.2.1 | Dump MySQL, PostgreSQL, SQLite and MongoDB via their CLI tools | [Guide](rupirate/rupirate-db-dumper/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-db-dumper) |
| [rupirate-excel](rupirate/rupirate-excel/) | 0.5.1 | Spreadsheet import/export: one typed API, XLSX/XLS/ODS/CSV/TSV read, XLSX/ODS/CSV/TSV write, fluent builders | [Guide](rupirate/rupirate-excel/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-excel) |
| [rupirate-feed](rupirate/rupirate-feed/) | 0.3.1 | RSS, Atom and JSON feeds | [Guide](rupirate/rupirate-feed/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-feed) |
| [rupirate-ffmpeg](rupirate/rupirate-ffmpeg/) | 0.1.1 | Video and audio transcoding through FFmpeg and FFprobe | [Guide](rupirate/rupirate-ffmpeg/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-ffmpeg) |
| [rupirate-fortify](rupirate/rupirate-fortify/) | 0.1.1 | Headless auth flows: registration, login, password reset, 2FA | [Guide](rupirate/rupirate-fortify/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-fortify) |
| [rupirate-geoip](rupirate/rupirate-geoip/) | 0.1.1 | IP geolocation over MaxMind, IP-API, IPinfo and ipapi.co drivers | [Guide](rupirate/rupirate-geoip/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-geoip) |
| [rupirate-health](rupirate/rupirate-health/) | 0.1.1 | Health checks with timeouts, stored results, alerting and a status endpoint | [Guide](rupirate/rupirate-health/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-health) |
| [rupirate-holidays](rupirate/rupirate-holidays/) | 0.2.1 | Holiday calendars: country and year to dates, regions, business days | [Guide](rupirate/rupirate-holidays/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-holidays) |
| [rupirate-image](rupirate/rupirate-image/) | 0.5.1 | One image package: manipulate, optimize, draw text, and render Open Graph images | [Guide](rupirate/rupirate-image/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-image) |
| [rupirate-impersonate](rupirate/rupirate-impersonate/) | 0.1.1 | Admin impersonation with session safety and audit events | [Guide](rupirate/rupirate-impersonate/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-impersonate) |
| [rupirate-localization](rupirate/rupirate-localization/) | 0.2.1 | Message catalogs, pluralization, locale negotiation, localized URLs, per-locale model attributes | [Guide](rupirate/rupirate-localization/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-localization) |
| [rupirate-mailbox](rupirate/rupirate-mailbox/) | 0.1.1 | Inbound email via Mailgun, Postmark, SendGrid, SES and Resend webhooks | [Guide](rupirate/rupirate-mailbox/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-mailbox) |
| [rupirate-mailcoach-sdk](rupirate/rupirate-mailcoach-sdk/) | 0.4.1 | Mailcoach API client and mail transport | [Guide](rupirate/rupirate-mailcoach-sdk/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-mailcoach-sdk) |
| [rupirate-markdown](rupirate/rupirate-markdown/) | 0.1.1 | Markdown to safe HTML with anchors, front matter and a .md view engine | [Guide](rupirate/rupirate-markdown/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-markdown) |
| [rupirate-mcp](rupirate/rupirate-mcp/) | 0.1.1 | Model Context Protocol servers over stdio and Streamable HTTP | [Guide](rupirate/rupirate-mcp/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-mcp) |
| [rupirate-medialibrary](rupirate/rupirate-medialibrary/) | 0.4.1 | Attach files and image conversions to models | [Guide](rupirate/rupirate-medialibrary/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-medialibrary) |
| [rupirate-model-states](rupirate/rupirate-model-states/) | 0.1.1 | Typed state machines: allowed transitions, guards, hooks | [Guide](rupirate/rupirate-model-states/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-model-states) |
| [rupirate-money](rupirate/rupirate-money/) | 0.1.1 | Currency-safe money: minor units, checked arithmetic, exchange rates | [Guide](rupirate/rupirate-money/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-money) |
| [rupirate-nestedset](rupirate/rupirate-nestedset/) | 0.1.1 | Nested-set trees: range queries, transactional moves, repair | [Guide](rupirate/rupirate-nestedset/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-nestedset) |
| [rupirate-newsletter](rupirate/rupirate-newsletter/) | 0.1.1 | Mailing lists over Mailchimp, MailerLite, Brevo and Mailcoach | [Guide](rupirate/rupirate-newsletter/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-newsletter) |
| [rupirate-opening-hours](rupirate/rupirate-opening-hours/) | 0.2.1 | Business opening-hours logic: open now, opens next | [Guide](rupirate/rupirate-opening-hours/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-opening-hours) |
| [rupirate-passkeys](rupirate/rupirate-passkeys/) | 0.1.1 | Passkeys (WebAuthn) registration and passwordless authentication | [Guide](rupirate/rupirate-passkeys/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-passkeys) |
| [rupirate-passport](rupirate/rupirate-passport/) | 0.4.1 | A full OAuth2 server: codes + PKCE, client credentials, refresh, PATs | [Guide](rupirate/rupirate-passport/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-passport) |
| [rupirate-pdf](rupirate/rupirate-pdf/) | 0.4.1 | PDF generation from HTML, a view, a file, or a URL: Chrome or printpdf engine | [Guide](rupirate/rupirate-pdf/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-pdf) |
| [rupirate-pdf-to-text](rupirate/rupirate-pdf-to-text/) | 0.2.1 | Extract plain text from PDF files | [Guide](rupirate/rupirate-pdf-to-text/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-pdf-to-text) |
| [rupirate-period](rupirate/rupirate-period/) | 0.2.1 | Date periods and intervals: overlap, contains, boundaries | [Guide](rupirate/rupirate-period/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-period) |
| [rupirate-permission](rupirate/rupirate-permission/) | 0.5.1 | Database-backed roles and permissions with middleware | [Guide](rupirate/rupirate-permission/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-permission) |
| [rupirate-phone](rupirate/rupirate-phone/) | 0.1.1 | Phone parsing, validation and formatting (E.164, national, international) | [Guide](rupirate/rupirate-phone/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-phone) |
| [rupirate-pulse](rupirate/rupirate-pulse/) | 0.2.1 | Performance and queue-operations dashboard: slow routes, queries and jobs, exceptions, usage, failed jobs | [Guide](rupirate/rupirate-pulse/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-pulse) |
| [rupirate-push-notifications](rupirate/rupirate-push-notifications/) | 0.1.1 | Push notifications over FCM, APNs and Web Push (VAPID) | [Guide](rupirate/rupirate-push-notifications/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-push-notifications) |
| [rupirate-query-builder](rupirate/rupirate-query-builder/) | 0.1.1 | Allow-listed filter, sort, include and fields query parameters | [Guide](rupirate/rupirate-query-builder/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-query-builder) |
| [rupirate-response-cache](rupirate/rupirate-response-cache/) | 0.3.1 | Full-page response caching for GET/HEAD responses | [Guide](rupirate/rupirate-response-cache/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-response-cache) |
| [rupirate-robots-txt](rupirate/rupirate-robots-txt/) | 0.2.1 | Parse robots.txt, robots meta tags and X-Robots-Tag headers | [Guide](rupirate/rupirate-robots-txt/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-robots-txt) |
| [rupirate-sanctum](rupirate/rupirate-sanctum/) | 0.5.1 | API-token authentication: personal access tokens with abilities and expiry | [Guide](rupirate/rupirate-sanctum/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-sanctum) |
| [rupirate-scramble](rupirate/rupirate-scramble/) | 0.3.1 | Auto-generated OpenAPI documentation from the route table | [Guide](rupirate/rupirate-scramble/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-scramble) |
| [rupirate-settings](rupirate/rupirate-settings/) | 0.3.1 | Typed, cached key-value settings backed by the database | [Guide](rupirate/rupirate-settings/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-settings) |
| [rupirate-site-search](rupirate/rupirate-site-search/) | 0.3.1 | Site search over an in-memory inverted index | [Guide](rupirate/rupirate-site-search/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-site-search) |
| [rupirate-sitemap](rupirate/rupirate-sitemap/) | 0.3.1 | XML sitemaps: urlsets and sitemap indexes by hand or by crawling | [Guide](rupirate/rupirate-sitemap/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-sitemap) |
| [rupirate-sluggable](rupirate/rupirate-sluggable/) | 0.1.1 | Unique URL slugs generated from model fields on save | [Guide](rupirate/rupirate-sluggable/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-sluggable) |
| [rupirate-smtp](rupirate/rupirate-smtp/) | 0.1.1 | SMTP mail transport with STARTTLS, implicit TLS and AUTH mechanisms | [Guide](rupirate/rupirate-smtp/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-smtp) |
| [rupirate-socialite](rupirate/rupirate-socialite/) | 0.4.1 | OAuth login: Google, GitHub, Microsoft built in, Facebook and extra drivers feature-gated, redirect and callback routes | [Guide](rupirate/rupirate-socialite/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-socialite) |
| [rupirate-sortable](rupirate/rupirate-sortable/) | 0.1.1 | Ordered models: order column, move up/down/to position, reorder API | [Guide](rupirate/rupirate-sortable/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-sortable) |
| [rupirate-ssl-certificate](rupirate/rupirate-ssl-certificate/) | 0.2.1 | Fetch and validate SSL certificates for a host | [Guide](rupirate/rupirate-ssl-certificate/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-ssl-certificate) |
| [rupirate-suspicious-login](rupirate/rupirate-suspicious-login/) | 0.3.1 | Detect logins from new devices or locations | [Guide](rupirate/rupirate-suspicious-login/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-suspicious-login) |
| [rupirate-tags](rupirate/rupirate-tags/) | 0.1.1 | Typed, ordered tags for any model: attach, detach, sync, query | [Guide](rupirate/rupirate-tags/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-tags) |
| [rupirate-tenancy](rupirate/rupirate-tenancy/) | 0.6.1 | Multi-tenancy: identification, per-tenant databases, scoping | [Guide](rupirate/rupirate-tenancy/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-tenancy) |
| [rupirate-webhook](rupirate/rupirate-webhook/) | 0.1.1 | Send and receive signed webhooks: one HMAC-SHA256 scheme, retries, SSRF policy, dedup | [Guide](rupirate/rupirate-webhook/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate-webhook) |

The facade itself is [`rupirate` 0.5.0](rupirate/rupirate/): [full guide](rupirate/rupirate/DOCUMENTATION.md) · [crates.io](https://crates.io/crates/rupirate). All 57 packages live in this repository and are wired into the facade. One package for one purpose: the eleven crates that duplicated a survivor (dompdf, honeypot, horizon, image-optimizer, mailcoach-mailer, og-image, socialite-providers, spreadsheet-ods, translatable, webhook-client, webhook-server) merged into their survivors in 0.5.0 and were removed, each with one final deprecation release pointing at its survivor. Social login itself is built into Laravel Rust (Google, GitHub, Microsoft); `rupirate-socialite` adds the OAuth login API, the Facebook driver, the extra drivers as features, and ready-made routes.

## How it is built

- Rust-native layout: a thin provider for wiring, logic in framework-free services, config as a typed section with env defaults.
- Every package ships tests, a README, a full guide, and a changelog.
- Packages fill gaps in Laravel Rust rather than duplicating what the framework already does.

## License

MIT. See [LICENSE](rupirate/LICENSE).
