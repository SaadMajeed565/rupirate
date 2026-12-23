//! Currencies: the ISO 4217 code, its subunit exponent, and symbol.
//!
//! The exponent is the whole point. USD holds 2 fractional digits,
//! JPY holds 0, KWD holds 3, and every parse, format, and exchange
//! conversion in this package reads it from here instead of assuming
//! cents.

use crate::error::MoneyError;

/// A currency: an ISO 4217 code such as `USD`, the number of
/// fractional digits in one major unit, and a display symbol.
///
/// Build one with [`Currency::from_code`] for the built-in table, or
/// [`Currency::custom`] for a code the table does not carry. Two
/// currencies are equal only when code and exponent both match, so a
/// custom `USD` with the wrong exponent can never silently combine
/// with real dollars.
#[derive(Debug, Clone)]
pub struct Currency {
    code: String,
    exponent: u32,
    symbol: String,
}

// Equality and hashing are by code + exponent only, as documented
// above: the symbol is display data, so a custom USD with a
// different symbol is still the same currency.
impl PartialEq for Currency {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code && self.exponent == other.exponent
    }
}
impl Eq for Currency {}
impl std::hash::Hash for Currency {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.code.hash(state);
        self.exponent.hash(state);
    }
}

/// The largest subunit exponent this package accepts. ISO 4217 tops
/// out at 3; 6 leaves room for crypto-style custom units while
/// keeping every scaling factor far from overflow.
pub const MAX_EXPONENT: u32 = 6;

impl Currency {
    /// Look up a currency in the built-in ISO 4217 table. The code
    /// is case-insensitive and may have surrounding whitespace.
    ///
    /// # Errors
    ///
    /// [`MoneyError::UnknownCurrency`] when the code is not in the
    /// table. Define it with [`Currency::custom`] instead of
    /// guessing an exponent.
    pub fn from_code(code: &str) -> Result<Self, MoneyError> {
        let normalized = code.trim().to_ascii_uppercase();
        TABLE
            .iter()
            .find(|(table_code, _, _)| *table_code == normalized)
            .map(|(table_code, exponent, symbol)| Self {
                code: (*table_code).to_string(),
                exponent: *exponent,
                symbol: (*symbol).to_string(),
            })
            .ok_or(MoneyError::UnknownCurrency(normalized))
    }

    /// Define a currency the built-in table does not carry, such as
    /// a loyalty point or a crypto unit. The code must be 3 to 8
    /// ASCII letters or digits, the exponent at most
    /// [`MAX_EXPONENT`], and the symbol 1 to 8 characters with no
    /// control characters.
    ///
    /// # Errors
    ///
    /// [`MoneyError::InvalidCurrency`] naming the broken rule.
    pub fn custom(code: &str, exponent: u32, symbol: &str) -> Result<Self, MoneyError> {
        let code = code.trim().to_ascii_uppercase();
        if !(3..=8).contains(&code.len())
            || !code.bytes().all(|b| b.is_ascii_alphanumeric())
            || !code.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        {
            return Err(MoneyError::InvalidCurrency(
                "code must be 3 to 8 ASCII letters or digits, starting with a letter",
            ));
        }
        if exponent > MAX_EXPONENT {
            return Err(MoneyError::InvalidCurrency("exponent must be at most 6"));
        }
        let symbol = symbol.trim();
        if symbol.is_empty() || symbol.chars().count() > 8 || symbol.chars().any(char::is_control) {
            return Err(MoneyError::InvalidCurrency(
                "symbol must be 1 to 8 printable characters",
            ));
        }
        Ok(Self {
            code,
            exponent,
            symbol: symbol.to_string(),
        })
    }

    /// The ISO 4217 code, such as `USD`.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Fractional digits in one major unit: 2 for USD, 0 for JPY,
    /// 3 for KWD.
    #[must_use]
    pub fn exponent(&self) -> u32 {
        self.exponent
    }

