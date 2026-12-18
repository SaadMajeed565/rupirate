use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
#[cfg(feature = "honeypot")]
use laravel::view::minijinja;

use crate::captcha::Captcha;
use crate::config::CaptchaConfig;
#[cfg(feature = "honeypot")]
use crate::honeypot::{Honeypot, HoneypotConfig};

/// Entry point for the captcha package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_captcha::CaptchaServiceProvider);
/// })
/// ```
///
/// Set `CAPTCHA_PROVIDER` (`recaptcha`, `turnstile`, or
/// `hcaptcha`) and `CAPTCHA_SECRET` in the environment. The
/// provider builds the [`Captcha`] service and registers it for
/// the validation rule, the middleware, and your own handlers. A
/// half-configured captcha (a provider with no secret, an unknown
/// provider, a bad minimum score) fails the boot with a clear
/// message. With no provider configured the application boots and
/// captcha fails closed where it is used.
///
/// With the `honeypot` feature, the same provider also builds one
/// [`Honeypot`](crate::honeypot::Honeypot) for the whole application
/// from the `HONEYPOT_*` environment and shares it between the
/// injected service and the `honeypot_fields()` MiniJinja helper, so
/// a token rendered in a view always validates in the middleware —
/// even when no `HONEYPOT_SECRET` is set and the secret is random
/// per process. A bad honeypot field name or scope fails the boot
/// with a clear message instead of silently accepting spam.
pub struct CaptchaServiceProvider;

impl ServiceProvider for CaptchaServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<CaptchaConfig>().clone();
        match Captcha::from_config(&config) {
            Ok(Some(captcha)) => {
                app.instance_as::<Captcha>(Arc::new(captcha));
            }
            Ok(None) => {}
            Err(error) => panic!("invalid captcha configuration: {error}"),
        }
        app.instance_as::<CaptchaConfig>(Arc::new(config));
        #[cfg(feature = "honeypot")]
        register_honeypot(app);
    }
}

/// Register the honeypot service and its template helper. One shared
/// instance, so rendering and validation always agree on the secret.
#[cfg(feature = "honeypot")]
fn register_honeypot(app: &mut Registrar) {
    let honeypot = Arc::new(Honeypot::new(app.config().section::<HoneypotConfig>()));
    app.instance_as::<Honeypot>(Arc::clone(&honeypot));
    app.views().minijinja(move |environment| {
        let honeypot = Arc::clone(&honeypot);
        environment.add_function("honeypot_fields", move || {
            minijinja::Value::from_safe_string(honeypot.render())
        });
    });
}
