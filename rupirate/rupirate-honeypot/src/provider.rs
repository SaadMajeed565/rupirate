use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::view::minijinja;

use crate::config::HoneypotConfig;
use crate::honeypot::Honeypot;

/// Entry point for the honeypot package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_honeypot::HoneypotServiceProvider);
/// })
/// ```
///
/// Then include `honeypot.render()` in your forms (or
/// `{{ honeypot_fields() }}` in a MiniJinja template) and attach the
/// `validate_honeypot` middleware to the routes that accept them.
///
/// The provider builds one `Honeypot` for the whole application and
/// shares it between the injected service and the template helper, so
/// a token rendered in a view always validates in the middleware —
/// even when no `HONEYPOT_SECRET` is set and the secret is random per
/// process. A bad field name or scope fails the boot with a clear
/// message instead of silently accepting spam.
pub struct HoneypotServiceProvider;

impl ServiceProvider for HoneypotServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let honeypot = Arc::new(Honeypot::new(app.config().section::<HoneypotConfig>()));
        app.instance_as::<Honeypot>(Arc::clone(&honeypot));
        app.views().minijinja(move |environment| {
            let honeypot = Arc::clone(&honeypot);
            environment.add_function("honeypot_fields", move || {
                minijinja::Value::from_safe_string(honeypot.render())
            });
        });
    }
}
