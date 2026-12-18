use laravel::config::Section;

/// Configuration for the model-states package.
///
/// These settings build the injected [`States`](crate::States)
/// service. A model's own
/// [`StateField`](crate::StateField) carries its own settings and
/// does not read this configuration, so two models can differ while
/// the service keeps one application-wide default for code that
/// builds fields at runtime.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct ModelStatesConfig {
    /// Whether fields built by the injected [`States`](crate::States)
    /// service require new models to start in the initial state.
    /// A model that declares its own field decides for itself.
    #[env("MODEL_STATES_STRICT_INITIAL", default = true)]
    pub strict_initial: bool,
}
