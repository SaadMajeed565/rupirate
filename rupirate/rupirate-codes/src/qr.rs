use crate::color::Color;
use crate::error::{CodesError, Result};
use crate::png;
use crate::render;

/// The longest QR content this package accepts, in bytes. A
/// version-40 code at the lowest error correction holds 2,953
/// bytes; anything longer cannot be encoded at any setting, and
/// refusing it early keeps a hostile payload from reaching the
/// encoder at all.
pub const MAX_QR_BYTES: usize = 4096;

/// How much damage a QR code can take and still scan. Higher
/// levels make a denser code for the same content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ErrorCorrection {
    /// About 7% of the code can be damaged.
    Low,
    /// About 15%. The default.
    #[default]
    Medium,
    /// About 25%. Required for a logo overlay.
    Quartile,
    /// About 30%. Required for a logo overlay.
    High,
}

impl ErrorCorrection {
    fn to_crate(self) -> qrcode::EcLevel {
        match self {
            Self::Low => qrcode::EcLevel::L,
            Self::Medium => qrcode::EcLevel::M,
            Self::Quartile => qrcode::EcLevel::Q,
            Self::High => qrcode::EcLevel::H,
        }
    }

    /// Parses `l`, `m`, `q`, or `h` (any case), for query strings
    /// and config values.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "l" | "low" => Some(Self::Low),
            "m" | "medium" => Some(Self::Medium),
            "q" | "quartile" => Some(Self::Quartile),
            "h" | "high" => Some(Self::High),
            _ => None,
        }
    }
}

/// A logo image to overlay in the center of a QR code, as raw RGBA
/// pixels. Decoding a PNG or JPEG logo is the caller's job (the
/// medialibrary and image packages do it); this package composites
/// pixels it is given, after checking the buffer matches the
/// dimensions.
#[derive(Clone)]
pub struct LogoImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// The largest logo dimension accepted, in pixels.
pub const MAX_LOGO_SIZE: u32 = 1024;

impl std::fmt::Debug for LogoImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogoImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl LogoImage {
    /// A logo from an RGBA buffer of `width * height * 4` bytes.
    ///
    /// # Errors
    ///
    /// Fails when a dimension is zero or over [`MAX_LOGO_SIZE`], or
    /// the buffer length does not match the dimensions.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        if width == 0 || height == 0 || width > MAX_LOGO_SIZE || height > MAX_LOGO_SIZE {
            return Err(CodesError::new(format!(
                "a logo must be between 1 and {MAX_LOGO_SIZE} pixels in each dimension"
            )));
        }
        if rgba.len() != width as usize * height as usize * 4 {
            return Err(CodesError::new(
                "the logo pixel buffer does not match its dimensions",
            ));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }
}

/// A QR code builder: content, error correction, size, margin,
/// colors, and an optional center logo, rendered to SVG or PNG.
///
/// ```ignore
/// use rupirate::codes::QrCode;
///
/// let svg = QrCode::new("https://example.com").size(256).to_svg()?;
/// let png = QrCode::wifi("HomeNet", "correct horse", true).to_png()?;
/// ```
#[derive(Clone)]
pub struct QrCode {
    content: String,
    error_correction: ErrorCorrection,
    size: u32,
    margin: u32,
    foreground: Color,
    background: Option<Color>,
    logo: Option<LogoImage>,
}

impl std::fmt::Debug for QrCode {
    /// The content can be a Wi-Fi password, so Debug shows its
    /// length, never the content.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QrCode")
            .field("content", &format_args!("<{} bytes>", self.content.len()))
            .field("error_correction", &self.error_correction)
            .field("size", &self.size)
            .field("margin", &self.margin)
            .finish_non_exhaustive()
    }
}

