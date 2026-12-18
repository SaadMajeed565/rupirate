use barcoders::sym::codabar::Codabar;
use barcoders::sym::code128::Code128;
use barcoders::sym::code39::Code39;
use barcoders::sym::ean13::EAN13;
use barcoders::sym::ean8::EAN8;
use barcoders::sym::tf::TF;

use crate::color::Color;
use crate::error::{CodesError, Result};
use crate::render;

/// The longest barcode content this package accepts, in characters.
/// Real symbologies cap far below this; the bound keeps a hostile
/// payload from producing an unbounded bar pattern.
pub const MAX_BARCODE_CHARS: usize = 256;

/// A 1D barcode symbology.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbology {
    /// Code 128, subsets B and C chosen by content. The general
    /// purpose choice for ASCII text and numbers.
    Code128,
    /// Code 39: uppercase letters, digits, and `- . $ / + %` and
    /// space. Lowercase input is uppercased.
    Code39,
    /// EAN-13 retail barcode. Accepts 12 digits (the check digit
    /// is appended) or 13 (the check digit is verified).
    Ean13,
    /// EAN-8 retail barcode. Accepts 7 or 8 digits, as EAN-13.
    Ean8,
    /// UPC-A retail barcode. Accepts 11 or 12 digits, as EAN-13.
    UpcA,
    /// Interleaved 2 of 5, digits only. An odd digit count is
    /// padded with a leading zero.
    Itf,
    /// Codabar: digits and `- $ : / . +`, wrapped in start and
    /// stop letters `A` to `D`, which the content must carry.
    Codabar,
}

impl Symbology {
    /// The symbology's name, as query strings and config values
    /// spell it: `code128`, `code39`, `ean13`, `ean8`, `upca`,
    /// `itf`, `codabar`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Code128 => "code128",
            Self::Code39 => "code39",
            Self::Ean13 => "ean13",
            Self::Ean8 => "ean8",
            Self::UpcA => "upca",
            Self::Itf => "itf",
            Self::Codabar => "codabar",
        }
    }

    /// Parses a symbology name, accepting the common spellings:
    /// `ean-13`, `upc-a`, `code-128`, and so on.
    pub fn parse(text: &str) -> Option<Self> {
        match text
            .trim()
            .to_ascii_lowercase()
            .replace(['-', '_', ' '], "")
            .as_str()
        {
            "code128" | "c128" => Some(Self::Code128),
            "code39" | "c39" => Some(Self::Code39),
            "ean13" => Some(Self::Ean13),
            "ean8" => Some(Self::Ean8),
            "upca" | "upc" => Some(Self::UpcA),
            "itf" | "interleaved2of5" | "i2of5" => Some(Self::Itf),
            "codabar" => Some(Self::Codabar),
            _ => None,
        }
    }
}

/// A 1D barcode builder: symbology, content, size, margin, colors,
/// and optional human-readable text, rendered to SVG or PNG.
///
/// ```ignore
/// use rupirate::codes::{Barcode, Symbology};
///
/// let svg = Barcode::new(Symbology::Ean13, "590123412345").to_svg()?;
/// let png = Barcode::code128("ORDER-1042").width(320).to_png()?;
/// ```
#[derive(Clone)]
pub struct Barcode {
    symbology: Symbology,
    content: String,
    width: u32,
    height: u32,
    margin: u32,
    foreground: Color,
    background: Option<Color>,
    show_text: bool,
    checksum: bool,
}

