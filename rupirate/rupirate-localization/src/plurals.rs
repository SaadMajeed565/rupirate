//! Plural categories: which form of a message a count takes, per
//! language. Rules follow the CLDR plural rules for the languages
//! listed; anything else uses the common one/other rule.

use crate::locale::Locale;

/// A CLDR plural category. A message may carry a form per
/// category; `Other` is the required catch-all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluralCategory {
    /// Exactly zero, in languages that single it out (Arabic).
    Zero,
    /// The singular-like form.
    One,
    /// Exactly two, in languages that single it out (Arabic).
    Two,
    /// The few form (Slavic languages, Arabic).
    Few,
    /// The many form (Slavic languages, Arabic).
    Many,
    /// Everything else. Every plural message needs this form.
    Other,
}

impl PluralCategory {
    /// The stored name, such as `few`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }
}

/// Plural rules, grouped by language family. Stateless: call
/// [`Plurals::category`] with a locale and a count.
pub struct Plurals;

impl Plurals {
    /// The category `count` falls in for `locale`. Negative counts
    /// follow the same rule as their absolute value, as CLDR
    /// specifies.
    pub fn category(locale: &Locale, count: i64) -> PluralCategory {
        use PluralCategory::{Few, Many, One, Other, Two, Zero};
        let n = count.unsigned_abs();
        match locale.language() {
            // No plural distinction.
            "ja" | "zh" | "ko" | "th" | "vi" | "id" | "ms" | "lo" | "km" | "my" => Other,
            // One covers zero and one.
            "fr" | "pt" | "am" | "bh" | "fil" | "tl" | "gu" | "hi" | "hy" | "kn" | "mr" | "fa"
            | "zu" => {
                if n <= 1 {
                    One
                } else {
                    Other
                }
            }
            // Arabic: the full six categories.
            "ar" => match n {
                0 => Zero,
                1 => One,
                2 => Two,
                _ if (3..=10).contains(&(n % 100)) => Few,
                _ if (11..=99).contains(&(n % 100)) => Many,
                _ => Other,
            },
            // East Slavic and close relatives: one/few/many.
            "ru" | "uk" | "be" | "hr" | "sr" | "bs" => {
                let (mod10, mod100) = (n % 10, n % 100);
                if mod10 == 1 && mod100 != 11 {
                    One
                } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                    Few
                } else {
                    Many
                }
            }
            // Polish.
            "pl" => {
                let (mod10, mod100) = (n % 10, n % 100);
                if n == 1 {
                    One
                } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
                    Few
                } else {
                    Many
                }
            }
            // Czech and Slovak.
            "cs" | "sk" => match n {
                1 => One,
                2..=4 => Few,
                _ => Other,
            },
            // Irish.
            "ga" => match n {
                1 => One,
                2 => Two,
                3..=6 => Few,
                7..=10 => Many,
                _ => Other,
            },
            // Slovenian.
            "sl" => {
                let mod100 = n % 100;
                if mod100 == 1 {
                    One
                } else if mod100 == 2 {
                    Two
                } else if (3..=4).contains(&mod100) {
                    Few
                } else {
                    Other
                }
            }
            // The common rule: one is singular, the rest other.
            // Covers en, de, es, it, nl, sv, da, no, fi, el, tr,
            // he, and every language not listed above.
            _ => {
                if n == 1 {
                    One
                } else {
                    Other
                }
            }
        }
    }
}
