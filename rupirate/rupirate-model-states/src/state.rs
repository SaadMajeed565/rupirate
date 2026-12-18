//! The `State` trait a state enum implements.

use std::fmt::Debug;
use std::hash::Hash;

/// One state of a model, as a typed enum variant.
///
/// Declare the states as a plain Rust enum and implement this trait
/// with the stored name of each variant and the full allowlist:
///
/// ```ignore
/// #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
/// pub enum OrderState {
///     Pending,
///     Paid,
///     Shipped,
///     Cancelled,
/// }
///
/// impl State for OrderState {
///     fn name(&self) -> &'static str {
///         match self {
///             Self::Pending => "pending",
///             Self::Paid => "paid",
///             Self::Shipped => "shipped",
///             Self::Cancelled => "cancelled",
///         }
///     }
///
///     fn all() -> &'static [Self] {
///         &[Self::Pending, Self::Paid, Self::Shipped, Self::Cancelled]
///     }
/// }
/// ```
///
/// The name is what the database column holds. Everything the package
/// reads back, from the column or from a request, is checked against
/// [`all`](State::all): a value that is not a declared state name is
/// refused, never passed through. Names must be unique, non-empty,
/// at most 128 characters, and made of letters, digits, `_`, `-`, or
/// `.`; a definition that breaks those rules fails validation before
/// any query runs.
pub trait State: Copy + Eq + Hash + Debug + Send + Sync + 'static {
    /// The value stored in the database column for this state.
    fn name(&self) -> &'static str;

    /// Every declared state. This is the allowlist: a stored or
    /// submitted value that does not name one of these is refused.
    fn all() -> &'static [Self];

    /// Parse a stored or submitted name against the allowlist.
    /// Returns `None` for anything that is not a declared state,
    /// including different casing: `Paid` is not `paid`.
    fn from_name(name: &str) -> Option<Self> {
        Self::all()
            .iter()
            .copied()
            .find(|state| state.name() == name)
    }
}

/// Check a state enum's names against the definition rules.
pub(crate) fn validate_states<S: State>() -> Result<(), String> {
    let all = S::all();
    if all.is_empty() {
        return Err("the state enum declares no states".to_string());
    }
    for (index, state) in all.iter().enumerate() {
        let name = state.name();
        if name.is_empty() {
            return Err("a state has an empty name".to_string());
        }
        if name.chars().count() > 128 {
            return Err(format!("state name `{name}` is longer than 128 characters"));
        }
        if !name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        {
            return Err(format!(
                "state name `{name}` contains characters outside letters, digits, `_`, `-`, `.`"
            ));
        }
        if all[..index].contains(state) {
            return Err(format!("state `{name}` is declared twice in `all()`"));
        }
        if all[..index].iter().any(|other| other.name() == name) {
            return Err(format!("two states share the stored name `{name}`"));
        }
    }
    Ok(())
}
