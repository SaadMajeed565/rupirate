//! Geometric operations on [`Image`]: resizing, covering,
//! cropping, padding, borders, quarter turns, mirrors, and
//! arbitrary-angle rotation. One named verb per fit behaviour:
//! `resize` (contain), `thumbnail` (contain, never enlarge),
//! `pad`/`pad_down` (fill), `resize_exact` (stretch), and
//! `cover` (crop to fill).
//!
//! Every operation that produces a size clamps it to the default
//! [`Limits`]. The cover-style operations crop the source first and
//! resize the crop, so no intermediate image larger than the source
//! or the target is ever allocated: a 16384x10 strip covered to
//! 16384x16384 does not allocate a 268-megapixel intermediate.

use image::imageops::FilterType;
use image::DynamicImage;

use crate::{BorderType, Image, ImageError, Limits, Position};

/// The largest rectangle inside a `width` x `height` image with the
/// aspect ratio of `target_width` x `target_height`, positioned so
/// the focal point (`focal_x`, `focal_y`, each 0.0-1.0) sits as
/// close to its centre as the edges allow. Returns `(x, y, w, h)`.
pub(crate) fn cover_region(
    width: u32,
    height: u32,
    target_width: u32,
    target_height: u32,
    focal_x: f32,
    focal_y: f32,
) -> (u32, u32, u32, u32) {
    let (crop_width, crop_height) =
        if width as u64 * target_height as u64 > height as u64 * target_width as u64 {
            // Source is wider than the target aspect: full height.
            let crop_width = ((height as f64 * target_width as f64 / target_height as f64).round()
                as u32)
                .clamp(1, width);
            (crop_width, height)
        } else {
            let crop_height = ((width as f64 * target_height as f64 / target_width as f64).round()
                as u32)
                .clamp(1, height);
            (width, crop_height)
        };
    let focal_x = clean_focal(focal_x);
    let focal_y = clean_focal(focal_y);
    let x = ((focal_x * width as f32 - crop_width as f32 / 2.0).round() as i64)
        .clamp(0, (width - crop_width) as i64) as u32;
    let y = ((focal_y * height as f32 - crop_height as f32 / 2.0).round() as i64)
        .clamp(0, (height - crop_height) as i64) as u32;
    (x, y, crop_width, crop_height)
}

/// A focal coordinate in 0.0-1.0: NaN becomes the centre (0.5),
/// infinities become the near edge.
pub(crate) fn clean_focal(value: f32) -> f32 {
    if value.is_nan() {
        0.5
    } else {
        value.clamp(0.0, 1.0)
    }
}

impl Image {
    /// Resize to fit inside `width` × `height`, keeping the aspect ratio
    /// (never stretches; never crops). A target over the default
    /// [`Limits`] is clamped down.
    ///
    /// This is the contain fit. Stretching to the exact size is
    /// [`Image::resize_exact`].
    pub fn resize(mut self, width: u32, height: u32) -> Self {
        if self.width() == 0 || self.height() == 0 {
            return self;
        }
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        self.inner = self.inner.resize(width, height, FilterType::Lanczos3);
        self
    }

    /// Resize to exactly `width` × `height`, stretching if the aspect
    /// ratio differs. A target over the default [`Limits`] is clamped
    /// down.
    pub fn resize_exact(mut self, width: u32, height: u32) -> Self {
        if self.width() == 0 || self.height() == 0 {
            return self;
        }
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let buffer = image::imageops::resize(&self.inner, width, height, FilterType::Lanczos3);
        self.inner = DynamicImage::ImageRgba8(buffer);
        self
    }

    /// Resize to fit inside `width` × `height`, then crop the centre (the
    /// "cover" fit: no letterboxing, no stretching). A target over the
    /// default [`Limits`] is clamped down.
    pub fn cover(self, width: u32, height: u32) -> Self {
        self.focal_crop(width, height, 0.5, 0.5)
    }

    /// Like [`Image::cover`], but never enlarges: when the image is
    /// smaller than the target, the result is the largest centred
    /// crop with the target aspect ratio, at the image's own size.
    pub fn cover_down(mut self, width: u32, height: u32) -> Self {
        let (current_width, current_height) = self.dimensions();
        if current_width == 0 || current_height == 0 {
            return self;
        }
        if current_width >= width.max(1) && current_height >= height.max(1) {
            return self.cover(width, height);
        }
        let (x, y, crop_width, crop_height) = cover_region(
            current_width,
            current_height,
            width.max(1),
            height.max(1),
            0.5,
            0.5,
        );
        self.inner = self.inner.crop_imm(x, y, crop_width, crop_height);
        self
    }

