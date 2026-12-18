//! Watermarking: overlaying one [`Image`] on another.

use image::{DynamicImage, GenericImageView as _};

use crate::{Image, Limits, WatermarkOptions};

impl Image {
    /// Overlay another image at exact pixel coordinates `x`, `y` (the
    /// top-left corner of the mark), at `opacity` (0.0 transparent to
    /// 1.0 opaque). Coordinates outside the image are clipped, never a
    /// panic. A watermark larger than the image is scaled down to fit
    /// first.
    pub fn watermark_at(self, mark: &Image, x: i64, y: i64, opacity: f32) -> Self {
        self.overlay_mark(mark, x, y, opacity)
    }

    /// Overlay another image with [`WatermarkOptions`] control:
    /// position (default bottom-right), padding (default 10px),
    /// size, and opacity (default 1.0). A watermark larger than
    /// the image is scaled down to fit first. For exact pixel
    /// coordinates instead of an anchored position, see
    /// [`Image::watermark_at`].
    pub fn watermark(mut self, overlay: &Image, options: WatermarkOptions) -> Self {
        let (width, height) = (self.inner.width(), self.inner.height());
        if width == 0 || height == 0 || overlay.inner.width() == 0 || overlay.inner.height() == 0 {
            return self;
        }
        let mut mark = overlay.inner.clone();
        if let (Some(w), Some(h)) = (options.width, options.height) {
            let (w, h) = Limits::default().clamp_dimensions(w.max(1), h.max(1));
            mark = mark.resize(w, h, image::imageops::FilterType::Lanczos3);
        } else if let Some(w) = options.width {
            let (w, _) = Limits::default().clamp_dimensions(w.max(1), 1);
            let ratio = mark.height() as f64 / mark.width().max(1) as f64;
            let h = ((w as f64 * ratio).round() as u32).max(1);
            let (w, h) = Limits::default().clamp_dimensions(w, h);
            mark = mark.resize_exact(w, h, image::imageops::FilterType::Lanczos3);
        } else if let Some(h) = options.height {
            let (_, h) = Limits::default().clamp_dimensions(1, h.max(1));
            let ratio = mark.width() as f64 / mark.height().max(1) as f64;
            let w = ((h as f64 * ratio).round() as u32).max(1);
            let (w, h) = Limits::default().clamp_dimensions(w, h);
            mark = mark.resize_exact(w, h, image::imageops::FilterType::Lanczos3);
        }
        let (mark_width, mark_height) = (mark.width(), mark.height());
        if mark_width > width || mark_height > height {
            mark = mark.thumbnail(width, height);
        }
        let (mark_width, mark_height) = (mark.width(), mark.height());
        let opacity = if options.opacity.is_nan() {
            0.0
        } else {
            options.opacity.clamp(0.0, 1.0)
        };
        let mut rgba = mark.to_rgba8();
        for pixel in rgba.pixels_mut() {
            pixel[3] = (pixel[3] as f32 * opacity) as u8;
        }
        let (x, y) = options.position.watermark_origin(
            width,
            height,
            mark_width,
            mark_height,
            options.padding_x,
            options.padding_y,
        );
        let mut base = self.inner.to_rgba8();
        image::imageops::overlay(&mut base, &rgba, x, y);
        self.inner = image::DynamicImage::ImageRgba8(base);
        self
    }

    /// Scale the mark down when it is larger than the image, apply the
    /// opacity to its alpha channel, and overlay it at `x`, `y`.
    fn overlay_mark(mut self, mark: &Image, x: i64, y: i64, opacity: f32) -> Self {
        let (width, height) = self.dimensions();
        if width == 0 || height == 0 || mark.width() == 0 || mark.height() == 0 {
            return self;
        }
        let mut overlay = mark.inner.clone();
        let (mark_width, mark_height) = overlay.dimensions();
        if mark_width > width || mark_height > height {
            overlay = overlay.thumbnail(width, height);
        }
        let mut rgba = overlay.to_rgba8();
        let opacity = if opacity.is_nan() {
            0.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        for pixel in rgba.pixels_mut() {
            pixel[3] = (pixel[3] as f32 * opacity) as u8;
        }
        let mut base = self.inner.to_rgba8();
        image::imageops::overlay(&mut base, &rgba, x, y);
        self.inner = DynamicImage::ImageRgba8(base);
        self
    }
}

#[cfg(test)]
mod tests {
    use crate::core::test_helpers::test_image;
    use crate::{Image, Position, WatermarkOptions};

