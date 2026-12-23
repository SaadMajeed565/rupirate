//! The `Money` value: integer minor units plus a currency.

use std::cmp::Ordering;

use laravel::numeric::Decimal;

use crate::currency::Currency;
use crate::error::MoneyError;
use crate::rounding::{round_ratio, RoundingMode};

/// An amount of money: signed 64-bit minor units in one currency.
///
/// Minor units are the storage and arithmetic form: `1999` USD is
/// $19.99, `500` JPY is ¥500, `1234` KWD is 1.234 dinars. This is
/// the same convention rupirate-cashier already uses for Stripe
/// amounts, so a cashier total becomes a `Money` with
/// [`Money::from_minor`] and no conversion.
///
/// No float ever enters an amount path in this package. Parsing is
/// strict decimal text, arithmetic is checked integer math, and
/// every operation that can produce a fraction of a minor unit
/// takes an explicit [`RoundingMode`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Money {
    minor: i64,
    currency: Currency,
}

impl Money {
    /// An amount from minor units: `Money::from_minor(1999, usd)`
    /// is $19.99.
    #[must_use]
    pub fn from_minor(minor: i64, currency: Currency) -> Self {
        Self { minor, currency }
    }

    /// Zero in `currency`.
    #[must_use]
    pub fn zero(currency: Currency) -> Self {
        Self::from_minor(0, currency)
    }

    /// Parse a strict decimal amount in `currency`: an optional
    /// minus sign, digits, and optionally one decimal point with
    /// at most the currency's exponent of fractional digits.
    ///
    /// This is the hostile-input boundary, so it refuses what a
    /// lenient parser would guess at: exponents (`1e3`), grouping
    /// separators (`1,000.00`), locale decimal commas (`1,99`),
    /// a leading `+`, `.5`, `5.`, embedded spaces, and non-ASCII
    /// digits. Negative zero parses to plain zero. Excess
    /// precision is refused, not rounded; use
    /// [`Money::parse_rounded`] when rounding is intended.
    ///
    /// # Errors
    ///
    /// [`MoneyError::InvalidAmount`], [`MoneyError::ExcessPrecision`],
    /// or [`MoneyError::Overflow`].
    pub fn parse(text: &str, currency: Currency) -> Result<Self, MoneyError> {
        Self::parse_inner(text, currency, None)
    }

    /// Parse like [`Money::parse`], but round excess fractional
    /// digits under `mode` instead of refusing them.
    ///
    /// # Errors
    ///
    /// [`MoneyError::InvalidAmount`] or [`MoneyError::Overflow`].
    pub fn parse_rounded(
        text: &str,
        currency: Currency,
        mode: RoundingMode,
    ) -> Result<Self, MoneyError> {
        Self::parse_inner(text, currency, Some(mode))
    }

