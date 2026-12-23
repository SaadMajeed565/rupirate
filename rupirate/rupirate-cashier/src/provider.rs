use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::middleware::{LimitBody, Throttle};

use crate::cashier::Cashier;
use crate::config::CashierConfig;

/// Entry point for the cashier package.
///
/// Install it in an application with:
///
/// ```no_run
/// use laravel::Application;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_cashier::CashierServiceProvider);
/// });
/// ```
///
/// It registers the [`Cashier`] service (provider client + config),
/// the webhook endpoints for the compiled-in providers
/// (`POST /stripe/webhook`, `POST /paddle/webhook`), and the
/// `cashier:*` commands. `CASHIER_PROVIDER` selects which provider
/// bills; a delivery for the other provider is rejected.
///
/// The webhook routes are throttled (120 requests a minute, their
/// own buckets, per client IP) so a flood costs one cache counter
/// per request instead of an HMAC and a parse each. Over-limit
/// requests get a 429, which the provider retries.
pub struct CashierServiceProvider;

impl ServiceProvider for CashierServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(Cashier::from_config(
                app.config().section::<CashierConfig>(),
            ))
        });

        app.routing().routes(|route| {
            #[cfg(feature = "stripe")]
            route
                .post("/stripe/webhook", crate::http::stripe_webhook)
                .middleware(LimitBody::bytes(5 * 1024 * 1024))
                .middleware(Throttle::per_minute(120).bucket("stripe-webhooks"));
            #[cfg(feature = "paddle")]
            route
                .post("/paddle/webhook", crate::http::paddle_webhook)
                .middleware(LimitBody::bytes(5 * 1024 * 1024))
                .middleware(Throttle::per_minute(120).bucket("paddle-webhooks"));
        });

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
}
