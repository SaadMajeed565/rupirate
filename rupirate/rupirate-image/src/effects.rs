//! Colour, tone, and drawing operations on [`Image`].

use image::imageops::FilterType;
use image::DynamicImage;

use crate::Image;

/// A blur/sharpen sigma in 0..=100: NaN becomes 0, infinities become
/// the near end.
pub(crate) fn clamp_sigma(sigma: f32) -> f32 {
    if sigma.is_nan() {
        0.0
    } else {
        sigma.clamp(0.0, 100.0)
    }
}

impl Image {
    /// Convert to grayscale.
    pub fn grayscale(mut self) -> Self {
        self.inner = self.inner.grayscale();
        self
    }

    /// Invert every colour.
    pub fn invert(mut self) -> Self {
        self.inner.invert();
        self
    }

    /// Gaussian blur; `sigma` is the blur radius in pixels, clamped to
    /// 0–100. A sigma of 0 (or NaN) leaves the image unchanged.
    pub fn blur(mut self, sigma: f32) -> Self {
        let sigma = clamp_sigma(sigma);
        if sigma == 0.0 {
            return self;
        }
        self.inner = self.inner.blur(sigma);
        self
    }

    /// Sharpen; larger `sigma` sharpens more coarsely, `threshold`
    /// (0–255) leaves near-flat areas alone. `sigma` is clamped to
    /// 0–100; a sigma of 0 (or NaN) leaves the image unchanged.
    pub fn sharpen(mut self, sigma: f32, threshold: i32) -> Self {
        let sigma = clamp_sigma(sigma);
        if sigma == 0.0 {
            return self;
        }
        self.inner = self.inner.unsharpen(sigma, threshold.clamp(0, 255));
        self
    }

    /// Brighten (`value` > 0) or darken (`value` < 0); clamped to
    /// −255 to 255.
    pub fn brightness(mut self, value: i32) -> Self {
        self.inner = self.inner.brighten(value.clamp(-255, 255));
        self
    }

    /// Adjust contrast; `0.0` is no change, negative lowers it.
    /// Non-finite values are ignored and the range is clamped to
    /// −100–100.
    pub fn contrast(mut self, value: f32) -> Self {
        if !value.is_finite() {
            return self;
        }
        self.inner = self.inner.adjust_contrast(value.clamp(-100.0, 100.0));
        self
    }

