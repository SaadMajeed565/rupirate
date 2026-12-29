//! The rupirate package registry: the single source of truth for every
//! package in the ecosystem.
//!
//! The facade wiring in `Cargo.toml` (optional dependencies and
//! features), the module re-exports in `src/lib.rs`, and the module
//! table in `DOCUMENTATION.md` must all agree with this table. That
//! agreement is not maintained by hand: `tests/registry_drift.rs`
//! parses all three files and fails when any of them drifts from
//! [`PACKAGES`]. Adding a package is therefore a data change here plus
//! the wiring the test asks for, never a hunt through the CLI code.
//!
//! The `cargo rupirate` command (the `cli` feature) reads this table
//! for `list`, `add`, `remove`, `update`, `outdated`, `info`,
//! `search`, and `doctor`, so the CLI can never offer a package the
//! facade does not wire, or miss one it does.

/// The facade crate version this registry ships with.
pub const FACADE_VERSION: &str = "0.7.0";

/// The version requirement the CLI writes for the facade itself.
pub const FACADE_VERSION_REQ: &str = "0.7";

/// Whether a package is wired into the facade yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Optional dependency, feature, and module re-export all exist.
    Wired,
    /// Known to the registry, not yet wired into the facade. The CLI
    /// lists it as pending and refuses to install it.
    Pending,
}

/// One rupirate package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Package {
    /// Short name, as users type it: `permission`, `query-builder`.
    pub name: &'static str,
    /// Module path segment: `rupirate::query_builder`.
    pub module: &'static str,
    /// Facade feature that enables the module.
    pub feature: &'static str,
    /// The standalone crate name: `rupirate-query-builder`.
    pub crate_name: &'static str,
    /// Current version of the package crate.
    pub version: &'static str,
    /// Version requirement the facade depends on it with, and the CLI
    /// writes for a direct dependency.
    pub version_req: &'static str,
    /// One-line description.
    pub description: &'static str,
    /// True when the crate lives in the rupirate workspace checkout.
    /// Every package currently wired is local; a crates.io-only
    /// package would set this to false and get a docs.rs link.
    pub local: bool,
    /// Wiring status in the facade.
    pub status: Status,
}

impl Package {
    /// True when the package can be installed through the facade.
    pub fn is_wired(&self) -> bool {
        self.status == Status::Wired
    }

    /// Documentation URL for the package.
    pub fn docs_url(&self) -> String {
        if self.local {
            format!(
                "https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/{}/DOCUMENTATION.md",
                self.crate_name
            )
        } else {
            format!("https://docs.rs/{}", self.crate_name)
        }
    }

    /// crates.io page URL for the package.
    pub fn crates_io_url(&self) -> String {
        format!("https://crates.io/crates/{}", self.crate_name)
    }
}

