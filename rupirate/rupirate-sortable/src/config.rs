use laravel::config::Section;

/// Configuration for the sortable package.
///
/// These settings build the injected [`Ordering`](crate::Ordering)
/// service. A model's [`SortableOptions`](crate::SortableOptions)
/// carry their own settings and do not read this configuration, so
/// two models can order differently while the service keeps one
/// application-wide default for code that builds options at runtime.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct SortableConfig {
    /// The order value the first row of a scope gets, and the value a
    /// dense rewrite starts from. `1` matches upstream; set `0` for
    /// zero-based positions.
    #[env("SORTABLE_STARTING_AT", default = 1)]
    pub starting_at: i64,

    /// Whether the injected [`Ordering`](crate::Ordering) service
    /// builds options that sort new rows on create. A model that
    /// sets its own options decides for itself.
    #[env("SORTABLE_SORT_WHEN_CREATING", default = true)]
    pub sort_when_creating: bool,
}
