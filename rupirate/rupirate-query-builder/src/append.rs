//! `AllowedAppend`: one computed attribute a client may ask for.

/// One append an endpoint allows in `append=name`: a computed
/// attribute your serializer adds, such as a post's `excerpt` or a
/// user's `full_name`.
///
/// ```ignore
/// AllowedAppend::new("excerpt")
/// ```
///
/// A model in Laravel Rust has no accessor registry for this
/// package to toggle, the same way sparse fields cannot narrow the
/// `SELECT`. Appends therefore do the safe and useful half:
/// they are validated against the allow-list (an unlisted append
/// is a `400`, never a method name the client gets to invoke), and
/// the resolved list is handed back through
/// [`QueryBuilder::requested_appends`](crate::QueryBuilder::requested_appends)
/// so your serializer computes exactly the attributes the client
/// asked for, and no expensive ones it did not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedAppend {
    name: String,
}

impl AllowedAppend {
    /// Allow the computed attribute `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }

    /// The public name a client sends in `append=name`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}