/// Every rupirate package, sorted by name. All 56 are wired into the
/// facade, and all 56 live in the workspace checkout. The 12 removed
/// crates (11 merged away in 0.5.0, plus `sanctum`, superseded by the
/// Laravel Rust framework in 0.7.0) are in [`REMOVED`], not here.
pub const PACKAGES: &[Package] = &[
    Package { name: "activitylog", module: "activitylog", feature: "activitylog", crate_name: "rupirate-activitylog", version: "0.5.0", version_req: "0.5", description: "Audit log of model changes with diffs", local: true, status: Status::Wired },
    Package { name: "analytics", module: "analytics", feature: "analytics", crate_name: "rupirate-analytics", version: "0.5.0", version_req: "0.5", description: "Google Analytics 4 reporting", local: true, status: Status::Wired },
    Package { name: "backup", module: "backup", feature: "backup", crate_name: "rupirate-backup", version: "0.5.0", version_req: "0.5", description: "App and database backups to local disk", local: true, status: Status::Wired },
    Package { name: "browsershot", module: "browsershot", feature: "browsershot", crate_name: "rupirate-browsershot", version: "0.2.0", version_req: "0.2", description: "Headless-Chrome screenshots and PDFs via the Chrome CLI", local: true, status: Status::Wired },
    Package { name: "captcha", module: "captcha", feature: "captcha", crate_name: "rupirate-captcha", version: "0.4.0", version_req: "0.4", description: "reCAPTCHA, Turnstile and hCaptcha bot checks plus a self-hosted honeypot strategy, with validation rules and middleware", local: true, status: Status::Wired },
    Package { name: "cashier", module: "cashier", feature: "cashier", crate_name: "rupirate-cashier", version: "0.7.0", version_req: "0.7", description: "Subscriptions and billing over Stripe and Paddle, plus verified webhooks", local: true, status: Status::Wired },
    Package { name: "codes", module: "codes", feature: "codes", crate_name: "rupirate-codes", version: "0.3.0", version_req: "0.3", description: "QR codes and 1D barcodes as SVG and PNG, with signed image URLs", local: true, status: Status::Wired },
    Package { name: "comments", module: "comments", feature: "comments", crate_name: "rupirate-comments", version: "0.3.0", version_req: "0.3", description: "Polymorphic comments: threaded replies, moderation, reactions, spam hooks", local: true, status: Status::Wired },
    Package { name: "crawler", module: "crawler", feature: "crawler", crate_name: "rupirate-crawler", version: "0.3.0", version_req: "0.3", description: "A small web crawler: fetch pages, follow links, observe responses", local: true, status: Status::Wired },
    Package { name: "csp", module: "csp", feature: "csp", crate_name: "rupirate-csp", version: "0.3.0", version_req: "0.3", description: "Content-Security-Policy headers with nonces, report-only mode and violation reporting", local: true, status: Status::Wired },
    Package { name: "db-dumper", module: "db_dumper", feature: "db_dumper", crate_name: "rupirate-db-dumper", version: "0.3.0", version_req: "0.3", description: "Dump MySQL, PostgreSQL, SQLite and MongoDB via their CLI tools", local: true, status: Status::Wired },
    Package { name: "excel", module: "excel", feature: "excel", crate_name: "rupirate-excel", version: "0.7.0", version_req: "0.7", description: "Spreadsheet import/export: one typed API, XLSX/XLS/ODS/CSV/TSV read, XLSX/ODS/CSV/TSV write, fluent builders", local: true, status: Status::Wired },
    Package { name: "feed", module: "feed", feature: "feed", crate_name: "rupirate-feed", version: "0.5.0", version_req: "0.5", description: "RSS, Atom and JSON feeds", local: true, status: Status::Wired },
    Package { name: "ffmpeg", module: "ffmpeg", feature: "ffmpeg", crate_name: "rupirate-ffmpeg", version: "0.3.0", version_req: "0.3", description: "Video and audio transcoding through FFmpeg and FFprobe", local: true, status: Status::Wired },
    Package { name: "fortify", module: "fortify", feature: "fortify", crate_name: "rupirate-fortify", version: "0.4.0", version_req: "0.4", description: "Headless auth flows Laravel Rust does not ship: registration, one-time login codes, enumeration-safe password reset/verification, distributed login budgets, gates over framework two-factor/password confirmation", local: true, status: Status::Wired },
    Package { name: "geoip", module: "geoip", feature: "geoip", crate_name: "rupirate-geoip", version: "0.3.0", version_req: "0.3", description: "IP geolocation over MaxMind, IP-API, IPinfo and ipapi.co drivers", local: true, status: Status::Wired },
    Package { name: "health", module: "health", feature: "health", crate_name: "rupirate-health", version: "0.3.0", version_req: "0.3", description: "Health checks with timeouts, stored results, alerting and a status endpoint", local: true, status: Status::Wired },
    Package { name: "holidays", module: "holidays", feature: "holidays", crate_name: "rupirate-holidays", version: "0.3.0", version_req: "0.3", description: "Holiday calendars: country and year to dates, regions, business days", local: true, status: Status::Wired },
    Package { name: "image", module: "image", feature: "image", crate_name: "rupirate-image", version: "0.7.0", version_req: "0.7", description: "One image package: manipulate, optimize, draw text, and render Open Graph images", local: true, status: Status::Wired },
    Package { name: "impersonate", module: "impersonate", feature: "impersonate", crate_name: "rupirate-impersonate", version: "0.3.0", version_req: "0.3", description: "Admin impersonation with session safety and audit events", local: true, status: Status::Wired },
    Package { name: "localization", module: "localization", feature: "localization", crate_name: "rupirate-localization", version: "0.4.0", version_req: "0.4", description: "Message catalogs, pluralization, locale negotiation, localized URLs, per-locale model attributes", local: true, status: Status::Wired },
    Package { name: "mailbox", module: "mailbox", feature: "mailbox", crate_name: "rupirate-mailbox", version: "0.3.0", version_req: "0.3", description: "Inbound email via Mailgun, Postmark, SendGrid, SES and Resend webhooks", local: true, status: Status::Wired },
    Package { name: "mailcoach-sdk", module: "mailcoach_sdk", feature: "mailcoach_sdk", crate_name: "rupirate-mailcoach-sdk", version: "0.6.0", version_req: "0.6", description: "Mailcoach API client and mail transport", local: true, status: Status::Wired },
    Package { name: "markdown", module: "markdown", feature: "markdown", crate_name: "rupirate-markdown", version: "0.3.0", version_req: "0.3", description: "Markdown to safe HTML with anchors, front matter and a .md view engine", local: true, status: Status::Wired },
    Package { name: "mcp", module: "mcp", feature: "mcp", crate_name: "rupirate-mcp", version: "0.3.0", version_req: "0.3", description: "Model Context Protocol servers over stdio and Streamable HTTP", local: true, status: Status::Wired },
    Package { name: "medialibrary", module: "medialibrary", feature: "medialibrary", crate_name: "rupirate-medialibrary", version: "0.6.0", version_req: "0.6", description: "Attach files and image conversions to models", local: true, status: Status::Wired },
    Package { name: "model-states", module: "model_states", feature: "model_states", crate_name: "rupirate-model-states", version: "0.3.0", version_req: "0.3", description: "Typed state machines: allowed transitions, guards, hooks", local: true, status: Status::Wired },
    Package { name: "money", module: "money", feature: "money", crate_name: "rupirate-money", version: "0.3.0", version_req: "0.3", description: "Currency-safe money: minor units, checked arithmetic, exchange rates", local: true, status: Status::Wired },
    Package { name: "nestedset", module: "nestedset", feature: "nestedset", crate_name: "rupirate-nestedset", version: "0.3.0", version_req: "0.3", description: "Nested-set trees: range queries, transactional moves, repair", local: true, status: Status::Wired },
    Package { name: "newsletter", module: "newsletter", feature: "newsletter", crate_name: "rupirate-newsletter", version: "0.3.0", version_req: "0.3", description: "Mailing lists over Mailchimp, MailerLite, Brevo and Mailcoach", local: true, status: Status::Wired },
    Package { name: "opening-hours", module: "opening_hours", feature: "opening_hours", crate_name: "rupirate-opening-hours", version: "0.3.0", version_req: "0.3", description: "Business opening-hours logic: open now, opens next", local: true, status: Status::Wired },
    Package { name: "passkeys", module: "passkeys", feature: "passkeys", crate_name: "rupirate-passkeys", version: "0.3.0", version_req: "0.3", description: "Passkeys (WebAuthn) registration and passwordless authentication", local: true, status: Status::Wired },
    Package { name: "passport", module: "passport", feature: "passport", crate_name: "rupirate-passport", version: "0.6.0", version_req: "0.6", description: "A full OAuth2 server: codes + PKCE, client credentials, refresh, PATs", local: true, status: Status::Wired },
    Package { name: "pdf", module: "pdf", feature: "pdf", crate_name: "rupirate-pdf", version: "0.6.0", version_req: "0.6", description: "PDF generation from HTML, a view, a file, or a URL: Chrome or printpdf engine", local: true, status: Status::Wired },
    Package { name: "pdf-to-text", module: "pdf_to_text", feature: "pdf_to_text", crate_name: "rupirate-pdf-to-text", version: "0.3.0", version_req: "0.3", description: "Extract plain text from PDF files", local: true, status: Status::Wired },
    Package { name: "period", module: "period", feature: "period", crate_name: "rupirate-period", version: "0.3.0", version_req: "0.3", description: "Date periods and intervals: overlap, contains, boundaries", local: true, status: Status::Wired },
    Package { name: "permission", module: "permission", feature: "permission", crate_name: "rupirate-permission", version: "0.7.0", version_req: "0.7", description: "Database-backed roles and permissions with middleware", local: true, status: Status::Wired },
    Package { name: "phone", module: "phone", feature: "phone", crate_name: "rupirate-phone", version: "0.3.0", version_req: "0.3", description: "Phone parsing, validation and formatting (E.164, national, international)", local: true, status: Status::Wired },
    Package { name: "pulse", module: "pulse", feature: "pulse", crate_name: "rupirate-pulse", version: "0.4.0", version_req: "0.4", description: "Performance and queue-operations dashboard: slow routes, queries and jobs, exceptions, usage, failed jobs", local: true, status: Status::Wired },
    Package { name: "push-notifications", module: "push_notifications", feature: "push_notifications", crate_name: "rupirate-push-notifications", version: "0.3.0", version_req: "0.3", description: "Push notifications over FCM, APNs and Web Push (VAPID)", local: true, status: Status::Wired },
    Package { name: "query-builder", module: "query_builder", feature: "query_builder", crate_name: "rupirate-query-builder", version: "0.3.0", version_req: "0.3", description: "Allow-listed filter, sort, include and fields query parameters", local: true, status: Status::Wired },
    Package { name: "response-cache", module: "response_cache", feature: "response_cache", crate_name: "rupirate-response-cache", version: "0.5.0", version_req: "0.5", description: "Full-page response caching for GET/HEAD responses", local: true, status: Status::Wired },
    Package { name: "robots-txt", module: "robots_txt", feature: "robots_txt", crate_name: "rupirate-robots-txt", version: "0.3.0", version_req: "0.3", description: "Parse robots.txt, robots meta tags and X-Robots-Tag headers", local: true, status: Status::Wired },
    Package { name: "scramble", module: "scramble", feature: "scramble", crate_name: "rupirate-scramble", version: "0.5.0", version_req: "0.5", description: "Auto-generated OpenAPI documentation from the route table", local: true, status: Status::Wired },
    Package { name: "settings", module: "settings", feature: "settings", crate_name: "rupirate-settings", version: "0.5.0", version_req: "0.5", description: "Typed, cached key-value settings backed by the database", local: true, status: Status::Wired },
    Package { name: "site-search", module: "site_search", feature: "site_search", crate_name: "rupirate-site-search", version: "0.5.0", version_req: "0.5", description: "Site search over an in-memory inverted index", local: true, status: Status::Wired },
    Package { name: "sitemap", module: "sitemap", feature: "sitemap", crate_name: "rupirate-sitemap", version: "0.5.0", version_req: "0.5", description: "XML sitemaps: urlsets and sitemap indexes by hand or by crawling", local: true, status: Status::Wired },
    Package { name: "sluggable", module: "sluggable", feature: "sluggable", crate_name: "rupirate-sluggable", version: "0.3.0", version_req: "0.3", description: "Unique URL slugs generated from model fields on save", local: true, status: Status::Wired },
    Package { name: "smtp", module: "smtp", feature: "smtp", crate_name: "rupirate-smtp", version: "0.3.0", version_req: "0.3", description: "SMTP mail transport with STARTTLS, implicit TLS and AUTH mechanisms", local: true, status: Status::Wired },
    Package { name: "socialite", module: "socialite", feature: "socialite", crate_name: "rupirate-socialite", version: "0.6.0", version_req: "0.6", description: "OAuth login in the Socialite style: Google, GitHub, Microsoft built in, Facebook and extra drivers feature-gated, redirect and callback routes", local: true, status: Status::Wired },
    Package { name: "sortable", module: "sortable", feature: "sortable", crate_name: "rupirate-sortable", version: "0.3.0", version_req: "0.3", description: "Ordered models: order column, move up/down/to position, reorder API", local: true, status: Status::Wired },
    Package { name: "ssl-certificate", module: "ssl_certificate", feature: "ssl_certificate", crate_name: "rupirate-ssl-certificate", version: "0.3.0", version_req: "0.3", description: "Fetch and validate SSL certificates for a host", local: true, status: Status::Wired },
    Package { name: "suspicious-login", module: "suspicious_login", feature: "suspicious_login", crate_name: "rupirate-suspicious-login", version: "0.5.0", version_req: "0.5", description: "Detect logins from new devices or locations", local: true, status: Status::Wired },
    Package { name: "tags", module: "tags", feature: "tags", crate_name: "rupirate-tags", version: "0.3.0", version_req: "0.3", description: "Typed, ordered tags for any model: attach, detach, sync, query", local: true, status: Status::Wired },
    Package { name: "tenancy", module: "tenancy", feature: "tenancy", crate_name: "rupirate-tenancy", version: "0.8.0", version_req: "0.8", description: "Multi-tenancy: identification, per-tenant databases, scoping", local: true, status: Status::Wired },
    Package { name: "webhook", module: "webhook", feature: "webhook", crate_name: "rupirate-webhook", version: "0.3.0", version_req: "0.3", description: "Send and receive signed webhooks: one HMAC-SHA256 scheme, retries, SSRF policy, dedup", local: true, status: Status::Wired },
];

