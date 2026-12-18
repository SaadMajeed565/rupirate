use crate::error::{CodesError, Result};

/// A color for a code's modules or background.
///
/// Colors are values, not strings: the only way in is a channel
/// triple or a validated hex string, and the only way out is a hex
/// string this type formats itself. A color from user input
/// therefore cannot inject markup into the SVG output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel, `255` for opaque.
    pub a: u8,
}

impl Color {
    /// Opaque black, the default module color.
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    /// Opaque white, the default background.
    pub const WHITE: Self = Self::rgb(255, 255, 255);

    /// An opaque color from its channels.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// A color from its channels, alpha included.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `#rgb`, `#rrggbb`, or `#rrggbbaa`, with or without
    /// the leading `#`.
    ///
    /// # Errors
    ///
    /// Fails on anything else, including named colors, `rgb()`
    /// functions, and strings carrying markup. The input is not
    /// echoed in the error.
    pub fn parse(text: &str) -> Result<Self> {
        let hex = text.trim().strip_prefix('#').unwrap_or(text.trim());
        let invalid = || CodesError::new("a color must be #rgb, #rrggbb, or #rrggbbaa");
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let pair = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).map_err(|_| invalid());
        match hex.len() {
            3 => {
                let nibble = |at: usize| {
                    let value = u8::from_str_radix(&hex[at..at + 1], 16).map_err(|_| invalid())?;
                    Ok::<u8, CodesError>(value * 17)
                };
                Ok(Self::rgb(nibble(0)?, nibble(1)?, nibble(2)?))
            }
            6 => Ok(Self::rgb(pair(0)?, pair(2)?, pair(4)?)),
            8 => Ok(Self::rgba(pair(0)?, pair(2)?, pair(4)?, pair(6)?)),
            _ => Err(invalid()),
        }
    }

    /// The `#rrggbb` form, with alpha appended when the color is
    /// not opaque. This is the only string form SVG output uses.
    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }

    /// Relative luminance in `0.0..=1.0`, for contrast checks
    /// between module and background colors.
    pub fn luminance(self) -> f64 {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_forms() {
        assert_eq!(Color::parse("#000").unwrap(), Color::BLACK);
        assert_eq!(Color::parse("ffffff").unwrap(), Color::WHITE);
        assert_eq!(
            Color::parse("#11223344").unwrap(),
            Color::rgba(0x11, 0x22, 0x33, 0x44)
        );
        assert_eq!(Color::rgb(0xab, 0xcd, 0xef).to_hex(), "#abcdef");
    }

    #[test]
    fn rejects_injection_shapes() {
        for bad in [
            "red",
            "rgb(0,0,0)",
            "#000\"/><script>alert(1)</script>",
            "#00",
            "#0000000",
            "",
            "url(javascript:alert(1))",
        ] {
            let error = Color::parse(bad).unwrap_err();
            assert!(!error.to_string().contains("script"), "{bad}");
        }
    }
}
