//! Deprecated: use `rupirate-image` instead.
//!
//! This name was frozen at 0.1.5 when the crate renamed to
//! `rupirate-image-manipulation`; that crate has now merged into
//! [`rupirate-image`](https://crates.io/crates/rupirate-image) 0.4.0,
//! whose one `Image` type carries both the load/chain/save
//! vocabulary and the Intervention-style read/encode vocabulary. A
//! plain `rupirate-image` install is framework-free (the Laravel
//! Rust provider sits behind its `laravel` feature), so nothing is
//! gained by staying on this crate. This 0.2.0 release is only a
//! re-export shim over `rupirate_image::*` so existing code keeps
//! compiling as far as the merged API allows; it will not receive
//! new features or fixes.
//!
//! Migrate by changing the dependency and the import path:
//!
//! ```toml
//! # Before
//! rupirate-spatie-image = "0.2"
//!
//! # After (framework-free; add `features = ["laravel"]` only for
//! # the Laravel Rust provider and environment-backed config)
//! rupirate-image = "0.4"
//! ```
//!
//! ```ignore
//! // Before
//! use rupirate_spatie_image::{Fit, Image, Position};
//!
//! // After
//! use rupirate_image::{Fit, Image, Position};
//! ```
//!
//! Most signatures are unchanged (`load`, `width_to`, `fit_mode`,
//! `crop_position`, `manual_crop`, `quality`, `format`, `save`,
//! `ImageError`, `Limits`, `Fit`, `Position`, `BorderType`,
//! `WatermarkOptions`). Where the two merged crates disagreed, the
//! shim cannot hide the difference, so these calls need renaming:
//!
//! - `Format::Webp` is `Format::WebP` now.
//! - `resize(w, h)` fits inside the box keeping the aspect ratio;
//!   the old exact-stretch behaviour is `resize_exact(w, h)`.
//! - `sharpen(amount)` (0-100) is `sharpen_amount(amount)`;
//!   `sharpen` now takes `(sigma, threshold)`.
//! - `watermark(mark, x, y)` is `watermark_at(mark, x, y, 1.0)`;
//!   `watermark` now takes `(mark, position, opacity)`, and
//!   `watermark_at` scales an oversized mark down to fit where the
//!   old coordinate form clipped it.
//! - `rotate_degrees(i16) -> Result` (quarter turns only) is
//!   `rotate_quarter(i16) -> Result`; `rotate_degrees` now takes
//!   any finite `f32` angle and returns `Self`.
//! - The default JPEG quality is 90, not 85: `jpeg_quality()`
//!   reports 90 when unset, `Format::from_name`/`detect` report 90,
//!   and saving a `.jpg` with no `quality` call encodes at 90. Call
//!   `.quality(85)` to keep the old save quality. An explicit
//!   `format(Format::Jpeg { quality })` now stands as given instead
//!   of being replaced by the chain quality.
//!
//! `crop(x, y, w, h) -> Result` and the `ImageError` variants are
//! unchanged. See the README for the full migration guide.

#[deprecated(
    since = "0.2.0",
    note = "rupirate-spatie-image merged into rupirate-image 0.4.0; use rupirate_image instead (see the README for the renamed calls: Format::WebP, resize_exact, sharpen_amount, watermark_at, rotate_quarter)"
)]
pub use rupirate_image::*;
