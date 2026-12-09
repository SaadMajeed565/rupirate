//! rupirate: the front door to the rupirate Laravel Rust packages.
//!
//! rupirate is a collection of native Rust packages for the Laravel Rust
//! framework, porting the Laravel PHP ecosystem to Rust. This crate
//! re-exports every package as a module, so one dependency covers the
//! whole ecosystem:
//!
//! ```toml
//! rupirate = { version = "0.2.1", features = ["sanctum", "passport"] }
//! ```
//!
//! ```ignore
//! use rupirate::sanctum::{Sanctum, SanctumConfig};
//! ```
//!
//! Nothing is enabled by default. Each package sits behind its own
//! feature, named after the package, so you only download and compile
//! what you ask for. A bare `rupirate = "0.2.1"` dependency enables no
//! package at all. There is deliberately no `all` feature.
//!
//! Every package still works on its own as its own crate
//! (`rupirate-sanctum`, `rupirate-passport`, and so on). The facade
//! adds a single front door; it does not replace the individual crates.
//!
//! See the repository at <https://github.com/SaadMajeed565/rupirate>
//! for the full list of packages and their documentation.

#[cfg(feature = "activitylog")]
pub use rupirate_activitylog as activitylog;

#[cfg(feature = "analytics")]
pub use rupirate_analytics as analytics;

#[cfg(feature = "backup")]
pub use rupirate_backup as backup;

#[cfg(feature = "browsershot")]
pub use rupirate_browsershot as browsershot;

#[cfg(feature = "cashier")]
pub use rupirate_cashier as cashier;

#[cfg(feature = "crawler")]
pub use rupirate_crawler as crawler;

#[cfg(feature = "db_dumper")]
pub use rupirate_db_dumper as db_dumper;

#[cfg(feature = "dompdf")]
pub use rupirate_dompdf as dompdf;

#[cfg(feature = "excel")]
pub use rupirate_excel as excel;

#[cfg(feature = "feed")]
pub use rupirate_feed as feed;

#[cfg(feature = "holidays")]
pub use rupirate_holidays as holidays;

#[cfg(feature = "honeypot")]
pub use rupirate_honeypot as honeypot;

#[cfg(feature = "image")]
pub use rupirate_image as image;

#[cfg(feature = "image_optimizer")]
pub use rupirate_image_optimizer as image_optimizer;

#[cfg(feature = "mailcoach_mailer")]
pub use rupirate_mailcoach_mailer as mailcoach_mailer;

#[cfg(feature = "mailcoach_sdk")]
pub use rupirate_mailcoach_sdk as mailcoach_sdk;

#[cfg(feature = "medialibrary")]
pub use rupirate_medialibrary as medialibrary;

#[cfg(feature = "og_image")]
pub use rupirate_og_image as og_image;

#[cfg(feature = "opening_hours")]
pub use rupirate_opening_hours as opening_hours;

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

#[cfg(feature = "response_cache")]
pub use rupirate_response_cache as response_cache;

#[cfg(feature = "robots_txt")]
pub use rupirate_robots_txt as robots_txt;

/// API-token authentication, in the spirit of laravel/sanctum.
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

#[cfg(feature = "simple_excel")]
pub use rupirate_simple_excel as simple_excel;

#[cfg(feature = "site_search")]
pub use rupirate_site_search as site_search;

#[cfg(feature = "sitemap")]
pub use rupirate_sitemap as sitemap;

/// OAuth login, in the Socialite style. Google, GitHub, Microsoft and
/// Facebook drivers, with redirect and callback routes.
///
/// ```
/// use rupirate::socialite::{Socialite, SocialiteConfig};
///
/// let config = SocialiteConfig {
///     routes: true,
///     prefix: "/auth".to_owned(),
/// };
/// let socialite = Socialite::new(config);
/// assert!(socialite.routes_enabled());
/// ```
#[cfg(feature = "socialite")]
pub use rupirate_socialite as socialite;

#[cfg(feature = "spatie_image")]
pub use rupirate_spatie_image as spatie_image;

#[cfg(feature = "spreadsheet_ods")]
pub use rupirate_spreadsheet_ods as spreadsheet_ods;

#[cfg(feature = "ssl_certificate")]
pub use rupirate_ssl_certificate as ssl_certificate;

#[cfg(feature = "suspicious_login")]
pub use rupirate_suspicious_login as suspicious_login;

#[cfg(feature = "tenancy")]
pub use rupirate_tenancy as tenancy;
