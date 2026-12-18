//! Rounding modes: named, explicit, never a hidden default in an
//! amount path. Every operation that can produce a fraction of a
//! minor unit takes one of these.

/// How a fractional minor unit is rounded to a whole one.
///
/// There is no package-wide default hidden inside arithmetic: the
/// caller names the mode at each call site, so a tax calculation
/// and a discount can round differently on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoundingMode {
    /// Round half away from zero: `2.5` to `3`, `-2.5` to `-3`.
    /// The usual commercial rule, and the default when a caller
    /// asks for `RoundingMode::default()`.
    /// Matches the framework `Decimal::round` since laravel-rust
    /// 0.4.0 (halfway values round away from zero).
    #[default]
    HalfUp,
    /// Round half to the even neighbour (banker's rounding):
    /// `2.5` to `2`, `3.5` to `4`.
    HalfEven,
    /// Round half toward zero: `2.5` to `2`, `-2.5` to `-2`.
    HalfDown,
    /// Always away from zero when any fraction exists.
    Up,
    /// Always toward zero (truncate the fraction).
    Down,
    /// Toward positive infinity.
    Ceiling,
    /// Toward negative infinity.
    Floor,
}

/// Round the exact rational `numerator / denominator` to an integer
/// under `mode`. `denominator` must be positive. Returns `None` on
/// overflow of the final `i64` conversion only; the intermediate
/// math is `i128` and callers bound their inputs.
pub(crate) fn round_ratio(numerator: i128, denominator: i128, mode: RoundingMode) -> Option<i64> {
    debug_assert!(denominator > 0);
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder == 0 {
        return i64::try_from(quotient).ok();
    }
    let negative = numerator < 0;
    let twice = remainder.unsigned_abs() * 2;
    let den = denominator as u128;
    let away = match mode {
        RoundingMode::Down => false,
        RoundingMode::Up => true,
        RoundingMode::Ceiling => !negative,
        RoundingMode::Floor => negative,
        RoundingMode::HalfUp => twice >= den,
        RoundingMode::HalfDown => twice > den,
        RoundingMode::HalfEven => twice > den || (twice == den && quotient % 2 != 0),
    };
    let rounded = if away {
        quotient + if negative { -1 } else { 1 }
    } else {
        quotient
    };
    i64::try_from(rounded).ok()
}