    fn parse_inner(
        text: &str,
        currency: Currency,
        rounding: Option<RoundingMode>,
    ) -> Result<Self, MoneyError> {
        let text = text.trim();
        if text.is_empty() || text.len() > 64 {
            return Err(MoneyError::InvalidAmount);
        }
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        if digits.is_empty() || digits.starts_with('+') {
            return Err(MoneyError::InvalidAmount);
        }
        let (whole, fraction) = match digits.split_once('.') {
            Some((whole, fraction)) => (whole, fraction),
            None => (digits, ""),
        };
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || (digits.contains('.') && fraction.is_empty())
            || !fraction.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(MoneyError::InvalidAmount);
        }
        let exponent = currency.exponent() as usize;
        if fraction.len() > exponent {
            let Some(mode) = rounding else {
                return Err(MoneyError::ExcessPrecision);
            };
            // Round from the excess digits directly: forming
            // 10^(fraction-exponent) overflows i128 at ~39 excess
            // digits (a 61-digit fraction of zeros panicked), and
            // the full mantissa need not fit either. Only the kept
            // minor magnitude, the first excess digit, and whether
            // any later excess digit is nonzero (sticky) matter.
            let kept_text = format!("{whole}{}", &fraction[..exponent]);
            let kept: i128 = kept_text
                .trim_start_matches('0')
                .parse()
                .unwrap_or_else(|_| {
                    if kept_text.bytes().all(|b| b == b'0') {
                        0
                    } else {
                        i128::MAX
                    }
                });
            if kept == i128::MAX {
                return Err(MoneyError::Overflow);
            }
            let excess = &fraction[exponent..];
            let first = excess.as_bytes()[0] - b'0';
            let sticky = excess[1..].bytes().any(|b| b != b'0');
            let any_nonzero = first != 0 || sticky;
            // Excess compared with one half of a minor unit.
            let cmp_half = match first {
                0..=4 => -1,
                5 if sticky => 1,
                5 => 0,
                _ => 1,
            };
            let away = any_nonzero
                && match mode {
                    RoundingMode::Down => false,
                    RoundingMode::Up => true,
                    RoundingMode::Ceiling => !negative,
                    RoundingMode::Floor => negative,
                    RoundingMode::HalfUp => cmp_half >= 0,
                    RoundingMode::HalfDown => cmp_half > 0,
                    RoundingMode::HalfEven => cmp_half > 0 || (cmp_half == 0 && kept % 2 != 0),
                };
            let magnitude = kept
                .checked_add(i128::from(away))
                .ok_or(MoneyError::Overflow)?;
            let minor = if negative { -magnitude } else { magnitude };
            let minor = i64::try_from(minor).map_err(|_| MoneyError::Overflow)?;
            return Ok(Self::from_minor(minor, currency));
        }
        let mantissa_text = format!("{whole}{fraction}");
        let mantissa: i128 = mantissa_text.parse().map_err(|_| MoneyError::Overflow)?;
        let signed = if negative { -mantissa } else { mantissa };
        let minor = {
            let scale = 10_i128.pow((exponent - fraction.len()) as u32);
            signed.checked_mul(scale).ok_or(MoneyError::Overflow)?
        };
        let minor = i64::try_from(minor).map_err(|_| MoneyError::Overflow)?;
        Ok(Self::from_minor(minor, currency))
    }

    /// The amount in minor units, the form to store and to hand to
    /// payment providers.
    #[must_use]
    pub fn minor(&self) -> i64 {
        self.minor
    }

    /// The currency of this amount.
    #[must_use]
    pub fn currency(&self) -> &Currency {
        &self.currency
    }

    /// Whether the amount is exactly zero.
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.minor == 0
    }

    /// Whether the amount is greater than zero.
    #[must_use]
    pub fn is_positive(&self) -> bool {
        self.minor > 0
    }

    /// Whether the amount is less than zero.
    #[must_use]
    pub fn is_negative(&self) -> bool {
        self.minor < 0
    }

    /// The exact decimal value in major units, as the framework
    /// [`Decimal`]: `1999` USD minor becomes `19.99`. This is the
    /// bridge to framework code that already speaks `Decimal`;
    /// the conversion is exact text, never a float.
    #[must_use]
    pub fn to_decimal(&self) -> Decimal {
        // The plain amount string is always strict decimal text
        // the framework parser accepts.
        self.to_plain_string()
            .parse()
            .expect("plain money string is valid decimal text")
    }

    /// Build an amount from an exact framework [`Decimal`] in
    /// major units. Excess precision is refused.
    ///
    /// # Errors
    ///
    /// [`MoneyError::ExcessPrecision`] or [`MoneyError::Overflow`].
    pub fn from_decimal(value: &Decimal, currency: Currency) -> Result<Self, MoneyError> {
        // Decimal's Display may use exponent form for extreme
        // scales; normalize through its fixed-scale rendering.
        let text = value.with_scale(i64::from(currency.exponent())).to_string();
        // with_scale rounds half-even; refuse when that changed
        // the value instead of accepting a silent rounding.
        let parsed = Self::parse(&text, currency)?;
        if parsed.to_decimal() != *value {
            return Err(MoneyError::ExcessPrecision);
        }
        Ok(parsed)
    }

    /// The plain decimal amount with exactly the currency's
    /// fractional digits and no grouping or symbol: `19.99`,
    /// `500` for JPY, `1.234` for KWD. This is the machine form;
    /// use `MoneyFormatter` for humans.
    #[must_use]
    pub fn to_plain_string(&self) -> String {
        let exponent = self.currency.exponent() as usize;
        let sign = if self.minor < 0 { "-" } else { "" };
        let digits = self.minor.unsigned_abs().to_string();
        if exponent == 0 {
            return format!("{sign}{digits}");
        }
        let padded = format!("{digits:0>width$}", width = exponent + 1);
        let split = padded.len() - exponent;
        format!("{sign}{}.{}", &padded[..split], &padded[split..])
    }

    fn same_currency(&self, other: &Self) -> Result<(), MoneyError> {
        if self.currency == other.currency {
            Ok(())
        } else {
            Err(MoneyError::CurrencyMismatch {
                left: self.currency.code().to_string(),
                right: other.currency.code().to_string(),
            })
        }
    }

    /// Add two amounts in the same currency, overflow-checked.
    ///
    /// # Errors
    ///
    /// [`MoneyError::CurrencyMismatch`] or [`MoneyError::Overflow`].
    pub fn add(&self, other: &Self) -> Result<Self, MoneyError> {
        self.same_currency(other)?;
        let minor = self
            .minor
            .checked_add(other.minor)
            .ok_or(MoneyError::Overflow)?;
        Ok(Self::from_minor(minor, self.currency.clone()))
    }

    /// Subtract `other` from this amount, overflow-checked.
    ///
    /// # Errors
    ///
    /// [`MoneyError::CurrencyMismatch`] or [`MoneyError::Overflow`].
    pub fn subtract(&self, other: &Self) -> Result<Self, MoneyError> {
        self.same_currency(other)?;
        let minor = self
            .minor
            .checked_sub(other.minor)
            .ok_or(MoneyError::Overflow)?;
        Ok(Self::from_minor(minor, self.currency.clone()))
    }

    /// The negated amount.
    ///
    /// # Errors
    ///
    /// [`MoneyError::Overflow`] for the single unrepresentable
    /// negation, `i64::MIN` minor units.
    pub fn negate(&self) -> Result<Self, MoneyError> {
        let minor = self.minor.checked_neg().ok_or(MoneyError::Overflow)?;
        Ok(Self::from_minor(minor, self.currency.clone()))
    }

    /// The absolute value.
    ///
    /// # Errors
    ///
    /// [`MoneyError::Overflow`] for `i64::MIN` minor units.
    pub fn abs(&self) -> Result<Self, MoneyError> {
        let minor = self.minor.checked_abs().ok_or(MoneyError::Overflow)?;
        Ok(Self::from_minor(minor, self.currency.clone()))
    }

    /// Multiply by a whole number, overflow-checked.
    ///
    /// # Errors
    ///
    /// [`MoneyError::Overflow`].
    pub fn multiply_int(&self, factor: i64) -> Result<Self, MoneyError> {
        let minor = self.minor.checked_mul(factor).ok_or(MoneyError::Overflow)?;
        Ok(Self::from_minor(minor, self.currency.clone()))
    }

    /// Multiply by the exact ratio `numerator / denominator`,
    /// rounding the fractional minor unit under `mode`. This is
    /// how percentages and tax rates are applied without floats:
    /// 8.25% tax is `multiply_ratio(825, 10_000, HalfUp)`.
    ///
    /// # Errors
    ///
    /// [`MoneyError::DivisionByZero`] or [`MoneyError::Overflow`].
    pub fn multiply_ratio(
        &self,
        numerator: i64,
        denominator: i64,
        mode: RoundingMode,
    ) -> Result<Self, MoneyError> {
        if denominator == 0 {
            return Err(MoneyError::DivisionByZero);
        }
        let product = i128::from(self.minor) * i128::from(numerator);
        let (product, divisor) = if denominator < 0 {
            (-product, -i128::from(denominator))
        } else {
            (product, i128::from(denominator))
        };
        let minor = round_ratio(product, divisor, mode).ok_or(MoneyError::Overflow)?;
        Ok(Self::from_minor(minor, self.currency.clone()))
    }

    /// Divide by a whole number, rounding under `mode`. For
    /// splitting a bill so the parts sum back to the whole, use
    /// [`Money::split`] or [`Money::allocate`] instead: plain
    /// division loses the remainder.
    ///
    /// # Errors
    ///
    /// [`MoneyError::DivisionByZero`] or [`MoneyError::Overflow`].
    pub fn divide_int(&self, divisor: i64, mode: RoundingMode) -> Result<Self, MoneyError> {
        self.multiply_ratio(1, divisor, mode)
    }

    /// Split into `parts` shares that sum back to exactly this
    /// amount. The indivisible remainder minor units go one each
    /// to the first shares, so shares differ by at most one minor
    /// unit. Negative amounts split by magnitude and keep their
    /// sign on every share.
    ///
    /// # Errors
    ///
    /// [`MoneyError::InvalidAllocation`] when `parts` is zero.
    pub fn split(&self, parts: u32) -> Result<Vec<Self>, MoneyError> {
        // A share count is often client-supplied; without a cap one
        // call allocates a Vec proportional to it (u32::MAX parts is
        // tens of gigabytes and aborts the process).
        if parts == 0 || parts > 1_000_000 {
            return Err(MoneyError::InvalidAllocation);
        }
        self.allocate(&vec![1_u64; parts as usize])
    }

    /// Allocate proportionally to `ratios` (for example
    /// `[70, 30]`), with shares summing back to exactly this
    /// amount. Each share is floored by magnitude and the leftover
    /// minor units go one each to the shares with the largest
    /// fractional remainders, earliest first on ties, which is
    /// the deterministic rule brick/money documents. A zero ratio
    /// receives exactly zero and never a remainder unit.
    ///
    /// # Errors
    ///
    /// [`MoneyError::InvalidAllocation`] when `ratios` is empty or
    /// every ratio is zero.
    pub fn allocate(&self, ratios: &[u64]) -> Result<Vec<Self>, MoneyError> {
        if ratios.is_empty() || ratios.len() > 1_000_000 || ratios.iter().all(|r| *r == 0) {
            return Err(MoneyError::InvalidAllocation);
        }
        let total: u128 = ratios.iter().map(|r| u128::from(*r)).sum();
        let magnitude = u128::from(self.minor.unsigned_abs());
        let mut shares: Vec<u128> = Vec::with_capacity(ratios.len());
        let mut remainders: Vec<(u128, usize)> = Vec::with_capacity(ratios.len());
        let mut allocated: u128 = 0;
        for (index, ratio) in ratios.iter().enumerate() {
            let exact = magnitude * u128::from(*ratio);
            let share = exact / total;
            shares.push(share);
            allocated += share;
            if *ratio > 0 {
                remainders.push((exact % total, index));
            }
        }
        let mut leftover = magnitude - allocated;
        remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, index) in &remainders {
            if leftover == 0 {
                break;
            }
            shares[*index] += 1;
            leftover -= 1;
        }
        debug_assert_eq!(leftover, 0);
        let sign: i128 = if self.minor < 0 { -1 } else { 1 };
        shares
            .into_iter()
            .map(|share| {
                let minor =
                    i64::try_from(sign * share as i128).map_err(|_| MoneyError::Overflow)?;
                Ok(Self::from_minor(minor, self.currency.clone()))
            })
            .collect()
    }

    /// Compare two amounts in the same currency.
    ///
    /// # Errors
    ///
    /// [`MoneyError::CurrencyMismatch`] across currencies: there
    /// is no meaningful order without an exchange rate.
    pub fn compare(&self, other: &Self) -> Result<Ordering, MoneyError> {
        self.same_currency(other)?;
        Ok(self.minor.cmp(&other.minor))
    }

    /// Sum amounts that must all share `currency`. An empty
    /// iterator sums to zero in `currency`.
    ///
    /// # Errors
    ///
    /// [`MoneyError::CurrencyMismatch`] or [`MoneyError::Overflow`].
    pub fn sum(
        amounts: impl IntoIterator<Item = Self>,
        currency: Currency,
    ) -> Result<Self, MoneyError> {
        let mut total = Self::zero(currency);
        for amount in amounts {
            total = total.add(&amount)?;
        }
        Ok(total)
    }
}

impl std::fmt::Display for Money {
    /// The plain amount plus code, such as `19.99 USD`. For
    /// symbol and grouping options use `MoneyFormatter`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.to_plain_string(), self.currency.code())
    }
}
