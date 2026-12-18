//! One image package: manipulate, optimize, draw text, and render
//! Open Graph images, in one vocabulary.
//!
//! A plain install is framework-free manipulation — open or decode
//! an image, chain operations, encode or save it:
//!
//! ```rust
//! # #[cfg(feature = "manipulate")]
//! # {
//! use rupirate_image::{Format, Image};
//!
//! let bytes = Image::solid(800, 600, [200, 100, 50])
//!     .resize(400, 400)
//!     .grayscale()
//!     .encode(Format::Jpeg { quality: 85 })
//!     .unwrap();
//! assert!(!bytes.is_empty());
//! # }
//! ```
//!
//! Everything else is an opt-in feature, and the framework
//! integration is never a default feature:
//!
//! - `manipulate` (default): the `Image` API, `ImageManager`,
//!   and a plain `ImageConfig` struct. This pulls the codec stack.
//! - `optimize`: `optimize::OptimizerChain`, file optimization
//!   via external CLI tools. It does not imply `manipulate`, so an
//!   optimizer-only install stays light — spell it
//!   `default-features = false, features = ["optimize"]`.
//! - `text`: `Font`, `TextAlign`, and `Image::draw_text`.
//! - `og`: the `og::OgImage` Open Graph preset (rendering, SVG,
//!   cache, meta tags). The serving shell additionally needs
//!   `laravel`.
//! - `laravel`: `ImageServiceProvider` and the environment-backed
//!   config section. With `og` too, `og::OgImageServiceProvider`
//!   adds the cache route and console commands — only when that
//!   separate provider is registered.
//!
//! ```toml
//! rupirate-image = { version = "0.5", features = ["laravel", "og", "optimize"] }
//! ```
//!
//! There is one [`Format`] (including `Svg` and `Avif`), one
//! [`ImageError`], and one name for each operation. JPEG quality
//! lives only in `Format::Jpeg { quality }`. Decodes go through
//! `Limits` first, so a decompression bomb fails from its header
//! before any decoder allocates a pixel buffer, and EXIF
//! orientation is read by a small bounds-checked parser.

#[cfg(feature = "manipulate")]
mod config;
#[cfg(feature = "manipulate")]
mod core;
#[cfg(feature = "manipulate")]
mod effects;
#[cfg(feature = "manipulate")]
mod encode;
mod error;
mod format;
#[cfg(feature = "manipulate")]
mod limits;
#[cfg(feature = "manipulate")]
mod manager;
#[cfg(feature = "og")]
pub mod og;
#[cfg(feature = "optimize")]
pub mod optimize;
#[cfg(feature = "manipulate")]
mod orientation;
#[cfg(feature = "manipulate")]
mod position;
#[cfg(feature = "laravel")]
mod provider;
#[cfg(feature = "text")]
mod text;
#[cfg(feature = "manipulate")]
mod transform;
#[cfg(feature = "manipulate")]
mod watermark;

#[cfg(feature = "manipulate")]
pub use config::ImageConfig;
#[cfg(feature = "manipulate")]
pub use core::Image;
pub use error::ImageError;
pub use format::Format;
#[cfg(feature = "manipulate")]
pub use limits::{Limits, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXELS};
#[cfg(feature = "manipulate")]
pub use manager::ImageManager;
#[cfg(feature = "manipulate")]
pub use orientation::Orientation;
#[cfg(feature = "manipulate")]
pub use position::{BorderType, Position, WatermarkOptions};
#[cfg(feature = "laravel")]
pub use provider::ImageServiceProvider;
#[cfg(feature = "text")]
pub use text::{Font, TextAlign};