impl QrCode {
    /// A QR code for arbitrary content: a URL, text, or a payload
    /// one of the constructors below builds.
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            error_correction: ErrorCorrection::default(),
            size: 256,
            margin: 4,
            foreground: Color::BLACK,
            background: Some(Color::WHITE),
            logo: None,
        }
    }

    /// A Wi-Fi join code. Phones offer to join the network when
    /// they scan it. The SSID and password are escaped for the
    /// `WIFI:` payload format, so a password containing `;` or `:`
    /// cannot break out of its field.
    pub fn wifi(ssid: &str, password: &str, wpa: bool) -> Self {
        let security = if password.is_empty() {
            "nopass"
        } else if wpa {
            "WPA"
        } else {
            "WEP"
        };
        Self::new(format!(
            "WIFI:T:{security};S:{};P:{};;",
            escape_wifi(ssid),
            escape_wifi(password)
        ))
    }

    /// The payload this code encodes, exactly as a scanner reads
    /// it. For the constructors below, this is the built payload.
    pub fn content(&self) -> &str {
        &self.content
    }

    /// A Wi-Fi join code for a hidden network, which does not
    /// broadcast its SSID.
    pub fn wifi_hidden(ssid: &str, password: &str, wpa: bool) -> Self {
        let security = if password.is_empty() {
            "nopass"
        } else if wpa {
            "WPA"
        } else {
            "WEP"
        };
        Self::new(format!(
            "WIFI:T:{security};S:{};P:{};H:true;;",
            escape_wifi(ssid),
            escape_wifi(password)
        ))
    }

    /// A contact card code (MECARD): scanning offers to save the
    /// contact. Empty fields are left out. Field separators in the
    /// values are escaped, so a name cannot smuggle a second field.
    pub fn contact(name: &str, phone: &str, email: &str) -> Self {
        let mut payload = format!("MECARD:N:{};", escape_wifi(name));
        if !phone.is_empty() {
            payload.push_str(&format!("TEL:{};", escape_wifi(phone)));
        }
        if !email.is_empty() {
            payload.push_str(&format!("EMAIL:{};", escape_wifi(email)));
        }
        payload.push(';');
        Self::new(payload)
    }

    /// An email code: scanning opens a compose window. The subject
    /// and body are percent-encoded into the `mailto:` URL.
    pub fn email(address: &str, subject: &str, body: &str) -> Self {
        let mut url = format!("mailto:{}", percent_encode(address, true));
        let mut separator = '?';
        if !subject.is_empty() {
            url.push_str(&format!(
                "{separator}subject={}",
                percent_encode(subject, false)
            ));
            separator = '&';
        }
        if !body.is_empty() {
            url.push_str(&format!("{separator}body={}", percent_encode(body, false)));
        }
        Self::new(url)
    }

    /// A phone code: scanning offers to call the number.
    pub fn phone(number: &str) -> Self {
        Self::new(format!("tel:{}", sanitize_phone(number)))
    }

    /// An SMS code: scanning opens a message to the number with
    /// the text filled in.
    pub fn sms(number: &str, message: &str) -> Self {
        Self::new(format!("SMSTO:{}:{}", sanitize_phone(number), message))
    }

    /// A location code for a latitude and longitude.
    ///
    /// # Errors
    ///
    /// Fails when the coordinates are outside their ranges or not
    /// finite.
    pub fn geo(latitude: f64, longitude: f64) -> Result<Self> {
        if !latitude.is_finite()
            || !longitude.is_finite()
            || !(-90.0..=90.0).contains(&latitude)
            || !(-180.0..=180.0).contains(&longitude)
        {
            return Err(CodesError::new(
                "latitude must be -90..=90 and longitude -180..=180",
            ));
        }
        Ok(Self::new(format!("geo:{latitude},{longitude}")))
    }

    /// Sets the error correction level.
    pub fn error_correction(mut self, level: ErrorCorrection) -> Self {
        self.error_correction = level;
        self
    }

    /// Sets the target size in pixels. Modules scale by a whole
    /// number of pixels, so the output is the largest whole-module
    /// size that fits the target. SVG carries the target as its
    /// width and height and scales freely from there.
    pub fn size(mut self, size: u32) -> Self {
        self.size = size;
        self
    }

    /// Sets the quiet-zone margin, in modules. Scanners need a
    /// quiet zone; the default is 4, and `0` is allowed for codes
    /// placed on a surface that already provides one.
    pub fn margin(mut self, margin: u32) -> Self {
        self.margin = margin;
        self
    }

    /// Sets the module and background colors.
    pub fn colors(mut self, foreground: Color, background: Color) -> Self {
        self.foreground = foreground;
        self.background = Some(background);
        self
    }

    /// Sets the module color on a transparent background.
    pub fn transparent(mut self, foreground: Color) -> Self {
        self.foreground = foreground;
        self.background = None;
        self
    }

    /// Overlays a logo in the center of the code, covering about a
    /// fifth of its width. The error correction must be
    /// [`ErrorCorrection::Quartile`] or [`ErrorCorrection::High`]:
    /// the logo destroys the modules under it, and only those
    /// levels carry enough redundancy to scan anyway.
    pub fn logo(mut self, logo: LogoImage) -> Self {
        self.logo = Some(logo);
        self
    }

    /// The module grid, `true` for a dark module, without margin.
    /// For rendering the code somewhere this package does not, such
    /// as a terminal or a PDF.
    ///
    /// # Errors
    ///
    /// Fails when the content is empty, over [`MAX_QR_BYTES`], or
    /// too long for the error correction level.
    pub fn modules(&self) -> Result<Vec<Vec<bool>>> {
        if self.content.is_empty() {
            return Err(CodesError::new("QR content must not be empty"));
        }
        if self.content.len() > MAX_QR_BYTES {
            return Err(CodesError::new(format!(
                "QR content must be at most {MAX_QR_BYTES} bytes"
            )));
        }
        let code = qrcode::QrCode::with_error_correction_level(
            self.content.as_bytes(),
            self.error_correction.to_crate(),
        )
        .map_err(|_| {
            CodesError::new("the content is too long for a QR code at this error correction level")
        })?;
        let width = code.width();
        let colors = code.to_colors();
        let mut modules = Vec::with_capacity(width);
        for y in 0..width {
            let mut row = Vec::with_capacity(width);
            for x in 0..width {
                row.push(colors[y * width + x] == qrcode::Color::Dark);
            }
            modules.push(row);
        }
        Ok(modules)
    }

    fn validate(&self) -> Result<Vec<Vec<bool>>> {
        render::check_size(self.size, "size")?;
        render::check_margin(self.margin)?;
        render::check_contrast(self.foreground, self.background)?;
        if self.logo.is_some()
            && !matches!(
                self.error_correction,
                ErrorCorrection::Quartile | ErrorCorrection::High
            )
        {
            return Err(CodesError::new(
                "a logo overlay needs Quartile or High error correction",
            ));
        }
        self.modules()
    }

    /// Renders the code as an SVG document. A logo is embedded as
    /// a PNG data URI over a cleared center square.
    ///
    /// # Errors
    ///
    /// Fails on the same conditions as [`QrCode::modules`], and
    /// when the size, margin, or colors are out of range.
    pub fn to_svg(&self) -> Result<String> {
        let modules = self.validate()?;
        let logo_svg = self.logo.as_ref().map(|logo| {
            let total = modules.len() as f64 + f64::from(self.margin * 2);
            let box_size = total * 0.22;
            let at = (total - box_size) / 2.0;
            let png = png::encode_rgba(logo.width, logo.height, &logo.rgba);
            format!(
                "<rect x=\"{at:.2}\" y=\"{at:.2}\" width=\"{box_size:.2}\" height=\"{box_size:.2}\" fill=\"{}\"/><image x=\"{at:.2}\" y=\"{at:.2}\" width=\"{box_size:.2}\" height=\"{box_size:.2}\" preserveAspectRatio=\"xMidYMid meet\" href=\"data:image/png;base64,{}\"/>",
                self.background.unwrap_or(Color::WHITE).to_hex(),
                png::base64(&png)
            )
        });
        Ok(render::grid_svg(
            &modules,
            self.size,
            self.margin,
            self.foreground,
            self.background,
            logo_svg.as_deref(),
        ))
    }

    /// Renders the code as PNG bytes, with the logo composited
    /// over a cleared center square when one is set.
    ///
    /// # Errors
    ///
    /// Fails on the same conditions as [`QrCode::to_svg`].
    pub fn to_png(&self) -> Result<Vec<u8>> {
        let modules = self.validate()?;
        let (dimension, mut pixels) = render::grid_png(
            &modules,
            self.size,
            self.margin,
            self.foreground,
            self.background,
        );
        if let Some(logo) = &self.logo {
            composite_logo(&mut pixels, dimension, logo, self.background);
        }
        Ok(render::encode_png(dimension, dimension, &pixels))
    }
}

