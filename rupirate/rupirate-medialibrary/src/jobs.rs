//! Queued conversion generation.
//!
//! Conversions marked [`crate::media::Conversion::queued`] are not
//! generated synchronously in `add_media`: the attach dispatches a
//! [`GenerateMediaConversions`] job instead, and the job regenerates
//! just those conversions. The job is idempotent — running it twice
//! rewrites the same files — and carries the conversion definitions
//! themselves (not just their names), so it regenerates exactly what
//! was configured at dispatch time even if the application later
//! changes its conversion set. It carries only the media id and the
//! definitions, never file bytes.
//!
//! **Tenancy:** the job carries no tenant and does not re-enter a
//! tenant context; it runs against the worker's default database
//! connection. In a per-tenant-database app, dispatch conversions
//! synchronously (not queued), or ensure the worker's default
//! connection is the tenant's — otherwise a same-id media row in
//! another tenant's database could be regenerated.

use laravel::container::Inject;
use laravel::queue::{job, Queueable};

use crate::library::MediaLibrary;
use crate::media::{Conversion, ConversionFit, Watermark, WatermarkPosition};

/// One conversion definition, as stored in a queued job payload.
/// Mirrors [`Conversion`], but serializable (the `image` crate's
/// `ImageFormat` is not).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct QueuedConversion {
    /// Conversion name.
    pub name: String,
    /// Maximum width / height of the box.
    pub width: u32,
    pub height: u32,
    /// Fit mode: `"fit"`, `"crop"`, or `"exact"`.
    pub fit: String,
    /// Output format: `"png"`, `"jpeg"`, `"webp"`, `"gif"`,
    /// `"bmp"`, `"tiff"`, or `None` for the original format.
    pub format: Option<String>,
    /// JPEG quality, 1-100.
    pub quality: Option<u8>,
    /// Sharpen amount.
    pub sharpen: Option<f32>,
    /// Blur sigma.
    pub blur: Option<f32>,
    /// Convert to grayscale.
    pub grayscale: bool,
    /// Image watermark, if any.
    pub watermark: Option<QueuedWatermark>,
    /// Collections this conversion applies to (empty: every one).
    pub collections: Vec<String>,
}

/// An image watermark, as stored in a queued job payload.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct QueuedWatermark {
    /// Watermark image bytes.
    pub image: Vec<u8>,
    /// Position: `"top-left"`, `"top-right"`, `"bottom-left"`,
    /// `"bottom-right"`, or `"center"`.
    pub position: String,
    /// Opacity 0.0-1.0.
    pub opacity: f32,
}

fn format_name(format: image::ImageFormat) -> &'static str {
    match format {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpeg",
        image::ImageFormat::Gif => "gif",
        image::ImageFormat::WebP => "webp",
        image::ImageFormat::Bmp => "bmp",
        image::ImageFormat::Tiff => "tiff",
        _ => "png",
    }
}

fn parse_format(name: &str) -> Option<image::ImageFormat> {
    match name {
        "png" => Some(image::ImageFormat::Png),
        "jpeg" | "jpg" => Some(image::ImageFormat::Jpeg),
        "gif" => Some(image::ImageFormat::Gif),
        "webp" => Some(image::ImageFormat::WebP),
        "bmp" => Some(image::ImageFormat::Bmp),
        "tiff" | "tif" => Some(image::ImageFormat::Tiff),
        _ => None,
    }
}

fn position_name(position: WatermarkPosition) -> &'static str {
    match position {
        WatermarkPosition::TopLeft => "top-left",
        WatermarkPosition::TopRight => "top-right",
        WatermarkPosition::BottomLeft => "bottom-left",
        WatermarkPosition::BottomRight => "bottom-right",
        WatermarkPosition::Center => "center",
    }
}

fn parse_position(name: &str) -> WatermarkPosition {
    match name {
        "top-left" => WatermarkPosition::TopLeft,
        "top-right" => WatermarkPosition::TopRight,
        "bottom-left" => WatermarkPosition::BottomLeft,
        "center" => WatermarkPosition::Center,
        _ => WatermarkPosition::BottomRight,
    }
}

