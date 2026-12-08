use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::ScrambleConfig;
use crate::Scramble;

/// Entry point for the scramble package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_scramble::ScrambleServiceProvider);
/// })
/// ```
///
/// The provider registers the [`Scramble`] service, the
/// `scramble:export` command, and (unless `SCRAMBLE_SERVE_DOCS` is
/// `false`) the live docs routes `GET /docs/api.json` and `GET /docs/api`.
/// The live routes serve a snapshot: the application takes one with
/// `Scramble::snapshot(&app)` in `main`, after `Application::create()`,
/// and the routes answer 503 until it does. The provider cannot generate
/// the document at request time: Laravel Rust 0.2 exposes the route table
/// on `Application` but not to request handlers.
pub struct ScrambleServiceProvider;

impl ServiceProvider for ScrambleServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<ScrambleConfig>().clone();
        app.singleton(|app| async move {
            Ok(Scramble::new(
                app.config().section::<ScrambleConfig>().clone(),
            ))
        });

        app.commands().add::<crate::commands::Export>();

        if config.serve_docs {
            let json_path = config.docs_json_path.clone();
            let ui_path = config.docs_ui_path.clone();
            app.routing().routes(move |route| {
                if !json_path.is_empty() {
                    route.get(json_path.as_str(), crate::handlers::api_json);
                }
                if !ui_path.is_empty() {
                    route.get(ui_path.as_str(), crate::handlers::api_docs);
                }
            });
        }
    }
}