impl std::fmt::Debug for Barcode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Barcode")
            .field("symbology", &self.symbology)
            .field("content", &format_args!("<{} bytes>", self.content.len()))
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Barcode {
    /// A barcode of the given symbology.
    pub fn new(symbology: Symbology, content: impl Into<String>) -> Self {
        Self {
            symbology,
            content: content.into(),
            width: 300,
            height: 80,
            margin: 10,
            foreground: Color::BLACK,
            background: Some(Color::WHITE),
            show_text: true,
            checksum: false,
        }
    }

    /// A Code 128 barcode.
    pub fn code128(content: impl Into<String>) -> Self {
        Self::new(Symbology::Code128, content)
    }

    /// An EAN-13 barcode from 12 or 13 digits.
    pub fn ean13(content: impl Into<String>) -> Self {
        Self::new(Symbology::Ean13, content)
    }

    /// The content as given, before normalization. See
    /// [`Barcode::encoded_content`] for the encoded form.
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Sets the target width in pixels. Bar units scale by a whole
    /// number of pixels, so the output is the largest whole-unit
    /// width that fits.
    pub fn width(mut self, width: u32) -> Self {
        self.width = width;
        self
    }

    /// Sets the bar height in pixels.
    pub fn height(mut self, height: u32) -> Self {
        self.height = height;
        self
    }

    /// Sets the quiet-zone margin, in bar units.
    pub fn margin(mut self, margin: u32) -> Self {
        self.margin = margin;
        self
    }

    /// Sets the bar and background colors.
    pub fn colors(mut self, foreground: Color, background: Color) -> Self {
        self.foreground = foreground;
        self.background = Some(background);
        self
    }

    /// Sets the bar color on a transparent background.
    pub fn transparent(mut self, foreground: Color) -> Self {
        self.foreground = foreground;
        self.background = None;
        self
    }

    /// Shows or hides the human-readable text under the bars. The
    /// text renders in SVG; PNG output is bars only, so print the
    /// content beside a PNG yourself when a person must read it.
    pub fn show_text(mut self, show: bool) -> Self {
        self.show_text = show;
        self
    }

    /// Appends the symbology's check character where it is
    /// optional: Code 39's modulo-43 character. The retail
    /// symbologies always carry their check digit.
    pub fn checksum(mut self, checksum: bool) -> Self {
        self.checksum = checksum;
        self
    }

    /// The content as encoded, after normalization: the check
    /// digit appended for retail symbologies, uppercase for
    /// Code 39, the leading zero for odd-length ITF. This is also
    /// the human-readable text.
    ///
    /// # Errors
    ///
    /// Fails when the content breaks the symbology's rules: wrong
    /// length, a character the symbology cannot encode, or a
    /// check digit that does not match.
    pub fn encoded_content(&self) -> Result<String> {
        if self.content.is_empty() || self.content.chars().count() > MAX_BARCODE_CHARS {
            return Err(CodesError::new(format!(
                "barcode content must be 1 to {MAX_BARCODE_CHARS} characters"
            )));
        }
        match self.symbology {
            Symbology::Code128 => {
                if !self.content.bytes().all(|b| (32..=126).contains(&b)) {
                    return Err(CodesError::new("Code 128 content must be printable ASCII"));
                }
                Ok(self.content.clone())
            }
            Symbology::Code39 => {
                let upper = self.content.to_ascii_uppercase();
                const ALLOWED: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%";
                if !upper.chars().all(|c| ALLOWED.contains(c)) {
                    return Err(CodesError::new(
                        "Code 39 content must be uppercase letters, digits, or - . $ / + % and space",
                    ));
                }
                if self.checksum {
                    Ok(format!("{upper}{}", code39_check_char(&upper)))
                } else {
                    Ok(upper)
                }
            }
            Symbology::Ean13 => retail(&self.content, 12, "EAN-13"),
            Symbology::Ean8 => retail(&self.content, 7, "EAN-8"),
            Symbology::UpcA => retail(&self.content, 11, "UPC-A"),
            Symbology::Itf => {
                if !self.content.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(CodesError::new("ITF content must be digits"));
                }
                if self.content.len() % 2 == 1 {
                    Ok(format!("0{}", self.content))
                } else {
                    Ok(self.content.clone())
                }
            }
            Symbology::Codabar => {
                let chars: Vec<char> = self.content.chars().collect();
                let guard = |c: char| matches!(c.to_ascii_uppercase(), 'A' | 'B' | 'C' | 'D');
                if chars.len() < 3 || !guard(chars[0]) || !guard(chars[chars.len() - 1]) {
                    return Err(CodesError::new(
                        "Codabar content must start and end with a guard letter A to D",
                    ));
                }
                const ALLOWED: &str = "0123456789-$:/.+";
                if !chars[1..chars.len() - 1]
                    .iter()
                    .all(|c| ALLOWED.contains(*c))
                {
                    return Err(CodesError::new(
                        "Codabar content must be digits or - $ : / . + between the guards",
                    ));
                }
                Ok(self.content.to_ascii_uppercase())
            }
        }
    }

    /// The bar pattern, `true` for a bar, without quiet zones.
    ///
    /// # Errors
    ///
    /// Fails on the same conditions as [`Barcode::encoded_content`].
    pub fn bars(&self) -> Result<Vec<bool>> {
        let content = self.encoded_content()?;
        let encoded = match self.symbology {
            Symbology::Code128 => {
                // Subset C packs digit pairs; subset B covers the
                // rest of printable ASCII. The encoder wants the
                // start character as the first code point.
                let data = if content.len() >= 4
                    && content.len() % 2 == 0
                    && content.bytes().all(|b| b.is_ascii_digit())
                {
                    format!("\u{0106}{content}")
                } else {
                    format!("\u{0181}{content}")
                };
                Code128::new(&data).map(|code| code.encode())
            }
            Symbology::Code39 => Code39::new(&content).map(|code| code.encode()),
            Symbology::Ean13 => EAN13::new(&content).map(|code| code.encode()),
            Symbology::Ean8 => EAN8::new(&content).map(|code| code.encode()),
            // UPC-A is EAN-13 with a leading zero; the bar pattern
            // is identical, only the printed number differs.
            Symbology::UpcA => EAN13::new(format!("0{content}")).map(|code| code.encode()),
            Symbology::Itf => TF::interleaved(&content).map(|code| code.encode()),
            Symbology::Codabar => Codabar::new(&content).map(|code| code.encode()),
        };
        let units = encoded.map_err(|_| {
            CodesError::new(format!(
                "the content cannot be encoded as {}",
                self.symbology.name()
            ))
        })?;
        if units.is_empty() || units.len() > 8192 {
            return Err(CodesError::new("the encoded barcode is out of range"));
        }
        Ok(units.into_iter().map(|unit| unit != 0).collect())
    }

    fn validate(&self) -> Result<Vec<bool>> {
        render::check_size(self.width, "width")?;
        render::check_size(self.height, "height")?;
        render::check_margin(self.margin)?;
        render::check_contrast(self.foreground, self.background)?;
        self.bars()
    }

    /// Renders the barcode as an SVG document, with the
    /// human-readable text under the bars unless hidden.
    ///
    /// # Errors
    ///
    /// Fails on the same conditions as [`Barcode::bars`], and when
    /// the size, margin, or colors are out of range.
    pub fn to_svg(&self) -> Result<String> {
        let bars = self.validate()?;
        let text = if self.show_text {
            Some(self.encoded_content()?)
        } else {
            None
        };
        Ok(render::bars_svg(
            &bars,
            self.width,
            self.height,
            self.margin,
            self.foreground,
            self.background,
            text.as_deref(),
        ))
    }

    /// Renders the barcode as PNG bytes, bars only.
    ///
    /// # Errors
    ///
    /// Fails on the same conditions as [`Barcode::to_svg`].
    pub fn to_png(&self) -> Result<Vec<u8>> {
        let bars = self.validate()?;
        let (width, height, pixels) = render::bars_png(
            &bars,
            self.width,
            self.height,
            self.margin,
            self.foreground,
            self.background,
        );
        Ok(render::encode_png(width, height, &pixels))
    }
}