/// Draws the logo into the center of an RGBA buffer, clearing the
/// square under it first so modules do not show through a
/// transparent logo.
fn composite_logo(pixels: &mut [u8], dimension: u32, logo: &LogoImage, background: Option<Color>) {
    let box_size = (dimension as f64 * 0.22) as u32;
    let at = (dimension - box_size) / 2;
    let clear = background.unwrap_or(Color::WHITE);
    for y in at..at + box_size {
        for x in at..at + box_size {
            let offset = (y as usize * dimension as usize + x as usize) * 4;
            pixels[offset..offset + 4].copy_from_slice(&[clear.r, clear.g, clear.b, 255]);
        }
    }
    // Fit the logo inside the box, keeping its aspect ratio, with
    // nearest-neighbor sampling.
    let scale = (f64::from(box_size) / f64::from(logo.width))
        .min(f64::from(box_size) / f64::from(logo.height));
    let drawn_width = ((f64::from(logo.width) * scale) as u32).max(1);
    let drawn_height = ((f64::from(logo.height) * scale) as u32).max(1);
    let origin_x = at + (box_size - drawn_width) / 2;
    let origin_y = at + (box_size - drawn_height) / 2;
    for y in 0..drawn_height {
        for x in 0..drawn_width {
            let source_x = x * logo.width / drawn_width;
            let source_y = y * logo.height / drawn_height;
            let source = (source_y as usize * logo.width as usize + source_x as usize) * 4;
            let alpha = u32::from(logo.rgba[source + 3]);
            if alpha == 0 {
                continue;
            }
            let offset =
                ((origin_y + y) as usize * dimension as usize + (origin_x + x) as usize) * 4;
            for channel in 0..3 {
                let over = u32::from(logo.rgba[source + channel]);
                let under = u32::from(pixels[offset + channel]);
                pixels[offset + channel] = ((over * alpha + under * (255 - alpha)) / 255) as u8;
            }
            pixels[offset + 3] = 255;
        }
    }
}