    /// Adjust gamma: values over 1.0 brighten the mid-tones, under
    /// 1.0 darken them. Clamped to 0.1–10.0; non-finite values and
    /// values at or below 0 are ignored.
    pub fn gamma(mut self, gamma: f32) -> Self {
        if !gamma.is_finite() || gamma <= 0.0 {
            return self;
        }
        let exponent = 1.0 / gamma.clamp(0.1, 10.0);
        let mut rgba = self.inner.to_rgba8();
        for pixel in rgba.pixels_mut() {
            for channel in pixel.0.iter_mut().take(3) {
                let value = *channel as f32 / 255.0;
                *channel = (value.powf(exponent) * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Shift each colour channel by `red`, `green`, `blue`, each
    /// clamped to −100..100. Positive values add colour, negative
    /// values remove it; channels saturate at the ends.
    pub fn colorize(mut self, red: i32, green: i32, blue: i32) -> Self {
        let shifts = [
            red.clamp(-100, 100),
            green.clamp(-100, 100),
            blue.clamp(-100, 100),
        ];
        let mut rgba = self.inner.to_rgba8();
        for pixel in rgba.pixels_mut() {
            for channel in 0..3 {
                pixel[channel] = (pixel[channel] as i32 + shifts[channel]).clamp(0, 255) as u8;
            }
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Rotate the hue by `degrees` (360 is a full turn back to the
    /// same colours).
    pub fn hue(mut self, degrees: i32) -> Self {
        self.inner = self.inner.huerotate(degrees.rem_euclid(360));
        self
    }

    /// Scale the colour saturation: `1.0` is unchanged, `0.0` is
    /// grayscale, `2.0` doubles it. Clamped to 0.0–4.0; non-finite
    /// values are ignored.
    pub fn saturation(mut self, factor: f32) -> Self {
        if !factor.is_finite() {
            return self;
        }
        let factor = factor.clamp(0.0, 4.0);
        if factor == 1.0 {
            return self;
        }
        let mut rgba = self.inner.to_rgba8();
        for pixel in rgba.pixels_mut() {
            let (red, green, blue) = (pixel[0] as f32, pixel[1] as f32, pixel[2] as f32);
            // Scale each channel's distance from the grey point
            // (Rec. 601 luma, the same weights grayscale uses).
            let grey = 0.299 * red + 0.587 * green + 0.114 * blue;
            for (channel, value) in [red, green, blue].iter().enumerate() {
                pixel[channel] = (grey + (value - grey) * factor).clamp(0.0, 255.0) as u8;
            }
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Multiply the alpha channel by `opacity` (0.0 transparent to
    /// 1.0 unchanged). Values outside the range are clamped;
    /// non-finite values are ignored.
    pub fn opacity(mut self, opacity: f32) -> Self {
        if !opacity.is_finite() {
            return self;
        }
        let opacity = opacity.clamp(0.0, 1.0);
        let mut rgba = self.inner.to_rgba8();
        for pixel in rgba.pixels_mut() {
            pixel[3] = (pixel[3] as f32 * opacity) as u8;
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Composite the image over a solid `rgb` background, so
    /// transparent areas take that colour and the result is opaque.
    /// Use it before encoding to JPEG, which has no alpha.
    pub fn flatten(mut self, rgb: [u8; 3]) -> Self {
        let (width, height) = self.dimensions();
        let mut canvas =
            image::RgbaImage::from_pixel(width, height, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
        image::imageops::overlay(&mut canvas, &self.inner.to_rgba8(), 0, 0);
        self.inner = DynamicImage::ImageRgba8(canvas);
        self
    }

    /// Fill the whole image with `rgb`, opaque.
    pub fn fill(mut self, rgb: [u8; 3]) -> Self {
        let (width, height) = self.dimensions();
        self.inner = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            width,
            height,
            image::Rgba([rgb[0], rgb[1], rgb[2], 255]),
        ));
        self
    }

    /// Sepia tone: warm the colours with the standard sepia matrix.
    pub fn sepia(mut self) -> Self {
        let mut rgba = self.inner.to_rgba8();
        for pixel in rgba.pixels_mut() {
            let (red, green, blue) = (pixel[0] as f32, pixel[1] as f32, pixel[2] as f32);
            pixel[0] = (0.393 * red + 0.769 * green + 0.189 * blue).clamp(0.0, 255.0) as u8;
            pixel[1] = (0.349 * red + 0.686 * green + 0.168 * blue).clamp(0.0, 255.0) as u8;
            pixel[2] = (0.272 * red + 0.534 * green + 0.131 * blue).clamp(0.0, 255.0) as u8;
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Pixelate: shrink the image into `block` x `block` squares and
    /// blow it back up with nearest-neighbour sampling, so each block
    /// becomes one flat colour. `block` is at least 1.
    pub fn pixelate(mut self, block: u32) -> Self {
        let block = block.max(1);
        let (width, height) = self.dimensions();
        if width == 0 || height == 0 {
            return self;
        }
        let small_width = (width / block).max(1);
        let small_height = (height / block).max(1);
        let small =
            image::imageops::resize(&self.inner, small_width, small_height, FilterType::Nearest);
        let back = image::imageops::resize(&small, width, height, FilterType::Nearest);
        self.inner = DynamicImage::ImageRgba8(back);
        self
    }

    /// Trim uniform borders: crop away edge rows and columns whose
    /// pixels all match the top-left corner colour within
    /// `tolerance` per channel (0 is exact). A uniform image comes
    /// back unchanged.
    pub fn trim(mut self, tolerance: u8) -> Self {
        let (width, height) = self.dimensions();
        if width == 0 || height == 0 {
            return self;
        }
        let rgba = self.inner.to_rgba8();
        let reference = *rgba.get_pixel(0, 0);
        let matches = |pixel: &image::Rgba<u8>| {
            (0..4).all(|channel| pixel[channel].abs_diff(reference[channel]) <= tolerance)
        };
        let (mut min_x, mut min_y) = (width, height);
        let (mut max_x, mut max_y) = (0u32, 0u32);
        let mut found = false;
        for (x, y, pixel) in rgba.enumerate_pixels() {
            if !matches(pixel) {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
        if !found {
            return self;
        }
        self.inner = self
            .inner
            .crop_imm(min_x, min_y, max_x - min_x + 1, max_y - min_y + 1);
        self
    }

    /// Draw a filled rectangle of `rgb` with its top-left corner at
    /// (`x`, `y`). Parts outside the image are clipped, never a
    /// panic.
    pub fn draw_rectangle(mut self, x: i64, y: i64, width: u32, height: u32, rgb: [u8; 3]) -> Self {
        let (image_width, image_height) = self.dimensions();
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(width as i64).min(image_width as i64);
        let y1 = y.saturating_add(height as i64).min(image_height as i64);
        if x1 <= x0 || y1 <= y0 {
            return self;
        }
        let mut rgba = self.inner.to_rgba8();
        for py in y0..y1 {
            for px in x0..x1 {
                *rgba.get_pixel_mut(px as u32, py as u32) =
                    image::Rgba([rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Draw a filled circle of `rgb` centred at (`centre_x`,
    /// `centre_y`) with the given `radius`. Parts outside the image
    /// are clipped.
    pub fn draw_circle(mut self, centre_x: i64, centre_y: i64, radius: u32, rgb: [u8; 3]) -> Self {
        let (image_width, image_height) = self.dimensions();
        let radius = radius as i64;
        let x0 = centre_x.saturating_sub(radius).max(0);
        let y0 = centre_y.saturating_sub(radius).max(0);
        let x1 = centre_x
            .saturating_add(radius)
            .saturating_add(1)
            .min(image_width as i64);
        let y1 = centre_y
            .saturating_add(radius)
            .saturating_add(1)
            .min(image_height as i64);
        if x1 <= x0 || y1 <= y0 {
            return self;
        }
        let mut rgba = self.inner.to_rgba8();
        for py in y0..y1 {
            for px in x0..x1 {
                // i128: px - centre_x overflows i64 for a centre
                // near i64::MIN, and the squares overflow sooner.
                let dx = px as i128 - centre_x as i128;
                let dy = py as i128 - centre_y as i128;
                if dx * dx + dy * dy <= radius as i128 * radius as i128 {
                    *rgba.get_pixel_mut(px as u32, py as u32) =
                        image::Rgba([rgb[0], rgb[1], rgb[2], 255]);
                }
            }
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Draw a one-pixel line of `rgb` from (`x1`, `y1`) to (`x2`,
    /// `y2`). The line is clipped to the image first, so extreme
    /// coordinates cost no more than the visible segment.
    pub fn draw_line(mut self, x1: i64, y1: i64, x2: i64, y2: i64, rgb: [u8; 3]) -> Self {
        let (image_width, image_height) = self.dimensions();
        if image_width == 0 || image_height == 0 {
            return self;
        }
        let Some((mut x, mut y, end_x, end_y)) = clip_segment(
            x1,
            y1,
            x2,
            y2,
            image_width as i64 - 1,
            image_height as i64 - 1,
        ) else {
            return self;
        };
        let mut rgba = self.inner.to_rgba8();
        let dx = (end_x - x).abs();
        let dy = -(end_y - y).abs();
        let step_x = if x < end_x { 1 } else { -1 };
        let step_y = if y < end_y { 1 } else { -1 };
        let mut error = dx + dy;
        loop {
            *rgba.get_pixel_mut(x as u32, y as u32) = image::Rgba([rgb[0], rgb[1], rgb[2], 255]);
            if x == end_x && y == end_y {
                break;
            }
            let doubled = 2 * error;
            if doubled >= dy {
                error += dy;
                x += step_x;
            }
            if doubled <= dx {
                error += dx;
                y += step_y;
            }
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }

    /// Set one pixel to `rgb`, opaque. Coordinates outside the image
    /// are ignored.
    pub fn draw_pixel(mut self, x: u32, y: u32, rgb: [u8; 3]) -> Self {
        if x >= self.width() || y >= self.height() {
            return self;
        }
        let mut rgba = self.inner.to_rgba8();
        *rgba.get_pixel_mut(x, y) = image::Rgba([rgb[0], rgb[1], rgb[2], 255]);
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }
}

impl Image {
    /// Multiply every RGB channel by `factor` (alpha untouched).
    /// Crate-private: the Open Graph preset darkens its background
    /// image with it; it is not a public vocabulary word.
    #[cfg(feature = "og")]
    pub(crate) fn scale_rgb(mut self, factor: f32) -> Self {
        let mut rgba = self.inner.to_rgba8();
        for pixel in rgba.pixels_mut() {
            for channel in 0..3 {
                pixel[channel] = (pixel[channel] as f32 * factor) as u8;
            }
        }
        self.inner = DynamicImage::ImageRgba8(rgba);
        self
    }
}

/// Clip a segment to the rectangle `[0, max_x] x [0, max_y]`
/// (Liang-Barsky in exact `i128` rationals, so coordinates near
/// `i64::MIN`/`MAX` clip correctly instead of losing the segment
/// to `f64` rounding), returning integer endpoints, or `None`
/// when the segment misses the rectangle entirely.
fn clip_segment(
    x1: i64,
    y1: i64,
    x2: i64,
    y2: i64,
    max_x: i64,
    max_y: i64,
) -> Option<(i64, i64, i64, i64)> {
    let (x1, y1, dx, dy) = (
        x1 as i128,
        y1 as i128,
        x2 as i128 - x1 as i128,
        y2 as i128 - y1 as i128,
    );
    // t bounds as num/den with den > 0, starting at [0, 1].
    let (mut lo_num, mut lo_den) = (0i128, 1i128);
    let (mut hi_num, mut hi_den) = (1i128, 1i128);
    // Inequalities p * t <= q for the four edges.
    for (p, q) in [
        (-dx, x1),
        (dx, max_x as i128 - x1),
        (-dy, y1),
        (dy, max_y as i128 - y1),
    ] {
        if p == 0 {
            if q < 0 {
                return None;
            }
        } else if p > 0 {
            // t <= q / p
            if q * hi_den < hi_num * p {
                hi_num = q;
                hi_den = p;
            }
        } else {
            // t >= q / p, written with a positive denominator.
            if (-q) * lo_den > lo_num * (-p) {
                lo_num = -q;
                lo_den = -p;
            }
        }
        if lo_num * hi_den > hi_num * lo_den {
            return None;
        }
    }
    // Endpoint coordinate: start + delta * num/den, computed in
    // pieces so no intermediate overflows i128. num/den is in
    // [0, 1] here, because the bounds started there and only moved
    // inward (a bound outside would have emptied the interval).
    let at = |start: i128, delta: i128, num: i128, den: i128, max: i64| -> i64 {
        let base = start + (delta / den) * num;
        let frac = (delta % den) * num;
        let rounded = if frac >= 0 {
            (frac + den / 2) / den
        } else {
            -((-frac + den / 2) / den)
        };
        (base + rounded).clamp(0, max as i128) as i64
    };
    Some((
        at(x1, dx, lo_num, lo_den, max_x),
        at(y1, dy, lo_num, lo_den, max_y),
        at(x1, dx, hi_num, hi_den, max_x),
        at(y1, dy, hi_num, hi_den, max_y),
    ))
}

#[cfg(test)]
mod tests {
    use crate::core::test_helpers::{halves, test_image};
    use crate::Image;
    use image::GenericImageView as _;

    #[test]
    fn gamma_colorize_hue_saturation() {
        let pixel = Image::solid(10, 10, [128, 128, 128]).gamma(2.0).pixel(0, 0);
        assert!(pixel[0] > 128);
        let pixel = Image::solid(10, 10, [128, 128, 128])
            .gamma(f32::NAN)
            .pixel(0, 0);
        assert_eq!(pixel[0], 128);
        let pixel = Image::solid(10, 10, [100, 100, 100])
            .colorize(50, -50, 0)
            .pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [150, 50, 100]);
        // Hue: red rotated 120 degrees is green-dominant (the image
        // crate rotates in YIQ space, so green lands near 113, not
        // 255), and 360 is unchanged.
        let pixel = Image::solid(10, 10, [255, 0, 0]).hue(120).pixel(0, 0);
        assert!(pixel[1] > 100 && pixel[0] < 60, "{pixel:?}");
        let pixel = Image::solid(10, 10, [255, 0, 0]).hue(360).pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [255, 0, 0]);
        // Saturation 0 is grayscale, 1 is unchanged, NaN is ignored.
        let pixel = Image::solid(10, 10, [200, 100, 50])
            .saturation(0.0)
            .pixel(0, 0);
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
        let pixel = Image::solid(10, 10, [200, 100, 50])
            .saturation(1.0)
            .pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [200, 100, 50]);
        let pixel = Image::solid(10, 10, [200, 100, 50])
            .saturation(f32::NAN)
            .pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [200, 100, 50]);
    }

    #[test]
    fn opacity_and_flatten() {
        let image = Image::solid(10, 10, [255, 0, 0]).opacity(0.5);
        assert_eq!(image.pixel(0, 0)[3], 127);
        let flattened = image.flatten([0, 0, 255]);
        let pixel = flattened.pixel(0, 0);
        assert_eq!(pixel[3], 255);
        assert!(pixel[0] > 100 && pixel[2] > 100, "{pixel:?}");
        // Non-finite opacity is ignored.
        assert_eq!(
            Image::solid(10, 10, [1, 2, 3])
                .opacity(f32::NAN)
                .pixel(0, 0)[3],
            255
        );
    }

    #[test]
    fn trim_removes_uniform_borders() {
        let image = Image::solid(100, 80, [255, 255, 255])
            .draw_rectangle(20, 10, 30, 40, [255, 0, 0])
            .trim(0);
        assert_eq!(image.dimensions(), (30, 40));
        assert_eq!(image.pixel(0, 0)[0], 255);
        // A uniform image is unchanged, tolerance absorbs near matches.
        assert_eq!(
            Image::solid(10, 10, [5, 5, 5]).trim(0).dimensions(),
            (10, 10)
        );
        let image = Image::solid(50, 50, [250, 250, 250])
            .draw_rectangle(10, 10, 10, 10, [240, 240, 240])
            .trim(16);
        assert_eq!(image.dimensions(), (50, 50));
    }

    #[test]
    fn drawing_clips_to_the_image() {
        let image = Image::solid(20, 20, [0, 0, 0])
            .draw_rectangle(-5, -5, 10, 10, [255, 0, 0])
            .draw_circle(15, 15, 4, [0, 255, 0])
            .draw_line(0, 19, 19, 0, [0, 0, 255])
            .draw_pixel(3, 3, [255, 255, 0]);
        assert_eq!(image.pixel(0, 0)[0], 255);
        assert_eq!(image.pixel(15, 15)[1], 255);
        assert_eq!(image.pixel(10, 9)[2], 255);
        assert_eq!(image.pixel(3, 3), image::Rgba([255, 255, 0, 255]));
        // Extreme line coordinates clip instead of looping forever.
        let image = Image::solid(10, 10, [0, 0, 0]).draw_line(
            i64::MIN / 2,
            5,
            i64::MAX / 2,
            5,
            [255, 255, 255],
        );
        assert_eq!(image.pixel(5, 5)[0], 255);
        // Extreme rectangle/circle coordinates saturate, never overflow.
        let image = Image::solid(10, 10, [0, 0, 0])
            .draw_rectangle(i64::MAX - 1, 0, u32::MAX, 5, [255, 0, 0])
            .draw_circle(i64::MIN + 1, i64::MAX - 1, u32::MAX, [0, 255, 0]);
        assert_eq!(image.pixel(0, 0)[0], 0);
        // A line that misses entirely is a no-op.
        let image = Image::solid(10, 10, [0, 0, 0]).draw_line(-100, -100, -50, -50, [255, 0, 0]);
        assert_eq!(image.pixel(0, 0)[0], 0);
    }

    #[test]
    fn blur_and_sharpen_zero_sigma_are_no_ops() {
        // The image crate panics on unsharpen sigma 0; these must not.
        let image = Image::solid(10, 10, [9, 8, 7]).blur(0.0).sharpen(0.0, 0);
        assert_eq!(image.pixel(0, 0), image::Rgba([9, 8, 7, 255]));
        let image = Image::solid(10, 10, [200, 200, 200]).brightness(i32::MAX);
        assert_eq!(image.pixel(0, 0)[0], 255);
    }

    #[test]
    fn grayscale_equalizes_channels() {
        let img = test_image().grayscale();
        let pixel = img.inner.get_pixel(0, 0);
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
    }

    #[test]
    fn sepia_warms_white_and_red() {
        let pixel = Image::solid(10, 10, [255, 255, 255]).sepia().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [255, 255, 238]);
        let pixel = Image::solid(10, 10, [255, 0, 0]).sepia().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [100, 88, 69]);
    }

    #[test]
    fn invert_flips_red_to_cyan() {
        let pixel = Image::solid(10, 10, [255, 0, 0]).invert().pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [0, 255, 255]);
    }

    #[test]
    fn pixelate_flattens_halves() {
        let image = halves(4, 4).pixelate(2);
        assert_eq!(image.dimensions(), (4, 4));
        assert_eq!(image.pixel(0, 0)[0], 0);
        assert_eq!(image.pixel(3, 0)[0], 255);
        // A solid image survives pixelation unchanged.
        let image = Image::solid(100, 100, [9, 8, 7]).pixelate(10);
        assert_eq!(image.pixel(50, 50), image::Rgba([9, 8, 7, 255]));
    }

    #[test]
    fn sharpen_changes_edges_but_keeps_size() {
        let image = halves(100, 100).sharpen(2.5, 0);
        assert_eq!(image.dimensions(), (100, 100));
        let image = halves(100, 100).sharpen(0.0, 0);
        assert_eq!(image.dimensions(), (100, 100));
    }

    #[test]
    fn gamma_and_colorize() {
        // Gamma 1.0 is a no-op.
        let pixel = Image::solid(10, 10, [128, 128, 128]).gamma(1.0).pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [128, 128, 128]);
        // Gamma over 1.0 brightens mid-tones.
        let pixel = Image::solid(10, 10, [128, 128, 128]).gamma(2.0).pixel(0, 0);
        assert!(pixel[0] > 128);
        // Gamma under 1.0 darkens mid-tones.
        let pixel = Image::solid(10, 10, [128, 128, 128]).gamma(0.5).pixel(0, 0);
        assert!(pixel[0] < 128);
        // Non-finite and non-positive gamma are ignored.
        let pixel = Image::solid(10, 10, [128, 128, 128])
            .gamma(f32::NAN)
            .pixel(0, 0);
        assert_eq!(pixel[0], 128);
        // Colorize shifts channels and saturates.
        let pixel = Image::solid(10, 10, [100, 100, 100])
            .colorize(50, -50, 0)
            .pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [150, 50, 100]);
        let pixel = Image::solid(10, 10, [250, 5, 100])
            .colorize(100, -100, 0)
            .pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], [255, 0, 100]);
    }

    #[test]
    fn non_finite_inputs_are_ignored_not_propagated() {
        let image = test_image().blur(f32::NAN);
        assert_eq!(image.dimensions(), (20, 10));
        // Blur 0 is a no-op, not a panic in the image crate.
        let image = test_image().blur(0.0);
        assert_eq!(image.dimensions(), (20, 10));
        assert_eq!(image.pixel(0, 0)[0], 255);
        let image = test_image().contrast(f32::NAN);
        assert_eq!(image.pixel(0, 0)[0], 255);
        let image = test_image().contrast(f32::INFINITY);
        assert_eq!(image.pixel(0, 0)[0], 255);
        // Extreme brightness clamps instead of wrapping.
        let image = Image::solid(10, 10, [200, 200, 200]).brightness(i32::MAX);
        assert_eq!(image.pixel(0, 0)[0], 255);
    }
}