    /// Scale by a factor (`0.5` halves each side, `2.0` doubles them).
    /// A result over the default [`Limits`] is clamped down. A
    /// non-finite or non-positive factor leaves the image unchanged.
    pub fn scale(self, factor: f32) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return self;
        }
        let (width, height) = self.dimensions();
        self.resize_exact(
            ((width as f32 * factor).round() as u32).max(1),
            ((height as f32 * factor).round() as u32).max(1),
        )
    }

    /// Resize so the width is `width`, keeping the aspect ratio.
    pub fn resize_width(self, width: u32) -> Self {
        let (current_width, current_height) = self.dimensions();
        if current_width == 0 {
            return self;
        }
        let width = width.max(1);
        let height =
            ((current_height as f64 * width as f64 / current_width as f64).round() as u32).max(1);
        self.resize_exact(width, height)
    }

    /// Resize so the height is `height`, keeping the aspect ratio.
    pub fn resize_height(self, height: u32) -> Self {
        let (current_width, current_height) = self.dimensions();
        if current_height == 0 {
            return self;
        }
        let height = height.max(1);
        let width =
            ((current_width as f64 * height as f64 / current_height as f64).round() as u32).max(1);
        self.resize_exact(width, height)
    }

    fn pad_to(&mut self, width: u32, height: u32, rgb: [u8; 3], allow_upscale: bool) {
        let fitted = if allow_upscale {
            self.inner
                .resize(width, height, image::imageops::FilterType::Lanczos3)
        } else {
            // `DynamicImage::thumbnail` enlarges to fill the box;
            // clamp the box to the image so pad_down never does.
            self.inner
                .thumbnail(width.min(self.width()), height.min(self.height()))
        };
        let (fitted_width, fitted_height) = (fitted.width(), fitted.height());
        let mut canvas =
            image::RgbaImage::from_pixel(width, height, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
        let x = (width.saturating_sub(fitted_width) / 2) as i64;
        let y = (height.saturating_sub(fitted_height) / 2) as i64;
        image::imageops::overlay(&mut canvas, &fitted.to_rgba8(), x, y);
        self.inner = image::DynamicImage::ImageRgba8(canvas);
    }

    /// A thumbnail: like [`Image::resize`], but never enlarges.
    pub fn thumbnail(mut self, width: u32, height: u32) -> Self {
        if self.width() == 0 || self.height() == 0 {
            return self;
        }
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        // `DynamicImage::thumbnail` enlarges to fill the box;
        // clamp the box to the image so a thumbnail never does.
        self.inner = self
            .inner
            .thumbnail(width.min(self.width()), height.min(self.height()));
        self
    }

    /// Crop a rectangle starting at (`x`, `y`). A rectangle that runs
    /// past an edge, or has a zero side, is an
    /// [`ImageError::InvalidArgument`] error: the canonical crop is
    /// strict, so a wrong rectangle fails loudly instead of silently
    /// cropping to the edge. Use [`Image::crop_clamped`] for the
    /// clamping behaviour and [`Image::crop_position`] for a window
    /// anchored at a [`Position`].
    pub fn crop(mut self, x: u32, y: u32, width: u32, height: u32) -> Result<Self, ImageError> {
        if width == 0 || height == 0 {
            return Err(ImageError::InvalidArgument(format!(
                "crop {width}x{height} has a zero side"
            )));
        }
        if x as u64 + width as u64 > self.width() as u64
            || y as u64 + height as u64 > self.height() as u64
        {
            return Err(ImageError::InvalidArgument(format!(
                "crop {width}x{height} at ({x},{y}) exceeds image {}x{}",
                self.width(),
                self.height()
            )));
        }
        self.inner = self.inner.crop_imm(x, y, width, height);
        Ok(self)
    }

    /// Crop a rectangle, clamping it to the image: cropping past an
    /// edge crops to the edge instead of failing. This was
    /// `rupirate-image` 0.3's `crop`; the canonical
    /// [`Image::crop`] is strict and returns a `Result`.
    pub fn crop_clamped(mut self, x: u32, y: u32, width: u32, height: u32) -> Self {
        let (image_width, image_height) = self.dimensions();
        if image_width == 0 || image_height == 0 {
            return self;
        }
        let x = x.min(image_width - 1);
        let y = y.min(image_height - 1);
        let width = width.min(image_width - x).max(1);
        let height = height.min(image_height - y).max(1);
        self.inner = self.inner.crop_imm(x, y, width, height);
        self
    }

    /// Crop a `width` x `height` window centred on a focal point, so
    /// the subject stays in frame, and resize it to exactly
    /// `width` x `height`. `focal_x` and `focal_y` run 0.0
    /// (left/top edge) to 1.0 (right/bottom edge) and are clamped;
    /// NaN means the centre. The image is scaled up when it is
    /// smaller than the window, like [`Image::cover`].
    pub fn focal_crop(mut self, width: u32, height: u32, focal_x: f32, focal_y: f32) -> Self {
        let (current_width, current_height) = self.dimensions();
        if current_width == 0 || current_height == 0 {
            return self;
        }
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let (x, y, crop_width, crop_height) = cover_region(
            current_width,
            current_height,
            width,
            height,
            focal_x,
            focal_y,
        );
        let cropped = self.inner.crop_imm(x, y, crop_width, crop_height);
        self.inner = if (crop_width, crop_height) == (width, height) {
            cropped
        } else {
            cropped.resize_exact(width, height, FilterType::Lanczos3)
        };
        self
    }

    /// Crop a `width` x `height` window from a [`Position`]. A
    /// window larger than the image returns the whole image.
    pub fn crop_position(mut self, width: u32, height: u32, position: Position) -> Self {
        let (image_width, image_height) = (self.inner.width(), self.inner.height());
        if image_width == 0 || image_height == 0 {
            return self;
        }
        let width = width.min(image_width).max(1);
        let height = height.min(image_height).max(1);
        let (x, y) = position.crop_origin(image_width, image_height, width, height);
        self.inner = self.inner.crop_imm(x, y, width, height);
        self
    }

    /// Like [`Image::focal_crop`], with a zoom: `2.0` crops a window half the
    /// target size around the focal point and resizes it back. Zoom is clamped
    /// to 1.0-100.0; non-finite means 1.0.
    pub fn focal_crop_zoom(
        mut self,
        width: u32,
        height: u32,
        focal_x: f32,
        focal_y: f32,
        zoom: f32,
    ) -> Self {
        let zoom = if zoom.is_finite() {
            zoom.clamp(1.0, 100.0)
        } else {
            1.0
        };
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        let (current_width, current_height) = (self.inner.width(), self.inner.height());
        if current_width == 0 || current_height == 0 {
            return self;
        }
        let window_width = ((width as f32 / zoom).round() as u32).max(1);
        let window_height = ((height as f32 / zoom).round() as u32).max(1);
        let window_width = window_width.min(current_width);
        let window_height = window_height.min(current_height);
        let focal_x = clean_focal(focal_x);
        let focal_y = clean_focal(focal_y);
        let x = ((focal_x * current_width as f32 - window_width as f32 / 2.0).round() as i64)
            .clamp(0, (current_width - window_width) as i64);
        let y = ((focal_y * current_height as f32 - window_height as f32 / 2.0).round() as i64)
            .clamp(0, (current_height - window_height) as i64);
        let cropped = self
            .inner
            .crop_imm(x as u32, y as u32, window_width, window_height);
        self.inner = cropped.resize_exact(width, height, image::imageops::FilterType::Lanczos3);
        self
    }

    /// Resize to fit inside `width` × `height`, then pad with
    /// `rgb` to exactly that size (the fill fit: no cropping, no
    /// stretching). The image is centred on the padding, and a
    /// smaller image is enlarged to fit.
    pub fn pad(mut self, width: u32, height: u32, rgb: [u8; 3]) -> Self {
        if self.width() == 0 || self.height() == 0 {
            return self;
        }
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        self.pad_to(width, height, rgb, true);
        self
    }

    /// Like [`Image::pad`], but never enlarges: a smaller image is
    /// centred at its own size on a `width` × `height` canvas of
    /// `rgb`.
    pub fn pad_down(mut self, width: u32, height: u32, rgb: [u8; 3]) -> Self {
        if self.width() == 0 || self.height() == 0 {
            return self;
        }
        let (width, height) = Limits::default().clamp_dimensions(width, height);
        self.pad_to(width, height, rgb, false);
        self
    }

    /// Apply a border of `size` pixels of `rgb` using a
    /// [`BorderType`]: [`BorderType::Expand`] grows the canvas,
    /// [`BorderType::Overlay`] paints the edges, and
    /// [`BorderType::Shrink`] shrinks the content inside the
    /// border. An expanding border that would pass the default
    /// [`Limits`] shrinks to the largest size that fits; an image
    /// already over the limits is returned unchanged rather than
    /// grown further.
    pub fn border(mut self, size: u32, border_type: BorderType, rgb: [u8; 3]) -> Self {
        let (width, height) = (self.inner.width(), self.inner.height());
        if width == 0 || height == 0 {
            return self;
        }
        match border_type {
            BorderType::Expand => {
                let limits = Limits::default();
                if limits.check_dimensions(width, height).is_err() {
                    return self;
                }
                let size = limits.max_border(width, height, size);
                let new_width = width + size * 2;
                let new_height = height + size * 2;
                let mut canvas = image::RgbaImage::from_pixel(
                    new_width,
                    new_height,
                    image::Rgba([rgb[0], rgb[1], rgb[2], 255]),
                );
                image::imageops::overlay(
                    &mut canvas,
                    &self.inner.to_rgba8(),
                    size as i64,
                    size as i64,
                );
                self.inner = image::DynamicImage::ImageRgba8(canvas);
            }
            BorderType::Overlay => {
                let mut rgba = self.inner.to_rgba8();
                let size = size.min(width / 2).min(height / 2);
                for (x, y, pixel) in rgba.enumerate_pixels_mut() {
                    if x < size || y < size || x >= width - size || y >= height - size {
                        *pixel = image::Rgba([rgb[0], rgb[1], rgb[2], 255]);
                    }
                }
                self.inner = image::DynamicImage::ImageRgba8(rgba);
            }
            BorderType::Shrink => {
                let inner_width = width.saturating_sub(size.saturating_mul(2)).max(1);
                let inner_height = height.saturating_sub(size.saturating_mul(2)).max(1);
                let shrunk = self.inner.resize_exact(
                    inner_width,
                    inner_height,
                    image::imageops::FilterType::Lanczos3,
                );
                let mut canvas = image::RgbaImage::from_pixel(
                    width,
                    height,
                    image::Rgba([rgb[0], rgb[1], rgb[2], 255]),
                );
                let x = ((width - inner_width) / 2) as i64;
                let y = ((height - inner_height) / 2) as i64;
                image::imageops::overlay(&mut canvas, &shrunk.to_rgba8(), x, y);
                self.inner = image::DynamicImage::ImageRgba8(canvas);
            }
        }
        self
    }

    /// Rotate 90° clockwise.
    pub fn rotate90(mut self) -> Self {
        self.inner = self.inner.rotate90();
        self
    }

    /// Rotate 180°.
    pub fn rotate180(mut self) -> Self {
        self.inner = self.inner.rotate180();
        self
    }

    /// Rotate 90° counter-clockwise.
    pub fn rotate270(mut self) -> Self {
        self.inner = self.inner.rotate270();
        self
    }

    /// Rotate clockwise by `degrees`, which may be any finite value,
    /// not only a quarter turn. The canvas grows to hold the whole
    /// rotated image, and the corners the rotation exposes are
    /// transparent. Quarter turns take the exact path. A non-finite
    /// angle leaves the image unchanged. When the rotated canvas
    /// would pass the default [`Limits`], the image is scaled down
    /// first so the result fits.
    pub fn rotate(self, degrees: f32) -> Self {
        self.rotate_on(degrees, None)
    }

    /// Like [`Image::rotate`], with the exposed corners
    /// filled with `rgb` instead of transparency.
    pub fn rotate_on(mut self, degrees: f32, rgb: Option<[u8; 3]>) -> Self {
        if !degrees.is_finite() || self.width() == 0 || self.height() == 0 {
            return self;
        }
        let degrees = degrees.rem_euclid(360.0);
        if degrees == 0.0 {
            return self;
        }
        if degrees == 90.0 {
            return self.rotate90();
        }
        if degrees == 180.0 {
            return self.rotate180();
        }
        if degrees == 270.0 {
            return self.rotate270();
        }
        let radians = (degrees as f64).to_radians();
        let (sin, cos) = radians.sin_cos();
        let (width, height) = self.dimensions();
        let canvas_width = (width as f64 * cos.abs() + height as f64 * sin.abs()).ceil();
        let canvas_height = (width as f64 * sin.abs() + height as f64 * cos.abs()).ceil();
        // Scale the source down first when the canvas would pass the
        // limits, so the allocation stays bounded.
        let limits = Limits::default();
        let fit = (limits.max_width as f64 / canvas_width)
            .min(limits.max_height as f64 / canvas_height)
            .min((limits.max_pixels as f64 / (canvas_width * canvas_height)).sqrt())
            .min(1.0);
        if fit < 1.0 {
            let scaled_width = ((width as f64 * fit).floor() as u32).max(1);
            let scaled_height = ((height as f64 * fit).floor() as u32).max(1);
            self = self.resize_exact(scaled_width, scaled_height);
        }
        let (width, height) = self.dimensions();
        let canvas_width = ((width as f64 * cos.abs() + height as f64 * sin.abs()).ceil() as u32)
            .clamp(1, limits.max_width);
        let canvas_height = ((width as f64 * sin.abs() + height as f64 * cos.abs()).ceil() as u32)
            .clamp(1, limits.max_height);
        let background = match rgb {
            Some([r, g, b]) => image::Rgba([r, g, b, 255]),
            None => image::Rgba([0, 0, 0, 0]),
        };
        let source = self.inner.to_rgba8();
        let mut canvas = image::RgbaImage::from_pixel(canvas_width, canvas_height, background);
        let (centre_x, centre_y) = (width as f64 / 2.0, height as f64 / 2.0);
        let (canvas_centre_x, canvas_centre_y) =
            (canvas_width as f64 / 2.0, canvas_height as f64 / 2.0);
        for (x, y, pixel) in canvas.enumerate_pixels_mut() {
            // Inverse-map the canvas pixel into source coordinates
            // (rotate by -degrees around the centre), then sample
            // bilinearly.
            let dx = x as f64 + 0.5 - canvas_centre_x;
            let dy = y as f64 + 0.5 - canvas_centre_y;
            let source_x = dx * cos + dy * sin + centre_x - 0.5;
            let source_y = -dx * sin + dy * cos + centre_y - 0.5;
            if let Some(sample) = bilinear(&source, source_x, source_y) {
                *pixel = sample;
            }
        }
        self.inner = DynamicImage::ImageRgba8(canvas);
        self
    }

    /// Mirror left–right.
    pub fn flip_horizontal(mut self) -> Self {
        self.inner = self.inner.fliph();
        self
    }

    /// Mirror top–bottom.
    pub fn flip_vertical(mut self) -> Self {
        self.inner = self.inner.flipv();
        self
    }
}