    /// The display symbol, such as `$` or `¥`.
    #[must_use]
    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    /// Minor units in one major unit: 100 for USD, 1 for JPY,
    /// 1000 for KWD.
    #[must_use]
    pub fn subunit_factor(&self) -> i64 {
        10_i64.pow(self.exponent)
    }
}

impl std::fmt::Display for Currency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.code)
    }
}

/// The built-in currency table: code, exponent, symbol.
///
/// Exponents follow ISO 4217. Zero-decimal currencies (JPY, KRW,
/// VND, CLP, ISK, and friends) and three-decimal currencies (KWD,
/// BHD, OMR, JOD, TND, LYD, IQD) are the entries a cents-assuming
/// implementation gets wrong, so they are all here.
const TABLE: &[(&str, u32, &str)] = &[
    ("USD", 2, "$"),
    ("EUR", 2, "€"),
    ("GBP", 2, "£"),
    ("JPY", 0, "¥"),
    ("CHF", 2, "CHF"),
    ("CAD", 2, "$"),
    ("AUD", 2, "$"),
    ("NZD", 2, "$"),
    ("CNY", 2, "¥"),
    ("HKD", 2, "HK$"),
    ("SGD", 2, "S$"),
    ("KRW", 0, "₩"),
    ("INR", 2, "₹"),
    ("PKR", 2, "Rs"),
    ("BDT", 2, "৳"),
    ("LKR", 2, "Rs"),
    ("NPR", 2, "Rs"),
    ("AED", 2, "د.إ"),
    ("SAR", 2, "ر.س"),
    ("QAR", 2, "ر.ق"),
    ("KWD", 3, "د.ك"),
    ("BHD", 3, "د.ب"),
    ("OMR", 3, "ر.ع."),
    ("JOD", 3, "د.ا"),
    ("TND", 3, "د.ت"),
    ("LYD", 3, "ل.د"),
    ("IQD", 3, "ع.د"),
    ("TRY", 2, "₺"),
    ("ZAR", 2, "R"),
    ("NGN", 2, "₦"),
    ("KES", 2, "KSh"),
    ("GHS", 2, "GH₵"),
    ("EGP", 2, "E£"),
    ("MAD", 2, "د.م."),
    ("DZD", 2, "د.ج"),
    ("PLN", 2, "zł"),
    ("CZK", 2, "Kč"),
    ("HUF", 2, "Ft"),
    ("SEK", 2, "kr"),
    ("NOK", 2, "kr"),
    ("DKK", 2, "kr"),
    ("ISK", 0, "kr"),
    ("RUB", 2, "₽"),
    ("UAH", 2, "₴"),
    ("BRL", 2, "R$"),
    ("MXN", 2, "$"),
    ("ARS", 2, "$"),
    ("CLP", 0, "$"),
    ("COP", 2, "$"),
    ("PEN", 2, "S/"),
    ("VND", 0, "₫"),
    ("THB", 2, "฿"),
    ("IDR", 2, "Rp"),
    ("MYR", 2, "RM"),
    ("PHP", 2, "₱"),
    ("TWD", 2, "NT$"),
    ("ILS", 2, "₪"),
    ("AFN", 2, "؋"),
    ("MMK", 2, "K"),
    ("KHR", 2, "៛"),
    ("UGX", 0, "USh"),
    ("XAF", 0, "FCFA"),
    ("XOF", 0, "CFA"),
    ("XPF", 0, "₣"),
];

/// The built-in currency table as a registry, for listing and
/// lookup. Kept separate from [`Currency`] so the value type stays
/// a value and the catalogue stays a catalogue.
pub struct Currencies;

impl Currencies {
    /// Every currency in the built-in table.
    #[must_use]
    pub fn all() -> Vec<Currency> {
        TABLE
            .iter()
            .map(|(code, exponent, symbol)| Currency {
                code: (*code).to_string(),
                exponent: *exponent,
                symbol: (*symbol).to_string(),
            })
            .collect()
    }

    /// Whether `code` is in the built-in table.
    #[must_use]
    pub fn knows(code: &str) -> bool {
        Currency::from_code(code).is_ok()
    }
}
