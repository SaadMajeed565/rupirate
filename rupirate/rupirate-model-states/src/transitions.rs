//! The allowed-transition map.

use crate::state::State;

/// Which transitions a state machine allows.
///
/// Everything not declared here is refused, including staying in the
/// same state: a self-transition runs only when it is allowed
/// explicitly. Build the map once in the model's state field
/// definition:
///
/// ```ignore
/// Transitions::new()
///     .allow(OrderState::Pending, OrderState::Paid)
///     .allow(OrderState::Pending, OrderState::Cancelled)
///     .allow(OrderState::Paid, OrderState::Shipped)
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transitions<S: State> {
    allowed: Vec<(S, S)>,
}

impl<S: State> Default for Transitions<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: State> Transitions<S> {
    /// A map that allows nothing. Chain `allow` calls to open
    /// transitions.
    #[must_use]
    pub fn new() -> Self {
        Self {
            allowed: Vec::new(),
        }
    }

    /// Allow moving from `from` to `to`. Declaring the same pair
    /// twice is harmless.
    #[must_use]
    pub fn allow(mut self, from: S, to: S) -> Self {
        if !self.allowed.contains(&(from, to)) {
            self.allowed.push((from, to));
        }
        self
    }

    /// Allow moving from `from` to each of `targets`.
    #[must_use]
    pub fn allow_to(mut self, from: S, targets: &[S]) -> Self {
        for target in targets {
            self = self.allow(from, *target);
        }
        self
    }

    /// Allow moving from each of `sources` to `to`, such as
    /// cancelling from several states.
    #[must_use]
    pub fn allow_from(mut self, sources: &[S], to: S) -> Self {
        for source in sources {
            self = self.allow(*source, to);
        }
        self
    }

    /// Allow moving to `to` from every other declared state. The
    /// self-transition is not included; allow it explicitly if a
    /// re-entry into `to` should run hooks again.
    #[must_use]
    pub fn allow_any_to(mut self, to: S) -> Self {
        for source in S::all() {
            if *source != to {
                self = self.allow(*source, to);
            }
        }
        self
    }

    /// Whether moving from `from` to `to` is allowed.
    #[must_use]
    pub fn can(&self, from: S, to: S) -> bool {
        self.allowed.contains(&(from, to))
    }

    /// The states reachable from `from`, in the order they were
    /// allowed.
    #[must_use]
    pub fn allowed_from(&self, from: S) -> Vec<S> {
        self.allowed
            .iter()
            .filter(|(source, _)| *source == from)
            .map(|(_, target)| *target)
            .collect()
    }

    /// The states that can move to `to`, in the order they were
    /// allowed.
    #[must_use]
    pub fn allowed_to(&self, to: S) -> Vec<S> {
        self.allowed
            .iter()
            .filter(|(_, target)| *target == to)
            .map(|(source, _)| *source)
            .collect()
    }

    /// Whether `state` has no outgoing transitions.
    #[must_use]
    pub fn is_final(&self, state: S) -> bool {
        !self.allowed.iter().any(|(source, _)| *source == state)
    }

    /// Every allowed pair, in declaration order.
    #[must_use]
    pub fn pairs(&self) -> &[(S, S)] {
        &self.allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
    enum S {
        A,
        B,
        C,
    }

    impl State for S {
        fn name(&self) -> &'static str {
            match self {
                Self::A => "a",
                Self::B => "b",
                Self::C => "c",
            }
        }
        fn all() -> &'static [Self] {
            &[Self::A, Self::B, Self::C]
        }
    }

    #[test]
    fn map_answers() {
        let transitions = Transitions::new()
            .allow(S::A, S::B)
            .allow(S::A, S::B)
            .allow_from(&[S::A, S::B], S::C);
        assert!(transitions.can(S::A, S::B));
        assert!(!transitions.can(S::B, S::A));
        assert!(!transitions.can(S::A, S::A));
        assert_eq!(transitions.allowed_from(S::A), vec![S::B, S::C]);
        assert_eq!(transitions.allowed_to(S::C), vec![S::A, S::B]);
        assert!(transitions.is_final(S::C));
        assert_eq!(transitions.pairs().len(), 3);
    }

    #[test]
    fn any_to_excludes_self() {
        let transitions = Transitions::new().allow_any_to(S::C);
        assert!(transitions.can(S::A, S::C));
        assert!(transitions.can(S::B, S::C));
        assert!(!transitions.can(S::C, S::C));
    }
}