/// Bilinear sample of `source` at fractional (`x`, `y`), or `None`
/// when the point lies outside the image. Edge pixels clamp.
fn bilinear(source: &image::RgbaImage, x: f64, y: f64) -> Option<image::Rgba<u8>> {
    let (width, height) = source.dimensions();
    if x < -0.5 || y < -0.5 || x > width as f64 - 0.5 || y > height as f64 - 0.5 {
        return None;
    }
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let clamp_x = |value: f64| (value as i64).clamp(0, width as i64 - 1) as u32;
    let clamp_y = |value: f64| (value as i64).clamp(0, height as i64 - 1) as u32;
    let corners = [
        (clamp_x(x0), clamp_y(y0), (1.0 - fx) * (1.0 - fy)),
        (clamp_x(x0 + 1.0), clamp_y(y0), fx * (1.0 - fy)),
        (clamp_x(x0), clamp_y(y0 + 1.0), (1.0 - fx) * fy),
        (clamp_x(x0 + 1.0), clamp_y(y0 + 1.0), fx * fy),
    ];
    let mut channels = [0.0f64; 4];
    for (cx, cy, weight) in corners {
        let pixel = source.get_pixel(cx, cy);
        for channel in 0..4 {
            channels[channel] += pixel[channel] as f64 * weight;
        }
    }
    Some(image::Rgba([
        channels[0].round().clamp(0.0, 255.0) as u8,
        channels[1].round().clamp(0.0, 255.0) as u8,
        channels[2].round().clamp(0.0, 255.0) as u8,
        channels[3].round().clamp(0.0, 255.0) as u8,
    ]))
}

