//! Image manipulation in the style of Intervention Image: read an image,
//! chain operations on it, encode it.
//!
//! ```rust
//! use rupirate_image::{Format, Image};
//!
//! let bytes = Image::solid(800, 600, [200, 100, 50])
//!     .resize(800, 600)
//!     .grayscale()
//!     .encode(Format::Jpeg { quality: 85 })
//!     .unwrap();
//! ```

mod config;
mod format;
mod image;
mod limits;
mod manager;
mod orientation;
mod provider;

pub use config::ImageConfig;
pub use format::Format;
pub use image::{Image, Position};
pub use limits::{Limits, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXELS};
pub use manager::ImageManager;
pub use provider::ImageServiceProvider;
