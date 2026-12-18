//! The Laravel Rust service provider. Requires the `laravel`
//! feature.

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
#[cfg(feature = "receive")]
use laravel::http::middleware::{LimitBody, Throttle};

use crate::config::WebhookConfig;
#[cfg(feature = "receive")]
use crate::receive::WebhookReceiver;
#[cfg(feature = "receive")]
use crate::scheme::HARD_MAX_PAYLOAD_BYTES;
#[cfg(feature = "send")]
use crate::send::Webhooks;

/// Entry point for the webhook package in a Laravel Rust
/// application. One provider registers whichever directions are
/// enabled:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::webhook::WebhookServiceProvider);
/// })
/// ```
///
/// Then set `WEBHOOK_SECRET` (shared by both directions). With
/// `send`, inject `Webhooks` where you send. With `receive`,
/// register processors on the injected `WebhookReceiver` and
/// point senders at `POST /webhooks` (or your
/// `WEBHOOK_RECEIVE_PATH`): the route is registered without a
/// middleware group, so no CSRF token or session is involved, and
/// it is throttled (120 requests a minute per client IP, its own
/// bucket) so a flood costs one cache counter per request. The
/// framework body limit on the route is set to the configured
/// payload cap, so an oversized body is refused while it is read,
/// not after it is buffered. With no secret set, the endpoint
/// fails closed with a 500. A set-but-invalid secret or policy
/// fails the boot with a clear message instead of the first
/// delivery. With neither direction enabled the provider
/// registers nothing and boots as a no-op.
pub struct WebhookServiceProvider;

impl ServiceProvider for WebhookServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<WebhookConfig>().clone();
        #[cfg(feature = "send")]
        {
            let webhooks = config
                .webhooks()
                .unwrap_or_else(|error| panic!("invalid webhook configuration: {error}"));
            app.instance_as::<Webhooks>(std::sync::Arc::new(webhooks));
        }
        #[cfg(feature = "receive")]
        {
            let receiver = config
                .receiver()
                .unwrap_or_else(|error| panic!("invalid webhook configuration: {error}"));
            let path = config
                .endpoint_path()
                .unwrap_or_else(|error| panic!("invalid webhook configuration: {error}"));
            let route_enabled = config.receive_route_enabled;
            let body_limit = config.receive_max_payload_bytes.min(HARD_MAX_PAYLOAD_BYTES);
            app.instance_as::<WebhookReceiver>(std::sync::Arc::new(receiver));
            if route_enabled {
                app.routing().routes(move |route| {
                    route
                        .post(&path, crate::receive::http::receive)
                        .middleware(Throttle::per_minute(120).bucket("webhook"))
                        .middleware(LimitBody::bytes(body_limit));
                });
            }
        }
        #[cfg(not(any(feature = "send", feature = "receive")))]
        let _ = &config;
    }
}
