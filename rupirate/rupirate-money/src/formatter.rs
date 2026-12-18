//! Formatting money for humans. Machine forms live on `Money`
//! itself (`to_plain_string`, minor units); this is display only
//! and its output is never parsed back by this package.

use crate::money::Money;

/// How a negative amount is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NegativeStyle {
    /// A leading minus: `-$19.99`.
    #[default]
    Minus,
    /// Accounting parentheses: `($19.99)`.
    Parentheses,
}

/// Display options for [`MoneyFormatter`]: symbol or code,
/// grouping, separators, and negative style.
///
/// The defaults are the common English form: symbol prefix, comma
/// grouping, dot decimal separator, leading minus. Locales that
/// group with dots and separate decimals with commas set the two
/// separator fields; the package does not guess a locale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoneyFormatter {
    /// Show the currency symbol (`$19.99`). When false, the code
    /// follows the amount (`19.99 USD`).
    pub symbol: bool,
    /// Group thousands (`1,234,567.89`). When false, digits run
    /// together.
    pub grouping: bool,
    /// The thousands separator character.
    pub group_separator: char,
    /// The decimal separator character.
    pub decimal_separator: char,
    /// How negatives are shown.
    pub negative: NegativeStyle,
}

impl Default for MoneyFormatter {
    fn default() -> Self {
        Self {
            symbol: true,
            grouping: true,
            group_separator: ',',
            decimal_separator: '.',
            negative: NegativeStyle::Minus,
        }
    }
}

impl MoneyFormatter {
    /// The default formatter: `$1,234.56`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Show the ISO code instead of the symbol: `1,234.56 USD`.
    #[must_use]
    pub fn with_code(mut self) -> Self {
        self.symbol = false;
        self
    }

    /// Turn thousands grouping off.
    #[must_use]
    pub fn without_grouping(mut self) -> Self {
        self.grouping = false;
        self
    }

    /// Set the group and decimal separators, for example
    /// `('.', ',')` for the common continental form `1.234,56`.
    #[must_use]
    pub fn separators(mut self, group: char, decimal: char) -> Self {
        self.group_separator = group;
        self.decimal_separator = decimal;
        self
    }

    /// Show negatives in accounting parentheses.
    #[must_use]
    pub fn accounting(mut self) -> Self {
        self.negative = NegativeStyle::Parentheses;
        self
    }

    /// Format an amount. The fractional digits always match the
    /// currency exponent: JPY shows no decimal part, KWD shows
    /// three digits.
    #[must_use]
    pub fn format(&self, amount: &Money) -> String {
        let exponent = amount.currency().exponent() as usize;
        let digits = amount.minor().unsigned_abs().to_string();
        let (whole, fraction) = if exponent == 0 {
            (digits.as_str(), "")
        } else {
            let padded = format!("{digits:0>width$}", width = exponent + 1);
            // Leak-free split: rebuild owned parts.
            let split = padded.len() - exponent;
            return self.assemble(amount, &padded[..split], &padded[split..]);
        };
        self.assemble(amount, whole, fraction)
    }

    fn assemble(&self, amount: &Money, whole: &str, fraction: &str) -> String {
        let grouped = if self.grouping {
            group_digits(whole, self.group_separator)
        } else {
            whole.to_string()
        };
        let number = if fraction.is_empty() {
            grouped
        } else {
            format!("{grouped}{}{fraction}", self.decimal_separator)
        };
        let body = if self.symbol {
            format!("{}{number}", amount.currency().symbol())
        } else {
            format!("{number} {}", amount.currency().code())
        };
        if amount.is_negative() {
            match self.negative {
                NegativeStyle::Minus => format!("-{body}"),
                NegativeStyle::Parentheses => format!("({body})"),
            }
        } else {
            body
        }
    }
}

fn group_digits(whole: &str, separator: char) -> String {
    let bytes = whole.as_bytes();
    let mut out = String::with_capacity(whole.len() + whole.len() / 3);
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 && (bytes.len() - index).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(*byte as char);
    }
    out
}
