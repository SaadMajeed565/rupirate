use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::PushConfig;
use crate::push::Push;
use crate::subscriptions::Subscriptions;

/// Entry point for the push notifications package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::push_notifications::PushServiceProvider);
/// })
/// ```
///
/// Set the credentials for the providers you send through
/// (`PUSH_FCM_*`, `PUSH_APNS_*`, `PUSH_VAPID_*`). The provider
/// discovers the [`PushConfig`] section, builds the [`Push`]
/// service with one driver per configured provider, and registers
/// an in-memory [`Subscriptions`] registry. A half-configured
/// provider fails the boot with the missing setting named. Replace
/// the registry with your own store by registering your
/// [`Subscriptions`] after this provider, or build the pieces by
/// hand outside an application.
pub struct PushServiceProvider;

impl ServiceProvider for PushServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<PushConfig>().clone();
        let push = config
            .push()
            .unwrap_or_else(|error| panic!("invalid push configuration: {error}"));
        app.instance_as::<Push>(Arc::new(push));
        app.instance_as::<Subscriptions>(Arc::new(Subscriptions::new()));
        app.instance_as::<PushConfig>(Arc::new(config));
    }
}
