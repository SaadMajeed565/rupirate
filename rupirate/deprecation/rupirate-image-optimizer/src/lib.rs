//! Deprecated: use `rupirate-image` instead.
//!
//! Image optimization merged into
//! [`rupirate-image`](https://crates.io/crates/rupirate-image)
//! 0.5.0 as its `optimize` feature, on the one `Format` /
//! `ImageError` vocabulary. This final 0.2.0 release is a
//! re-export shim over `rupirate_image::optimize`, depending on the
//! light optimize-only configuration (`default-features = false`),
//! so shim users keep the small dependency tree. `ImageFormat` and
//! `ImageOptimizerError` are deprecated aliases of `Format` and
//! `ImageError` (note `Format::WebP`, not `Webp`); the standalone
//! `detect_format` helper did not survive — the chain detects
//! formats itself.
//!
//! ```toml
//! # Before
//! rupirate-image-optimizer = "0.2"
//!
//! # After (light; drop default-features = false only if you also manipulate)
//! rupirate-image = { version = "0.5", default-features = false, features = ["optimize"] }
//! ```
//!
//! Through the facade, `image_optimize` replaces `image_optimizer`
//! and stays light the same way.

#[deprecated(
    since = "0.2.0",
    note = "rupirate-image-optimizer merged into rupirate-image 0.5.0 (optimize feature); use rupirate_image::optimize"
)]
pub use rupirate_image::optimize::*;

#[deprecated(since = "0.2.0", note = "use rupirate_image::Format (Format::WebP)")]
pub use rupirate_image::Format as ImageFormat;

#[deprecated(since = "0.2.0", note = "use rupirate_image::ImageError")]
pub use rupirate_image::ImageError as ImageOptimizerError;
