use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::PdfConfig;
use crate::pdf::PdfRenderer;

/// Entry point for the pdf package (`laravel` feature).
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_pdf::PdfServiceProvider);
/// })
/// ```
///
/// The provider registers the [`PdfRenderer`] singleton and
/// discovers the `pdf:make` command. View sources need the
/// `minijinja` feature, which this crate's `laravel` feature
/// enables on `laravel-rust`.
pub struct PdfServiceProvider;

impl ServiceProvider for PdfServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(
            |app| async move { Ok(PdfRenderer::new(app.config().section::<PdfConfig>())) },
        );

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
