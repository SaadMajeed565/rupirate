//! Deprecated: use `rupirate-image` instead.
//!
//! Open Graph images merged into
//! [`rupirate-image`](https://crates.io/crates/rupirate-image)
//! 0.5.0 as its `og` feature (rendering, SVG, cache, meta tags),
//! with the serving shell behind `laravel`. This final 0.4.0
//! release is a re-export shim over `rupirate_image::og`; the types
//! are the survivor's own. `Align`, `OutputFormat` and
//! `OgImageError` were unified into `TextAlign`, `Format` and
//! `ImageError` and are deprecated aliases where expressible.
//!
//! ```toml
//! # Before
//! rupirate-og-image = "0.4"
//!
//! # After
//! rupirate-image = { version = "0.5", default-features = false, features = ["og", "laravel"] }
//! ```
//!
//! Through the facade, `image_og` replaces `og_image`.

#[deprecated(
    since = "0.4.0",
    note = "rupirate-og-image merged into rupirate-image 0.5.0 (og feature); use rupirate_image::og"
)]
pub use rupirate_image::og::{OgImage, OgImageConfig, OgImageServiceProvider, OgImageSpec};

#[deprecated(since = "0.4.0", note = "use rupirate_image::TextAlign")]
pub use rupirate_image::TextAlign as Align;

#[deprecated(since = "0.4.0", note = "use rupirate_image::Format")]
pub use rupirate_image::Format as OutputFormat;

#[deprecated(since = "0.4.0", note = "use rupirate_image::ImageError")]
pub use rupirate_image::ImageError as OgImageError;
