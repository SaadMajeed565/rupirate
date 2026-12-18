use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::NewsletterConfig;
use crate::newsletter::Newsletter;

/// Entry point for the newsletter package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::newsletter::NewsletterServiceProvider);
/// })
/// ```
///
/// Set `NEWSLETTER_PROVIDER` (`mailchimp`, `mailerlite`, `brevo`,
/// or `mailcoach`), `NEWSLETTER_API_KEY`, and usually
/// `NEWSLETTER_LIST` in the environment. The provider builds the
/// [`Newsletter`] service and registers it for your handlers. A
/// half-configured newsletter (a provider with no key, an unknown
/// provider, a malformed endpoint) fails the boot with a clear
/// message. With no provider configured the application boots and
/// no newsletter service is registered.
pub struct NewsletterServiceProvider;

impl ServiceProvider for NewsletterServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<NewsletterConfig>().clone();
        match Newsletter::from_config(&config) {
            Ok(Some(newsletter)) => {
                app.instance_as::<Newsletter>(Arc::new(newsletter));
            }
            Ok(None) => {}
            Err(error) => panic!("invalid newsletter configuration: {error}"),
        }
        app.instance_as::<NewsletterConfig>(Arc::new(config));
    }
}