impl From<&Conversion> for QueuedConversion {
    fn from(conversion: &Conversion) -> Self {
        Self {
            name: conversion.name.clone(),
            width: conversion.width,
            height: conversion.height,
            fit: match conversion.fit {
                ConversionFit::Fit => "fit".to_string(),
                ConversionFit::Crop => "crop".to_string(),
                ConversionFit::Exact => "exact".to_string(),
            },
            format: conversion.format.map(format_name).map(str::to_string),
            quality: conversion.quality,
            sharpen: conversion.sharpen,
            blur: conversion.blur,
            grayscale: conversion.grayscale,
            watermark: conversion.watermark.as_ref().map(|w| QueuedWatermark {
                image: w.image.clone(),
                position: position_name(w.position).to_string(),
                opacity: w.opacity,
            }),
            collections: conversion.collections.clone(),
        }
    }
}

impl From<&QueuedConversion> for Conversion {
    fn from(queued: &QueuedConversion) -> Self {
        let mut conversion = Conversion::new(&queued.name, queued.width, queued.height);
        conversion.fit = match queued.fit.as_str() {
            "crop" => ConversionFit::Crop,
            "exact" => ConversionFit::Exact,
            _ => ConversionFit::Fit,
        };
        conversion.format = queued.format.as_deref().and_then(parse_format);
        conversion.quality = queued.quality;
        conversion.sharpen = queued.sharpen;
        conversion.blur = queued.blur;
        conversion.grayscale = queued.grayscale;
        conversion.watermark = queued.watermark.as_ref().map(|w| Watermark {
            image: w.image.clone(),
            position: parse_position(&w.position),
            opacity: w.opacity,
        });
        conversion.collections = queued.collections.clone();
        conversion
    }
}

/// Regenerate the queued conversions of one media row.
///
/// Dispatched by `add_media` for conversions marked `queued()`, and
/// usable directly. The job name is stable
/// (`medialibrary.generate-conversions`), so renaming the struct does
/// not break jobs already on the queue.
#[derive(Debug, Clone, Queueable)]
pub struct GenerateMediaConversions {
    /// The media row whose conversions to regenerate.
    pub media_id: i64,
    /// The conversion definitions to regenerate.
    pub conversions: Vec<QueuedConversion>,
}

#[job(name = "medialibrary.generate-conversions")]
impl GenerateMediaConversions {
    async fn handle(self, media: Inject<MediaLibrary>) -> laravel::Result<()> {
        let conversions: Vec<Conversion> = self.conversions.iter().map(Conversion::from).collect();
        media
            .conversion_regenerator()
            .with(self.media_id, &conversions)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_conversion_round_trips() {
        let conversion = Conversion::new("thumb", 150, 150)
            .crop()
            .format(image::ImageFormat::WebP)
            .quality(80)
            .sharpen(1.5)
            .grayscale()
            .watermark(Watermark::new(vec![1, 2, 3]))
            .perform_on_collections(["images"]);
        let queued = QueuedConversion::from(&conversion);
        let back = Conversion::from(&queued);
        assert_eq!(back.name, "thumb");
        assert_eq!((back.width, back.height), (150, 150));
        assert_eq!(back.fit, ConversionFit::Crop);
        assert_eq!(back.format, Some(image::ImageFormat::WebP));
        assert_eq!(back.quality, Some(80));
        assert_eq!(back.sharpen, Some(1.5));
        assert!(back.grayscale);
        assert_eq!(
            back.watermark.as_ref().map(|w| w.image.clone()),
            Some(vec![1, 2, 3])
        );
        assert_eq!(back.collections, vec!["images".to_string()]);
        // JSON round-trip, as the queue payload does it.
        let json = serde_json::to_string(&queued).unwrap();
        let decoded: QueuedConversion = serde_json::from_str(&json).unwrap();
        assert_eq!(Conversion::from(&decoded).name, "thumb");
    }
}