    #[test]
    fn all_nine_positions_place_the_mark() {
        let mark = Image::solid(20, 20, [0, 0, 255]);
        let base = || Image::solid(100, 100, [255, 0, 0]);
        // Top edge, centred: x 40-60, y 10-30.
        let image = base().watermark(&mark, WatermarkOptions::new().position(Position::Top));
        assert_eq!(image.pixel(50, 15)[2], 255);
        assert_eq!(image.pixel(15, 15)[0], 255);
        // Left edge, centred vertically.
        let image = base().watermark(&mark, WatermarkOptions::new().position(Position::Left));
        assert_eq!(image.pixel(15, 50)[2], 255);
        assert_eq!(image.pixel(50, 15)[0], 255);
        // Oversized padding clamps inside the image.
        let image = base().watermark(
            &mark,
            WatermarkOptions::new()
                .position(Position::TopLeft)
                .padding(10_000),
        );
        assert_eq!(image.pixel(85, 85)[2], 255);
    }

    #[test]
    fn watermark_overlays_another_image() {
        let base = test_image();
        let mark = test_image().resize(4, 4).grayscale();
        let img = base.watermark_at(&mark, 0, 0, 1.0);
        assert_eq!(img.width(), 20);
        assert_eq!(img.height(), 10);
    }

    #[test]
    fn watermark_positions_and_opacity() {
        let mark = Image::solid(20, 20, [0, 0, 255]);
        // BottomRight by default, 10 px from the edges: (75, 75) is inside.
        let image = Image::solid(100, 100, [255, 0, 0]).watermark(
            &mark,
            WatermarkOptions::new().position(Position::BottomRight),
        );
        assert_eq!(image.pixel(75, 75)[2], 255);
        assert_eq!(image.pixel(5, 5)[0], 255);
        // TopLeft puts it in the corner.
        let image = Image::solid(100, 100, [255, 0, 0])
            .watermark(&mark, WatermarkOptions::new().position(Position::TopLeft));
        assert_eq!(image.pixel(15, 15)[2], 255);
        assert_eq!(image.pixel(95, 95)[0], 255);
        // Zero opacity leaves the image untouched.
        let image = Image::solid(100, 100, [255, 0, 0])
            .watermark(&mark, WatermarkOptions::new().opacity(0.0));
        assert_eq!(image.pixel(75, 75)[0], 255);
        // Half opacity blends the mark with the base.
        let image = Image::solid(100, 100, [255, 0, 0])
            .watermark(&mark, WatermarkOptions::new().opacity(0.5));
        let pixel = image.pixel(75, 75);
        assert!(pixel[0] > 100 && pixel[0] < 200);
        assert!(pixel[2] > 100 && pixel[2] < 200);
        // A watermark larger than the image is scaled down, never a panic.
        let big = Image::solid(500, 500, [0, 0, 255]);
        let image = Image::solid(100, 100, [255, 0, 0])
            .watermark(&big, WatermarkOptions::new().position(Position::Center));
        assert_eq!(image.dimensions(), (100, 100));
        // Negative coordinates clip instead of panicking.
        let image = Image::solid(100, 100, [255, 0, 0]).watermark_at(&mark, -10, -10, 1.0);
        assert_eq!(image.pixel(0, 0)[2], 255);
    }

    #[test]
    fn watermark_size_option_resizes_the_mark() {
        let mark = Image::solid(20, 20, [0, 0, 255]);
        let image = Image::solid(100, 100, [255, 0, 0]).watermark(
            &mark,
            WatermarkOptions::new()
                .position(Position::TopLeft)
                .padding(0)
                .size(40, 40),
        );
        assert_eq!(image.pixel(35, 35)[2], 255);
        assert_eq!(image.pixel(45, 45)[0], 255);
    }
}
