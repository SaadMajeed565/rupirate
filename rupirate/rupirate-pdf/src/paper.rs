//! Paper sizes and orientations, in millimetres.
//!
//! One paper vocabulary for both engines: the fifteen sizes the former
//! `rupirate-pdf` `Format` (eleven, including a distinct `Ledger`) and
//! `rupirate-dompdf` `PaperSize` (fourteen) knew between them.
//! Dimensions are the ISO / North-American standards: A4 is 210 × 297
//! mm, US Letter is 215.9 × 279.4 mm, Legal is 215.9 × 355.6 mm, A5 is
//! 148 × 210 mm, A3 is 297 × 420 mm. Landscape swaps width and height.
//!
//! `Ledger` is Tabloid rotated (431.8 × 279.4 mm), the `rupirate-pdf`
//! meaning. The former `rupirate-dompdf` treated the name `"ledger"`
//! as an alias of portrait Tabloid; that alias is gone, so migrating
//! dompdf users who asked for `"ledger"` now get the rotated page the
//! name describes.

/// A paper size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// Tabloid rotated: 431.8 × 279.4 mm.
    Ledger,
}

impl PaperSize {
    /// Every paper size, in declaration order.
    pub const ALL: [PaperSize; 15] = [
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
        PaperSize::Ledger,
    ];

    /// Parse a paper name, case-insensitively (`a4`, `Letter`,
    /// `us-letter`, `ledger`, ...). Both former crates' aliases are
    /// accepted. Unknown names return `None`.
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
            "tabloid" => Some(Self::Tabloid),
            "ledger" => Some(Self::Ledger),
            _ => None,
        }
    }

    /// The size's width and height in millimetres, portrait (for
    /// `Ledger`, its defining rotated dimensions).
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
            Self::Ledger => (431.8, 279.4),
        }
    }

    /// The size's canonical name, e.g. `A4` or `Letter`. Parsing is
    /// case-insensitive, so this round-trips through
    /// [`PaperSize::from_name`].
    pub fn name(self) -> &'static str {
        match self {
            Self::A0 => "A0",
            Self::A1 => "A1",
            Self::A2 => "A2",
            Self::A3 => "A3",
            Self::A4 => "A4",
            Self::A5 => "A5",
            Self::A6 => "A6",
            Self::B4 => "B4",
            Self::B5 => "B5",
            Self::Letter => "Letter",
            Self::Legal => "Legal",
            Self::Executive => "Executive",
            Self::Folio => "Folio",
            Self::Tabloid => "Tabloid",
            Self::Ledger => "Ledger",
        }
    }
}

/// A page orientation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl Orientation {
    /// Parse an orientation name, case-insensitively. Unknown names
    /// fall back to portrait.
    pub fn from_name(name: &str) -> Self {
        Self::try_from_name(name).unwrap_or(Self::Portrait)
    }

    /// Parse an orientation name, case-insensitively, or `None` for
    /// unknown names.
    pub fn try_from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "landscape" => Some(Self::Landscape),
            "portrait" => Some(Self::Portrait),
            _ => None,
        }
    }

    /// The orientation's canonical name: `portrait` or `landscape`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Portrait => "portrait",
            Self::Landscape => "landscape",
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
        // Ledger is Tabloid rotated, not an alias of it.
        assert_eq!(PaperSize::Ledger.dimensions_mm(), (431.8, 279.4));
    }

    #[test]
    fn paper_names_parse_case_insensitively() {
        assert_eq!(PaperSize::from_name("A4"), Some(PaperSize::A4));
        assert_eq!(PaperSize::from_name(" letter "), Some(PaperSize::Letter));
        assert_eq!(PaperSize::from_name("us-letter"), Some(PaperSize::Letter));
        assert_eq!(PaperSize::from_name("tabloid"), Some(PaperSize::Tabloid));
        assert_eq!(PaperSize::from_name("ledger"), Some(PaperSize::Ledger));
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
        for paper in PaperSize::ALL {
            assert_eq!(PaperSize::from_name(paper.name()), Some(paper));
        }
        assert_eq!(PaperSize::A4.name(), "A4");
        assert_eq!(PaperSize::Letter.name(), "Letter");
    }

    #[test]
    fn landscape_swaps_dimensions() {
        assert_eq!(Orientation::Landscape.apply(210.0, 297.0), (297.0, 210.0));
        assert_eq!(Orientation::Portrait.apply(210.0, 297.0), (210.0, 297.0));
        assert_eq!(Orientation::from_name("LANDSCAPE"), Orientation::Landscape);
        assert_eq!(Orientation::from_name("sideways"), Orientation::Portrait);
        assert_eq!(Orientation::try_from_name("sideways"), None);
    }
}
