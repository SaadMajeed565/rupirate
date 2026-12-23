//! rupirate: the front door to the rupirate Laravel Rust packages.
//!
//! rupirate is a collection of 57 native Rust packages for the
//! Laravel Rust framework: auth, billing, permissions, media,
//! tenancy, PDFs, spreadsheets, and more. This crate re-exports
//! every package as a module, so one dependency covers the whole
//! ecosystem:
//!
//! ```toml
//! rupirate = { version = "0.6.0", features = ["sanctum", "passport"] }
//! ```
//!
//! ```ignore
//! use rupirate::sanctum::{Sanctum, SanctumConfig};
//! ```
//!
//! Nothing is enabled by default. Each package sits behind its own
//! feature, named after the package with `-` turned into `_`, so you
//! only download and compile what you ask for. A bare
//! `rupirate = "0.6.0"` dependency enables no package at all. There is
//! deliberately no `all` feature.
//!
//! Every package still works on its own as its own crate
//! (`rupirate-sanctum`, `rupirate-passport`, and so on). The facade
//! adds a single front door; it does not replace the individual crates.
//!
//! The crate also ships a dependency manager. Install it with
//! `cargo install rupirate --features cli`, then run
//! `cargo rupirate list`, `cargo rupirate add sanctum`,
//! `cargo rupirate doctor`, and friends in any project. The command
//! modules live behind the `cli` feature, so library users who never
//! enable it never compile them. The package table both sides share
//! is [`registry::PACKAGES`].
//!
//! See the repository at <https://github.com/SaadMajeed565/rupirate>
//! for the full list of packages and their documentation.

#![forbid(unsafe_code)]

/// The package registry: every rupirate package, its module, feature,
/// crate, and version. The single source of truth the facade wiring
/// and the `cargo rupirate` command are both checked against.
pub mod registry;

/// The `cargo rupirate` dependency manager: command modules, manifest
/// editing, and crates.io lookups. Behind the `cli` feature.
#[cfg(feature = "cli")]
pub mod cli;

#[cfg(feature = "activitylog")]
pub use rupirate_activitylog as activitylog;

#[cfg(feature = "analytics")]
pub use rupirate_analytics as analytics;

#[cfg(feature = "backup")]
pub use rupirate_backup as backup;

#[cfg(feature = "browsershot")]
pub use rupirate_browsershot as browsershot;

#[cfg(feature = "captcha")]
pub use rupirate_captcha as captcha;

#[cfg(feature = "cashier")]
pub use rupirate_cashier as cashier;

#[cfg(feature = "codes")]
pub use rupirate_codes as codes;

#[cfg(feature = "comments")]
pub use rupirate_comments as comments;

#[cfg(feature = "crawler")]
pub use rupirate_crawler as crawler;

#[cfg(feature = "csp")]
pub use rupirate_csp as csp;

#[cfg(feature = "db_dumper")]
pub use rupirate_db_dumper as db_dumper;

#[cfg(feature = "excel")]
pub use rupirate_excel as excel;

#[cfg(feature = "feed")]
pub use rupirate_feed as feed;

#[cfg(feature = "ffmpeg")]
pub use rupirate_ffmpeg as ffmpeg;

#[cfg(feature = "fortify")]
pub use rupirate_fortify as fortify;

#[cfg(feature = "geoip")]
pub use rupirate_geoip as geoip;

#[cfg(feature = "health")]
pub use rupirate_health as health;

#[cfg(feature = "holidays")]
pub use rupirate_holidays as holidays;

#[cfg(any(
    feature = "image",
    feature = "image_optimize",
    feature = "image_text",
    feature = "image_og"
))]
pub use rupirate_image as image;

#[cfg(feature = "impersonate")]
pub use rupirate_impersonate as impersonate;

#[cfg(feature = "localization")]
pub use rupirate_localization as localization;

#[cfg(feature = "mailbox")]
pub use rupirate_mailbox as mailbox;

#[cfg(feature = "mailcoach_sdk")]
pub use rupirate_mailcoach_sdk as mailcoach_sdk;

#[cfg(feature = "markdown")]
pub use rupirate_markdown as markdown;

#[cfg(feature = "mcp")]
pub use rupirate_mcp as mcp;

#[cfg(feature = "medialibrary")]
pub use rupirate_medialibrary as medialibrary;

#[cfg(feature = "model_states")]
pub use rupirate_model_states as model_states;

#[cfg(feature = "money")]
pub use rupirate_money as money;

#[cfg(feature = "nestedset")]
pub use rupirate_nestedset as nestedset;

#[cfg(feature = "newsletter")]
pub use rupirate_newsletter as newsletter;

#[cfg(feature = "opening_hours")]
pub use rupirate_opening_hours as opening_hours;

#[cfg(feature = "passkeys")]
pub use rupirate_passkeys as passkeys;

#[cfg(feature = "passport")]
pub use rupirate_passport as passport;

#[cfg(feature = "pdf")]
pub use rupirate_pdf as pdf;

#[cfg(feature = "pdf_to_text")]
pub use rupirate_pdf_to_text as pdf_to_text;

#[cfg(feature = "period")]
pub use rupirate_period as period;

#[cfg(feature = "permission")]
pub use rupirate_permission as permission;

#[cfg(feature = "phone")]
pub use rupirate_phone as phone;

#[cfg(feature = "pulse")]
pub use rupirate_pulse as pulse;

#[cfg(feature = "push_notifications")]
pub use rupirate_push_notifications as push_notifications;

#[cfg(feature = "query_builder")]
pub use rupirate_query_builder as query_builder;

#[cfg(feature = "response_cache")]
pub use rupirate_response_cache as response_cache;

#[cfg(feature = "robots_txt")]
pub use rupirate_robots_txt as robots_txt;

/// API-token authentication: personal access tokens with abilities and expiry.
/// Personal access tokens with abilities and expiry, on the
/// framework's RequestGuard.
///
/// ```
/// use rupirate::sanctum::{Sanctum, SanctumConfig};
///
/// let config = SanctumConfig {
///     expiration_minutes: 0,
///     refresh_last_used_at: true,
///     stateful_domains: vec![],
///     token_prefix: String::new(),
///     routes: true,
///     prefix: "sanctum".to_owned(),
///     app_url: "https://app.example".to_owned(),
/// };
/// let sanctum = Sanctum::new(config);
/// assert_eq!(sanctum.config().prefix, "sanctum");
/// ```
#[cfg(feature = "sanctum")]
pub use rupirate_sanctum as sanctum;

#[cfg(feature = "scramble")]
pub use rupirate_scramble as scramble;

#[cfg(feature = "settings")]
pub use rupirate_settings as settings;

#[cfg(feature = "site_search")]
pub use rupirate_site_search as site_search;

#[cfg(feature = "sitemap")]
pub use rupirate_sitemap as sitemap;

#[cfg(feature = "sluggable")]
pub use rupirate_sluggable as sluggable;

#[cfg(feature = "smtp")]
pub use rupirate_smtp as smtp;

#[cfg(feature = "socialite")]
pub use rupirate_socialite as socialite;

#[cfg(feature = "sortable")]
pub use rupirate_sortable as sortable;

#[cfg(feature = "ssl_certificate")]
pub use rupirate_ssl_certificate as ssl_certificate;

#[cfg(feature = "suspicious_login")]
pub use rupirate_suspicious_login as suspicious_login;

#[cfg(feature = "tags")]
pub use rupirate_tags as tags;

#[cfg(feature = "tenancy")]
pub use rupirate_tenancy as tenancy;

#[cfg(feature = "webhook")]
pub use rupirate_webhook as webhook;
