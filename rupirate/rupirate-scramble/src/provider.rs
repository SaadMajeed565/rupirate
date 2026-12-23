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
/// The provider registers the [`Scramble`] service and the
/// `scramble:export` command. The live docs routes
/// `GET /docs/api.json` and `GET /docs/api` are opt-in
/// (`SCRAMBLE_SERVE_DOCS=true`); they are unauthenticated, so they
/// are not served by default.
/// The live routes serve a snapshot: the application takes one with
/// `Scramble::snapshot(&app)` in `main`, after `Application::create()`,
/// and the routes answer 503 until it does. The provider cannot generate
/// the document at request time: the route table lives on `Application`,
/// not in request handlers.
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
            let json_path = normalize_docs_path(&config.docs_json_path);
            let ui_path = normalize_docs_path(&config.docs_ui_path);
            app.routing().routes(move |route| {
                if let Some(path) = &json_path {
                    route.get(path.as_str(), crate::handlers::api_json);
                }
                // The same path twice would register two handlers for
                // one route; the JSON document wins.
                if let Some(path) = &ui_path {
                    if Some(path) != json_path.as_ref() {
                        route.get(path.as_str(), crate::handlers::api_docs);
                    }
                }
            });
        }
    }
}

/// A configured docs path, normalized to start with `/`. Empty or
/// whitespace/control-bearing values mean no route, rather than a
/// route the router cannot match.
fn normalize_docs_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        format!("/{trimmed}")
    })
}
