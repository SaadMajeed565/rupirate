use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::view::minijinja;

use crate::config::MarkdownConfig;
use crate::engine::MarkdownEngine;
use crate::markdown::Markdown;

/// Entry point for the Markdown package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::markdown::MarkdownServiceProvider);
/// })
/// ```
///
/// The provider:
///
/// - discovers the [`MarkdownConfig`] section from the environment,
/// - registers one shared [`Markdown`] renderer built from it, for
///   injection in handlers,
/// - registers the `.md` view engine (unless
///   `MARKDOWN_VIEW_ENGINE=false`), so `view("about")` renders
///   `resources/views/about.md`,
/// - adds a `markdown` MiniJinja filter, so a template can render
///   a post body with `{{ post.body|markdown }}`,
/// - and validates the configuration at boot, so an unknown
///   `MARKDOWN_RAW_HTML` value fails startup instead of silently
///   changing the sanitization policy.
pub struct MarkdownServiceProvider;

impl ServiceProvider for MarkdownServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<MarkdownConfig>().clone();
        // An invalid value is reported at boot; until then fall
        // back to the safe defaults rather than panicking here.
        let options = config.options().unwrap_or_default();
        let markdown = Arc::new(Markdown::new(options));
        app.instance_as::<Markdown>(Arc::clone(&markdown));
        if config.view_engine {
            app.views()
                .engine("md", MarkdownEngine::new(Arc::clone(&markdown)));
        }
        app.views().minijinja(move |environment| {
            let markdown = Arc::clone(&markdown);
            environment.add_filter("markdown", move |value: String| {
                minijinja::Value::from_safe_string(markdown.render(&value))
            });
        });
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        if let Some(config) = app.config().get::<MarkdownConfig>() {
            config
                .options()
                .map_err(|error| laravel::Error::new(500, error))?;
        }
        Ok(())
    }
}
