//! OG Image — Open Graph social-share images for Laravel Rust.
//!
//! Render a 1200×630 image with a title (and optional subtitle) over a
//! solid background color or a background image, as PNG, JPEG, WebP, or
//! SVG. Spatie's `spatie/laravel-og-image` style API, rebuilt natively in
//! Rust (no headless browser needed).
//!
//! ```ignore
//! use rupirate_og_image::OgImage;
//!
//! let png = OgImage::new()
//!     .title("How Counting Started")
//!     .subtitle("A story in six minutes")
//!     .render_png()?;
//! let svg = OgImage::new().title("Hello").to_svg()?;
//! ```

pub mod commands;
pub mod config;
pub mod http;
pub mod og_image;
pub mod provider;

pub use config::OgImageConfig;
pub use og_image::{Align, OgImage, OgImageError, OgImageSpec, OutputFormat};
pub use provider::OgImageServiceProvider;
