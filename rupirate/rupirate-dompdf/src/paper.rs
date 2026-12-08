//! Paper sizes and orientations, in millimetres.
//!
//! Dimensions are the ISO / North-American standards: A4 is 210 × 297 mm,
//! US Letter is 215.9 × 279.4 mm, Legal is 215.9 × 355.6 mm, A5 is
//! 148 × 210 mm, A3 is 297 × 420 mm. Landscape swaps width and height.

/// A paper size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaperSize {
    A0,
    A1,
    A2,
    A3,
    A4,
    A5,
    A6,
    B4,
    B5,
    Letter,
    Legal,
    Executive,
    Folio,
    Tabloid,
}

impl PaperSize {
    /// Parse a paper name, case-insensitively (`a4`, `letter`, `legal`,
    /// `a5`, `a3`, ...). Unknown names return `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "a0" => Some(Self::A0),
            "a1" => Some(Self::A1),
            "a2" => Some(Self::A2),
            "a3" => Some(Self::A3),
            "a4" => Some(Self::A4),
            "a5" => Some(Self::A5),
            "a6" => Some(Self::A6),
            "b4" => Some(Self::B4),
            "b5" => Some(Self::B5),
            "letter" | "us-letter" => Some(Self::Letter),
            "legal" | "us-legal" => Some(Self::Legal),
            "executive" | "us-executive" => Some(Self::Executive),
            "folio" => Some(Self::Folio),
            "tabloid" | "ledger" => Some(Self::Tabloid),
            _ => None,
        }
    }

    /// The size's width and height in millimetres, portrait.
    pub fn dimensions_mm(self) -> (f32, f32) {
        match self {
            Self::A0 => (841.0, 1189.0),
            Self::A1 => (594.0, 841.0),
            Self::A2 => (420.0, 594.0),
            Self::A3 => (297.0, 420.0),
            Self::A4 => (210.0, 297.0),
            Self::A5 => (148.0, 210.0),
            Self::A6 => (105.0, 148.0),
            Self::B4 => (250.0, 353.0),
            Self::B5 => (176.0, 250.0),
            Self::Letter => (215.9, 279.4),
            Self::Legal => (215.9, 355.6),
            Self::Executive => (184.15, 266.7),
            Self::Folio => (210.0, 330.0),
            Self::Tabloid => (279.4, 431.8),
        }
    }

    /// The size's name, as the config accepts it.
    pub fn name(self) -> &'static str {
        match self {
            Self::A0 => "a0",
            Self::A1 => "a1",
            Self::A2 => "a2",
            Self::A3 => "a3",
            Self::A4 => "a4",
            Self::A5 => "a5",
            Self::A6 => "a6",
            Self::B4 => "b4",
            Self::B5 => "b5",
            Self::Letter => "letter",
            Self::Legal => "legal",
            Self::Executive => "executive",
            Self::Folio => "folio",
            Self::Tabloid => "tabloid",
        }
    }
}

/// A page orientation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl Orientation {
    /// Parse an orientation name, case-insensitively. Unknown names fall
    /// back to portrait.
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "landscape" => Self::Landscape,
            _ => Self::Portrait,
        }
    }

    /// Apply the orientation to portrait dimensions.
    pub fn apply(self, width_mm: f32, height_mm: f32) -> (f32, f32) {
        match self {
            Self::Portrait => (width_mm, height_mm),
            Self::Landscape => (height_mm, width_mm),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_dimensions_are_standard() {
        assert_eq!(PaperSize::A4.dimensions_mm(), (210.0, 297.0));
        assert_eq!(PaperSize::Letter.dimensions_mm(), (215.9, 279.4));
        assert_eq!(PaperSize::Legal.dimensions_mm(), (215.9, 355.6));
        assert_eq!(PaperSize::A5.dimensions_mm(), (148.0, 210.0));
        assert_eq!(PaperSize::A3.dimensions_mm(), (297.0, 420.0));
        assert_eq!(PaperSize::A0.dimensions_mm(), (841.0, 1189.0));
        assert_eq!(PaperSize::A1.dimensions_mm(), (594.0, 841.0));
        assert_eq!(PaperSize::A2.dimensions_mm(), (420.0, 594.0));
        assert_eq!(PaperSize::A6.dimensions_mm(), (105.0, 148.0));
        assert_eq!(PaperSize::B4.dimensions_mm(), (250.0, 353.0));
        assert_eq!(PaperSize::B5.dimensions_mm(), (176.0, 250.0));
        assert_eq!(PaperSize::Executive.dimensions_mm(), (184.15, 266.7));
        assert_eq!(PaperSize::Folio.dimensions_mm(), (210.0, 330.0));
        assert_eq!(PaperSize::Tabloid.dimensions_mm(), (279.4, 431.8));
    }

    #[test]
    fn paper_names_parse_case_insensitively() {
        assert_eq!(PaperSize::from_name("A4"), Some(PaperSize::A4));
        assert_eq!(PaperSize::from_name(" letter "), Some(PaperSize::Letter));
        assert_eq!(PaperSize::from_name("tabloid"), Some(PaperSize::Tabloid));
        assert_eq!(PaperSize::from_name("ledger"), Some(PaperSize::Tabloid));
        assert_eq!(
            PaperSize::from_name("EXECUTIVE"),
            Some(PaperSize::Executive)
        );
        assert_eq!(PaperSize::from_name("b5"), Some(PaperSize::B5));
        assert_eq!(PaperSize::from_name("a0"), Some(PaperSize::A0));
        assert_eq!(PaperSize::from_name("quarto"), None);
    }

    #[test]
    fn paper_names_round_trip() {
        for paper in [
            PaperSize::A0,
            PaperSize::A1,
            PaperSize::A2,
            PaperSize::A3,
            PaperSize::A4,
            PaperSize::A5,
            PaperSize::A6,
            PaperSize::B4,
            PaperSize::B5,
            PaperSize::Letter,
            PaperSize::Legal,
            PaperSize::Executive,
            PaperSize::Folio,
            PaperSize::Tabloid,
        ] {
            assert_eq!(PaperSize::from_name(paper.name()), Some(paper));
        }
    }

    #[test]
    fn landscape_swaps_dimensions() {
        assert_eq!(Orientation::Landscape.apply(210.0, 297.0), (297.0, 210.0));
        assert_eq!(Orientation::Portrait.apply(210.0, 297.0), (210.0, 297.0));
        assert_eq!(Orientation::from_name("LANDSCAPE"), Orientation::Landscape);
        assert_eq!(Orientation::from_name("sideways"), Orientation::Portrait);
    }
}