/// Retail symbologies: `digits` data digits plus a modulo-10 check
/// digit. Accepts the data alone (check appended) or with the
/// check digit (verified).
fn retail(content: &str, digits: usize, label: &str) -> Result<String> {
    if !content.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CodesError::new(format!("{label} content must be digits")));
    }
    match content.len() {
        len if len == digits => Ok(format!("{content}{}", check_digit(content))),
        len if len == digits + 1 => {
            let (data, check) = content.split_at(digits);
            if check_digit(data).to_string() == check {
                Ok(content.to_owned())
            } else {
                Err(CodesError::new(format!(
                    "the {label} check digit does not match"
                )))
            }
        }
        _ => Err(CodesError::new(format!(
            "{label} content must be {digits} digits, or {} with the check digit",
            digits + 1
        ))),
    }
}

/// The GS1 modulo-10 check digit: digits weighted 3,1,3,1 from the
/// right, summed, rounded up to the next multiple of ten.
fn check_digit(data: &str) -> u32 {
    let sum: u32 = data
        .bytes()
        .rev()
        .enumerate()
        .map(|(index, byte)| {
            let digit = u32::from(byte - b'0');
            if index % 2 == 0 {
                digit * 3
            } else {
                digit
            }
        })
        .sum();
    (10 - sum % 10) % 10
}

