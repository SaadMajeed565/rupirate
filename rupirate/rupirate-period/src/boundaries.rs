//! Whether a [`crate::Period`]'s endpoints are included in it.
//!
//! Mirrors the boundary options of Spatie's `spatie/period` package.
//! The default for [`crate::Period::new`] is [`Boundaries::ExcludeEnd`],
//! the usual half-open calendar interval `[start, end)`.

/// Endpoint inclusion of a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Boundaries {
    /// Both endpoints are included: `[start, end]`.
    ExcludeNone,
    /// The start is excluded, the end is included: `(start, end]`.
    ExcludeStart,
    /// The start is included, the end is excluded: `[start, end)`.
    ExcludeEnd,
    /// Both endpoints are excluded: `(start, end)`.
    ExcludeAll,
}

impl Boundaries {
    /// `true` when the start instant is part of the period.
    pub fn start_included(&self) -> bool {
        matches!(self, Boundaries::ExcludeNone | Boundaries::ExcludeEnd)
    }

    /// `true` when the end instant is part of the period.
    pub fn end_included(&self) -> bool {
        matches!(self, Boundaries::ExcludeNone | Boundaries::ExcludeStart)
    }

    /// `true` when the start instant is not part of the period.
    pub fn start_excluded(&self) -> bool {
        !self.start_included()
    }

    /// `true` when the end instant is not part of the period.
    pub fn end_excluded(&self) -> bool {
        !self.end_included()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inclusion_flags_match_each_variant() {
        assert!(Boundaries::ExcludeNone.start_included());
        assert!(Boundaries::ExcludeNone.end_included());
        assert!(!Boundaries::ExcludeStart.start_included());
        assert!(Boundaries::ExcludeStart.end_included());
        assert!(Boundaries::ExcludeEnd.start_included());
        assert!(!Boundaries::ExcludeEnd.end_included());
        assert!(!Boundaries::ExcludeAll.start_included());
        assert!(!Boundaries::ExcludeAll.end_included());
    }
}