/// Look a package up by any of its names: short name (`query-builder`),
/// module/feature form (`query_builder`), or crate name
/// (`rupirate-query-builder`). Case-insensitive.
pub fn find(query: &str) -> Option<&'static Package> {
    let q = query.trim().to_ascii_lowercase();
    PACKAGES
        .iter()
        .find(|p| p.name == q || p.module == q || p.feature == q || p.crate_name == q)
}

/// One crate removed from the facade: merged away in the
/// unified-merge program (facade 0.5.0), where one package for one
/// purpose meant the duplicate crate was removed rather than shimmed
/// forever, or superseded by the framework itself (`sanctum`, facade
/// 0.7.0). The CLI reads this table to point a user who names a
/// removed package at its survivor instead of answering with a bare
/// "unknown package".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removed {
    /// Short name users typed: `dompdf`, `webhook-client`.
    pub name: &'static str,
    /// The facade feature/module spelling it had: `webhook_client`.
    pub feature: &'static str,
    /// The standalone crate name: `rupirate-webhook-client`.
    pub crate_name: &'static str,
    /// Short name of the surviving package, or `laravel-rust` when
    /// the framework itself took the capability over.
    pub survivor: &'static str,
    /// Facade version that removed it: `0.5.0`, `0.7.0`.
    pub removed_in: &'static str,
    /// How it left, as a verb phrase before the survivor:
    /// `merged into`, `superseded by`.
    pub fate: &'static str,
    /// How to get the same capability now, in one line.
    pub hint: &'static str,
}

