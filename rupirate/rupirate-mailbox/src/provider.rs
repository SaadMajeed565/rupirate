use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::middleware::{LimitBody, Throttle};

use crate::config::MailboxConfig;
use crate::http::ConfiguredDriver;
use crate::mailbox::Mailbox;
use crate::request::HARD_MAX_PAYLOAD_BYTES;

/// Entry point for the mailbox package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::mailbox::MailboxServiceProvider);
/// })
/// ```
///
/// Set `MAILBOX_PROVIDER` and its credentials in the
/// environment, register routes on the injected [`Mailbox`]
/// where your application boots, and point the provider's
/// inbound webhook at `POST /mailbox/inbound` (or your
/// `MAILBOX_PATH`). The route is registered without a middleware
/// group, so no CSRF token or session is involved, and it is
/// throttled (120 requests a minute per client IP, its own
/// bucket) so a flood costs one cache counter per request. The
/// framework body limit on the route is set to the configured
/// payload cap, so an oversized body is refused while it is
/// read, not after it is buffered.
///
/// A half-configured mailbox (a provider with no secret, an
/// unknown provider) fails the boot with a clear message. With
/// no provider configured the endpoint fails closed with a 500.
pub struct MailboxServiceProvider;

impl ServiceProvider for MailboxServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<MailboxConfig>().clone();
        let driver = config
            .driver()
            .unwrap_or_else(|error| panic!("invalid mailbox configuration: {error}"));
        let path = config
            .endpoint_path()
            .unwrap_or_else(|error| panic!("invalid mailbox configuration: {error}"));
        let route_enabled = config.route_enabled;
        let limits = config.limits();
        let body_limit = limits.max_payload_bytes.min(HARD_MAX_PAYLOAD_BYTES);
        app.instance_as::<Mailbox>(Arc::new(Mailbox::new().with_limits(limits)));
        app.instance_as::<ConfiguredDriver>(Arc::new(ConfiguredDriver(driver)));
        app.instance_as::<MailboxConfig>(Arc::new(config));
        if route_enabled {
            app.routing().routes(move |route| {
                route
                    .post(&path, crate::http::receive)
                    .middleware(Throttle::per_minute(120).bucket("mailbox"))
                    .middleware(LimitBody::bytes(body_limit));
            });
        }
    }
}
