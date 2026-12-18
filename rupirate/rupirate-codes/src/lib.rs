//! Codes — QR codes and 1D barcodes for Laravel Rust.
//!
//! The framework has no code generation at all. This package
//! generates QR codes and the common 1D barcodes (Code 128,
//! Code 39, EAN-13, EAN-8, UPC-A, Interleaved 2 of 5, Codabar) as
//! SVG or PNG, in code or through a signed image URL. It is a port
//! of `simplesoftwareio/simple-qrcode` and `milon/barcode` for
//! Laravel PHP, rebuilt natively in Rust. It is not affiliated
//! with those projects or Laravel.
//!
//! ```ignore
//! use rupirate::codes::{Barcode, QrCode, Symbology};
//!
//! let svg = QrCode::new("https://example.com").size(256).to_svg()?;
//! let png = Barcode::new(Symbology::Ean13, "590123412345").to_png()?;
//! ```
//!
//! The pieces, one concept per type:
//!
//! - [`QrCode`] — the QR builder, with payload constructors for
//!   Wi-Fi, email, phone, SMS, and geo codes, error correction,
//!   colors, margin, and a center logo overlay.
//! - [`Barcode`] and [`Symbology`] — the 1D barcode builder and
//!   the symbology it encodes, with check digits computed and
//!   verified for the retail symbologies.
//! - [`Color`] — a color value, parsed from hex and formatted by
//!   the type itself, so a color from user input cannot inject
//!   markup into the SVG.
//! - [`LogoImage`] — raw RGBA pixels for a QR logo overlay.
//! - [`CodeSigner`] and [`CodeRequest`] — HMAC-signed image URLs
//!   for the optional route, so the endpoint serves only codes
//!   your application signed.
//! - [`CodesServiceProvider`] and [`CodesConfig`] — wiring and the
//!   environment section for that route.
//! - [`CodesError`] — failures, with messages that describe the
//!   rule broken and never echo the content.
//!
//! Sizes, margins, and content lengths are capped, foreground and
//! background must contrast enough to scan, and human-readable
//! barcode text is XML-escaped. A hostile payload gets an error,
//! not an unbounded image or an injected document.

pub mod barcode;
pub mod color;
pub mod config;
pub mod error;
pub mod http;
pub mod provider;
pub mod qr;
pub mod render;
pub mod signed;

mod png;

pub use barcode::{Barcode, Symbology, MAX_BARCODE_CHARS};
pub use color::Color;
pub use config::CodesConfig;
pub use error::CodesError;
pub use provider::CodesServiceProvider;
pub use qr::{ErrorCorrection, LogoImage, QrCode, MAX_LOGO_SIZE, MAX_QR_BYTES};
pub use signed::{CodeRequest, CodeSigner};