/// The 12 removed crates, sorted by name: 11 merged away in 0.5.0
/// and `sanctum`, superseded by the framework in 0.7.0. Each got one
/// final deprecation release; after a ~90-day grace window its
/// versions are yanked on the maintainer's word. Crates.io names
/// cannot be deleted, so the yanked tombstone is the floor.
pub const REMOVED: &[Removed] = &[
    Removed { name: "dompdf", feature: "dompdf", crate_name: "rupirate-dompdf", survivor: "pdf", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `pdf_printpdf` (or `rupirate-pdf` with its `printpdf` feature)" },
    Removed { name: "honeypot", feature: "honeypot", crate_name: "rupirate-honeypot", survivor: "captcha", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `captcha_honeypot` (or `rupirate-captcha` with its `honeypot` feature)" },
    Removed { name: "horizon", feature: "horizon", crate_name: "rupirate-horizon", survivor: "pulse", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `pulse_queues` (or `rupirate-pulse` with its `queues` feature)" },
    Removed { name: "image-optimizer", feature: "image_optimizer", crate_name: "rupirate-image-optimizer", survivor: "image", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `image_optimize` (or `rupirate-image` with `default-features = false, features = [\"optimize\"]` for the light install)" },
    Removed { name: "mailcoach-mailer", feature: "mailcoach_mailer", crate_name: "rupirate-mailcoach-mailer", survivor: "mailcoach-sdk", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `mailcoach_sdk_mailer` (or `rupirate-mailcoach-sdk` with its `mailer` feature)" },
    Removed { name: "og-image", feature: "og_image", crate_name: "rupirate-og-image", survivor: "image", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `image_og` (or `rupirate-image` with its `og` feature)" },
    Removed { name: "sanctum", feature: "sanctum", crate_name: "rupirate-sanctum", survivor: "laravel-rust", removed_in: "0.7.0", fate: "superseded by", hint: "use Laravel Rust 0.6+ framework personal access tokens and SPA session auth (`auth.tokens()`, scopes instead of abilities; stored tokens cannot migrate and must be reissued) — `rupirate-sanctum` 0.8.0 is a final pointer deprecation release with no API, and its documentation is the migration guide" },
    Removed { name: "socialite-providers", feature: "socialite_providers", crate_name: "rupirate-socialite-providers", survivor: "socialite", removed_in: "0.5.0", fate: "merged into", hint: "enable a facade driver feature such as `socialite_discord` (or `rupirate-socialite` with the driver feature, e.g. `discord`)" },
    Removed { name: "spreadsheet-ods", feature: "spreadsheet_ods", crate_name: "rupirate-spreadsheet-ods", survivor: "excel", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `excel`; ODS read/write is always on in `rupirate-excel`" },
    Removed { name: "translatable", feature: "translatable", crate_name: "rupirate-translatable", survivor: "localization", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `localization_translatable` (or `rupirate-localization` with its `translatable` feature)" },
    Removed { name: "webhook-client", feature: "webhook_client", crate_name: "rupirate-webhook-client", survivor: "webhook", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `webhook`; receiving is its `receive` side (`rupirate-webhook` with its `receive` feature)" },
    Removed { name: "webhook-server", feature: "webhook_server", crate_name: "rupirate-webhook-server", survivor: "webhook", removed_in: "0.5.0", fate: "merged into", hint: "enable the facade feature `webhook`; sending is its `send` side (`rupirate-webhook` with its `send` feature)" },
];

/// Look a removed crate up by any of its names: short name
/// (`webhook-client`), feature form (`webhook_client`), or crate
/// name (`rupirate-webhook-client`). Case-insensitive.
pub fn find_removed(query: &str) -> Option<&'static Removed> {
    let q = query.trim().to_ascii_lowercase();
    REMOVED
        .iter()
        .find(|r| r.name == q || r.feature == q || r.crate_name == q)
}