/// Escapes a `WIFI:` payload field: `\`, `;`, `,`, `:`, and `"`
/// are backslash-escaped, per the de facto payload format.
fn escape_wifi(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    for ch in field.chars() {
        // Control characters (newlines above all) cannot be
        // escaped in a WIFI:/MECARD: field and would smuggle a
        // second payload line into scanners that split on them.
        if ch.is_control() {
            continue;
        }
        if matches!(ch, '\\' | ';' | ',' | ':' | '"') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Keeps only the characters a phone number may carry in a `tel:`
/// or `SMSTO:` payload, so a number cannot smuggle a second field.
fn sanitize_phone(number: &str) -> String {
    // No `*` or `#`: `*#06#` and friends are USSD/MMI service
    // codes, not phone numbers, and a scanned code must not offer
    // to dial one.
    number
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | '(' | ')'))
        .collect()
}

/// Percent-encodes a URL component. `keep_at` leaves `@` alone for
/// the address part of a `mailto:` URL.
fn percent_encode(text: &str, keep_at: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~')
            || (keep_at && byte == b'@');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_svg_and_png() {
        let code = QrCode::new("https://example.com");
        let svg = code.to_svg().unwrap();
        assert!(svg.starts_with("<svg"), "{svg}");
        let total = code.modules().unwrap().len() + 8;
        assert!(
            svg.contains(&format!("viewBox=\"0 0 {total} {total}\"")),
            "modules + margin: {svg}"
        );
        let png = code.to_png().unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn payload_constructors_escape_fields() {
        let wifi = QrCode::wifi("Home;Net", "p:a\\s\"s", true);
        assert_eq!(wifi.content, "WIFI:T:WPA;S:Home\\;Net;P:p\\:a\\\\s\\\"s;;");
        let email = QrCode::email("ada@example.com", "Hi there & you", "line1\nline2");
        assert_eq!(
            email.content,
            "mailto:ada@example.com?subject=Hi%20there%20%26%20you&body=line1%0Aline2"
        );
        assert_eq!(
            QrCode::phone("+1 (555) 010-2030;rm").content,
            "tel:+1(555)010-2030"
        );
        assert_eq!(
            QrCode::wifi_hidden("HomeNet", "pw", true).content(),
            "WIFI:T:WPA;S:HomeNet;P:pw;H:true;;"
        );
        assert_eq!(
            QrCode::contact("Ada; Lovelace", "+15550102030", "ada@example.com").content(),
            "MECARD:N:Ada\\; Lovelace;TEL:+15550102030;EMAIL:ada@example.com;;"
        );
        assert!(!format!("{:?}", QrCode::wifi("HomeNet", "secret-pw", true)).contains("secret-pw"));
        assert_eq!(
            QrCode::wifi("Home\nNet", "p\rw", true).content(),
            "WIFI:T:WPA;S:HomeNet;P:pw;;"
        );
        assert!(!QrCode::contact("Ada\nTEL:123", "", "")
            .content()
            .contains('\n'));
        assert_eq!(QrCode::phone("*#06#").content(), "tel:06");
        assert_eq!(QrCode::sms("*#06#", "hi").content(), "SMSTO:06:hi");
        assert!(QrCode::geo(91.0, 0.0).is_err());
        assert!(QrCode::geo(f64::NAN, 0.0).is_err());
    }

    #[test]
    fn hostile_inputs_are_refused() {
        assert!(QrCode::new("").to_svg().is_err());
        assert!(QrCode::new("x".repeat(MAX_QR_BYTES + 1)).to_svg().is_err());
        // Fits the byte cap but not a version-40 code at High.
        assert!(QrCode::new("x".repeat(2000))
            .error_correction(ErrorCorrection::High)
            .to_svg()
            .is_err());
        assert!(QrCode::new("hi").size(8).to_svg().is_err());
        assert!(QrCode::new("hi").size(MAX_SIZE_TEST + 1).to_svg().is_err());
        assert!(QrCode::new("hi").margin(10_000).to_svg().is_err());
        assert!(QrCode::new("hi")
            .colors(Color::WHITE, Color::WHITE)
            .to_svg()
            .is_err());
    }

    const MAX_SIZE_TEST: u32 = crate::render::MAX_SIZE;

    #[test]
    fn logo_needs_high_error_correction() {
        let logo = LogoImage::new(2, 2, [255, 0, 0, 255].repeat(4)).unwrap();
        assert!(QrCode::new("https://example.com")
            .logo(logo.clone())
            .to_png()
            .is_err());
        let png = QrCode::new("https://example.com")
            .error_correction(ErrorCorrection::High)
            .logo(logo)
            .to_png()
            .unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(LogoImage::new(2, 2, vec![0; 3]).is_err());
        assert!(LogoImage::new(0, 2, vec![]).is_err());
    }
}