#[cfg(test)]
mod tests {
    use image::GenericImageView as _;

    use crate::core::test_helpers::{halves, numbered, red_rows, test_image};
    use crate::{BorderType, Image, ImageError, Position};

    #[test]
    fn cover_of_a_strip_does_not_allocate_the_intermediate() {
        // 16384x10 covered to 16384x16384: the old upscale-then-crop
        // path allocated a 16384x16384 intermediate from a strip (and
        // a 268M-pixel one for taller targets). The crop-first path
        // only ever holds the source and the target. Use a thin
        // target here so the test stays fast, and check geometry.
        let image = Image::solid(4000, 10, [255, 0, 0]).cover(100, 100);
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(50, 50)[0], 255);
        let image = Image::solid(10, 4000, [0, 0, 255]).cover(100, 100);
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(50, 50)[2], 255);
    }

    #[test]
    fn cover_down_never_enlarges() {
        let image = Image::solid(200, 100, [1, 2, 3]).cover_down(400, 400);
        // Largest square crop of a 200x100 image, no upscale.
        assert_eq!(image.dimensions(), (100, 100));
        let image = Image::solid(200, 100, [1, 2, 3]).cover_down(50, 50);
        assert_eq!(image.dimensions(), (50, 50));
    }

    #[test]
    fn scale_ignores_non_finite_and_non_positive_factors() {
        for factor in [f32::NAN, f32::INFINITY, 0.0, -2.0] {
            assert_eq!(
                Image::solid(100, 50, [1, 2, 3]).scale(factor).dimensions(),
                (100, 50),
                "factor {factor}"
            );
        }
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).scale(0.5).dimensions(),
            (50, 25)
        );
    }

    #[test]
    fn focal_nan_means_centre() {
        let mut buffer = image::RgbImage::new(200, 100);
        for (x, _, pixel) in buffer.enumerate_pixels_mut() {
            let value = if x < 100 { 0 } else { 255 };
            *pixel = image::Rgb([value, value, value]);
        }
        let image = Image::from_dynamic(image::DynamicImage::ImageRgb8(buffer));
        // Centre focal point: the window straddles the halves.
        let centred = image.focal_crop(50, 50, f32::NAN, f32::NAN);
        assert_eq!(centred.dimensions(), (50, 50));
        assert_eq!(centred.pixel(5, 25)[0], 0);
        assert_eq!(centred.pixel(45, 25)[0], 255);
    }

    #[test]
    fn rotate_grows_the_canvas() {
        // 100x50 at 45 degrees: canvas is ceil(150 * cos45) = 107.
        let image = Image::solid(100, 50, [255, 0, 0]).rotate(45.0);
        assert_eq!(image.dimensions(), (107, 107));
        // Centre stays red, corners are transparent.
        assert_eq!(image.pixel(53, 53)[0], 255);
        assert_eq!(image.pixel(0, 0)[3], 0);
        // On a background colour the corners take that colour.
        let image = Image::solid(100, 50, [255, 0, 0]).rotate_on(45.0, Some([0, 0, 255]));
        assert_eq!(image.pixel(0, 0), image::Rgba([0, 0, 255, 255]));
        // Quarter turns are exact, negatives wrap, non-finite is a no-op.
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).rotate(90.0).dimensions(),
            (50, 100)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).rotate(-90.0).dimensions(),
            (50, 100)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3])
                .rotate(f32::NAN)
                .dimensions(),
            (100, 50)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).rotate(360.0).dimensions(),
            (100, 50)
        );
    }

    #[test]
    fn border_shrinks_to_the_largest_fitting_size() {
        // 16000 wide leaves 384 px of width headroom, so the largest
        // border is 192, not the 156 the old halving loop landed on.
        let image =
            Image::solid(16_000, 100, [1, 2, 3]).border(10_000, BorderType::Expand, [0, 0, 0]);
        assert_eq!(image.dimensions(), (16_384, 484));
    }

    #[test]
    fn resize_changes_dimensions() {
        let img = test_image().resize(8, 4);
        assert_eq!(img.width(), 8);
        assert_eq!(img.height(), 4);
    }

    #[test]
    fn resize_width_keeps_aspect_ratio() {
        let img = test_image().resize_width(10);
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 5);
    }

    #[test]
    fn resize_height_keeps_aspect_ratio() {
        let img = test_image().resize_height(5);
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 5);
    }

    #[test]
    fn thumbnail_never_enlarges() {
        let img = test_image().thumbnail(100, 100);
        assert_eq!(img.width(), 20);
        assert_eq!(img.height(), 10);
        let img = test_image().thumbnail(10, 10);
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 5);
    }

    #[test]
    fn crop_and_invalid_crop() {
        let img = test_image().crop(0, 0, 10, 10).unwrap();
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 10);
        assert!(matches!(
            test_image().crop(15, 0, 10, 10).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
    }

    #[test]
    fn rotate_swaps_dimensions() {
        // Quarter turns are exact through rotate(f32) and rotate90.
        let img = test_image().rotate(90.0);
        assert_eq!(img.width(), 10);
        assert_eq!(img.height(), 20);
        let img = test_image().rotate90();
        assert_eq!(img.dimensions(), (10, 20));
        // Any other angle grows the canvas instead of erroring.
        assert!(test_image().rotate(45.0).width() > 10);
    }

    #[test]
    fn flip_horizontal_swaps_halves() {
        let img = test_image().flip_horizontal();
        // Left half was red; after flipping it is blue.
        assert_eq!(img.inner.get_pixel(0, 0)[2], 255);
        assert_eq!(img.inner.get_pixel(19, 0)[0], 255);
    }

    #[test]
    fn named_verbs_cover_the_fit_behaviours() {
        // Contain: 20x10 into 10x10 keeps aspect, lands at 10x5.
        assert_eq!(test_image().resize(10, 10).dimensions(), (10, 5));
        // Stretch: exact box, aspect changed.
        assert_eq!(test_image().resize_exact(10, 10).dimensions(), (10, 10));
        // Cover: exact box, no stretching.
        assert_eq!(test_image().cover(10, 10).dimensions(), (10, 10));
        // Fill without enlarging: exact box, colour fills the rest.
        let filled = test_image().pad_down(10, 10, [0, 0, 255]);
        assert_eq!(filled.dimensions(), (10, 10));
        assert_eq!(filled.pixel(5, 0)[2], 255); // padding on top
        assert_eq!(filled.pixel(2, 5)[0], 255); // red half in the middle
        assert_eq!(filled.pixel(7, 5)[2], 255); // blue half in the middle
                                                // Fill upscales a smaller image and pads it.
        let filled = test_image().pad(40, 40, [0, 0, 255]);
        assert_eq!(filled.dimensions(), (40, 40));
        assert_eq!(filled.pixel(10, 20)[0], 255);
        assert_eq!(filled.pixel(30, 20)[2], 255);
        // pad_down never enlarges the image itself.
        let filled = test_image().pad_down(40, 40, [0, 0, 255]);
        assert_eq!(filled.dimensions(), (40, 40));
        assert_eq!(filled.pixel(10, 15)[0], 255);
        assert_eq!(filled.pixel(10, 5)[2], 255);
        // Thumbnail never enlarges.
        assert_eq!(test_image().thumbnail(100, 100).dimensions(), (20, 10));
    }

    #[test]
    fn crop_position_takes_the_right_window() {
        // TopRight of the 20x10 red/blue image is blue.
        let img = test_image().crop_position(10, 10, Position::TopRight);
        assert_eq!(img.dimensions(), (10, 10));
        assert_eq!(img.pixel(0, 0)[2], 255);
        // TopLeft is red.
        let img = test_image().crop_position(10, 10, Position::TopLeft);
        assert_eq!(img.pixel(0, 0)[0], 255);
        // A window larger than the image returns the whole image.
        let img = test_image().crop_position(100, 100, Position::Center);
        assert_eq!(img.dimensions(), (20, 10));
    }

    #[test]
    fn crop_overflow_cannot_panic() {
        // x + width overflows u32; the old code panicked in debug.
        assert!(matches!(
            test_image().crop(u32::MAX, 0, 10, 10).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
        assert!(matches!(
            test_image().crop(0, u32::MAX, 10, 10).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
    }

    #[test]
    fn extreme_drawing_and_zero_crop_never_panic() {
        let image = Image::solid(10, 10, [0, 0, 0])
            .draw_rectangle(i64::MAX - 1, 0, u32::MAX, 5, [255, 0, 0])
            .draw_circle(i64::MIN + 1, i64::MAX - 1, u32::MAX, [0, 255, 0])
            .draw_line(i64::MIN / 2, 5, i64::MAX / 2, 5, [255, 255, 255]);
        assert_eq!(image.pixel(5, 5)[0], 255);
        assert!(matches!(
            test_image().crop(0, 0, 0, 5).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
        assert!(matches!(
            test_image().crop(0, 0, 5, 0).unwrap_err(),
            ImageError::InvalidArgument(_)
        ));
    }

    #[test]
    fn focal_crop_keeps_subject_in_frame() {
        let left = halves(200, 100).focal_crop(50, 50, 0.1, 0.5);
        assert_eq!(left.dimensions(), (50, 50));
        assert_eq!(left.pixel(25, 25)[0], 0);
        let right = halves(200, 100).focal_crop(50, 50, 0.9, 0.5);
        assert_eq!(right.pixel(25, 25)[0], 255);
        // Out-of-range focal points clamp to the edges.
        let clamped = halves(200, 100).focal_crop(50, 50, -5.0, 5.0);
        assert_eq!(clamped.dimensions(), (50, 50));
    }

    #[test]
    fn focal_crop_zoom_zooms_into_the_subject() {
        // Zoom 2 on the right half: the window is 25x25 around the
        // focal point, resized back to 50x50, still all white.
        let img = halves(200, 100).focal_crop_zoom(50, 50, 0.9, 0.5, 2.0);
        assert_eq!(img.dimensions(), (50, 50));
        assert_eq!(img.pixel(25, 25)[0], 255);
        let img = halves(200, 100).focal_crop_zoom(50, 50, 0.1, 0.5, 2.0);
        assert_eq!(img.pixel(25, 25)[0], 0);
    }

    #[test]
    fn scale_by_factor() {
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).scale(0.5).dimensions(),
            (50, 25)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).scale(2.0).dimensions(),
            (200, 100)
        );
        // Non-finite and non-positive factors leave the image alone.
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3])
                .scale(f32::NAN)
                .dimensions(),
            (100, 50)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3]).scale(0.0).dimensions(),
            (100, 50)
        );
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3])
                .scale(f32::INFINITY)
                .dimensions(),
            (100, 50)
        );
    }

    #[test]
    fn border_types() {
        let image = Image::solid(100, 100, [255, 0, 0]).border(10, BorderType::Expand, [0, 0, 255]);
        assert_eq!(image.dimensions(), (120, 120));
        assert_eq!(image.pixel(5, 5)[2], 255);
        assert_eq!(image.pixel(60, 60)[0], 255);
        // Overlay keeps the canvas size and paints the edges.
        let image =
            Image::solid(100, 100, [255, 0, 0]).border(10, BorderType::Overlay, [0, 0, 255]);
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(5, 5)[2], 255);
        assert_eq!(image.pixel(50, 50)[0], 255);
        // Shrink keeps the canvas size and shrinks the content.
        let image = Image::solid(100, 100, [255, 0, 0]).border(10, BorderType::Shrink, [0, 0, 255]);
        assert_eq!(image.dimensions(), (100, 100));
        assert_eq!(image.pixel(5, 5)[2], 255);
        assert_eq!(image.pixel(50, 50)[0], 255);
    }

    #[test]
    fn rotate_accepts_negative_quarter_turns() {
        let img = test_image().rotate(-90.0);
        assert_eq!(img.dimensions(), (10, 20));
        let img = test_image().rotate(360.0);
        assert_eq!(img.dimensions(), (20, 10));
    }

    #[test]
    fn flip_both_ways_is_a_180_rotation() {
        let a = numbered().flip_horizontal().flip_vertical();
        let b = numbered().rotate180();
        assert_eq!(red_rows(&a), red_rows(&b));
    }

    #[test]
    fn rotate_on_turns_to_any_angle() {
        let image = Image::solid(100, 50, [255, 0, 0]).rotate_on(45.0, None);
        assert_eq!(image.dimensions(), (107, 107));
        assert_eq!(image.pixel(53, 53)[0], 255);
        assert_eq!(image.pixel(0, 0)[3], 0);
        let image = Image::solid(100, 50, [255, 0, 0]).rotate_on(45.0, Some([0, 0, 255]));
        assert_eq!(image.pixel(0, 0), image::Rgba([0, 0, 255, 255]));
        assert_eq!(
            Image::solid(100, 50, [1, 2, 3])
                .rotate_on(f32::NAN, None)
                .dimensions(),
            (100, 50)
        );
        // A non-finite angle is a no-op.
        assert_eq!(test_image().rotate(f32::INFINITY).dimensions(), (20, 10));
    }

    #[test]
    fn cover_of_a_strip_and_border_exactness() {
        assert_eq!(
            Image::solid(4000, 10, [255, 0, 0])
                .cover(100, 100)
                .dimensions(),
            (100, 100)
        );
        // Largest fitting border: (16384 - 16000) / 2 = 192.
        let image =
            Image::solid(16_000, 100, [1, 2, 3]).border(10_000, BorderType::Expand, [0, 0, 0]);
        assert_eq!(image.dimensions(), (16_384, 484));
    }
}
