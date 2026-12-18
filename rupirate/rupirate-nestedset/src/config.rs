use laravel::config::Section;

/// Configuration for the nestedset package.
///
/// These settings build the injected [`Tree`](crate::Tree) service.
/// A model's [`NestedSetOptions`](crate::NestedSetOptions) carry
/// their own settings and do not read this configuration, so two
/// models can nest to different depths while the service keeps one
/// application-wide default for code that builds options at runtime.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct NestedSetConfig {
    /// The deepest level a node may sit at in options built by the
    /// injected [`Tree`](crate::Tree) service. Roots are depth `0`.
    /// A model that sets its own options decides for itself.
    #[env("NESTEDSET_MAX_DEPTH", default = 100)]
    pub max_depth: i64,
}
