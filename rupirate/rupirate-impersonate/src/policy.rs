//! Who may impersonate, and who may be impersonated.

/// A user who may be allowed to impersonate others.
///
/// Implement it for your user type and answer from your own
/// authorization: a role, a permission, an allow-list. The default
/// is `false`, fail-closed: implementing the trait grants nothing
/// until you say who may.
///
/// ```ignore
/// use rupirate::impersonate::CanImpersonate;
///
/// impl CanImpersonate for User {
///     fn can_impersonate(&self) -> bool {
///         self.is_admin
///     }
/// }
/// ```
pub trait CanImpersonate {
    /// Whether this user may impersonate another user.
    fn can_impersonate(&self) -> bool {
        false
    }
}

/// A user who may be impersonated.
///
/// The default is `true`, as upstream: ordinary users can be
/// impersonated by whoever [`CanImpersonate`] allows. Override it
/// to protect accounts that must never be entered, such as other
/// admins or a billing owner:
///
/// ```ignore
/// use rupirate::impersonate::CanBeImpersonated;
///
/// impl CanBeImpersonated for User {
///     fn can_be_impersonated(&self) -> bool {
///         !self.is_admin
///     }
/// }
/// ```
///
/// Even without an override, a target who can impersonate others
/// is refused unless `IMPERSONATE_ALLOW_IMPERSONATORS` is on, so
/// one admin cannot become another by impersonation.
pub trait CanBeImpersonated {
    /// Whether this user may be impersonated.
    fn can_be_impersonated(&self) -> bool {
        true
    }
}