/// Code 39's modulo-43 check character.
fn code39_check_char(content: &str) -> char {
    const VALUES: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%";
    let sum: usize = content.chars().map(|c| VALUES.find(c).unwrap_or(0)).sum();
    VALUES.as_bytes()[sum % 43] as char
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_check_digits() {
        // The standard EAN-13 example: 590123412345 + check 7.
        assert_eq!(
            Barcode::ean13("590123412345").encoded_content().unwrap(),
            "5901234123457"
        );
        assert_eq!(
            Barcode::ean13("5901234123457").encoded_content().unwrap(),
            "5901234123457"
        );
        assert!(Barcode::ean13("5901234123450").encoded_content().is_err());
        assert_eq!(
            Barcode::new(Symbology::UpcA, "03600029145")
                .encoded_content()
                .unwrap(),
            "036000291452"
        );
        assert_eq!(
            Barcode::new(Symbology::Ean8, "9638507")
                .encoded_content()
                .unwrap(),
            "96385074"
        );
    }

    #[test]
    fn every_symbology_renders() {
        for (symbology, content) in [
            (Symbology::Code128, "ORDER-1042"),
            (Symbology::Code128, "12345678"),
            (Symbology::Code39, "CODE39"),
            (Symbology::Ean13, "5901234123457"),
            (Symbology::Ean8, "96385074"),
            (Symbology::UpcA, "036000291452"),
            (Symbology::Itf, "123456"),
            (Symbology::Codabar, "A12345B"),
        ] {
            let barcode = Barcode::new(symbology, content);
            assert!(!barcode.bars().unwrap().is_empty(), "{symbology:?}");
            assert!(barcode.to_svg().unwrap().starts_with("<svg"));
            assert_eq!(&barcode.to_png().unwrap()[..8], b"\x89PNG\r\n\x1a\n");
        }
    }

    #[test]
    fn hostile_content_is_refused() {
        assert!(Barcode::code128("").to_svg().is_err());
        assert!(Barcode::code128("x".repeat(MAX_BARCODE_CHARS + 1))
            .to_svg()
            .is_err());
        assert!(Barcode::code128("bad\u{0007}bell").to_svg().is_err());
        assert!(Barcode::ean13("59012341234a").to_svg().is_err());
        assert!(Barcode::new(Symbology::Code39, "bad*char")
            .to_svg()
            .is_err());
        assert!(Barcode::new(Symbology::Codabar, "12345").to_svg().is_err());
        assert!(Barcode::new(Symbology::Itf, "12a4").to_svg().is_err());
        // SVG text is escaped even though validation already
        // restricts the charset.
        let svg = Barcode::code128("<script>").to_svg().unwrap();
        assert!(!svg.contains("<script>"), "{svg}");
        assert!(svg.contains("&lt;script&gt;"), "{svg}");
    }

    #[test]
    fn code39_checksum_and_itf_padding() {
        // CODE39 modulo-43 check character is W (the standard
        // worked example).
        assert_eq!(
            Barcode::new(Symbology::Code39, "CODE39")
                .checksum(true)
                .encoded_content()
                .unwrap(),
            "CODE39W"
        );
        assert_eq!(
            Barcode::new(Symbology::Itf, "12345")
                .encoded_content()
                .unwrap(),
            "012345"
        );
        assert_eq!(
            Barcode::new(Symbology::Code39, "lower")
                .encoded_content()
                .unwrap(),
            "LOWER"
        );
    }
}
