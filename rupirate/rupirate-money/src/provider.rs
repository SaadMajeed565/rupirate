use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::MoneyConfig;

/// Entry point for the money package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_money::MoneyServiceProvider);
/// })
/// ```
///
/// The provider registers the [`MoneyConfig`] so
/// [`MoneyRule::default_currency`](crate::MoneyRule::default_currency)
/// can read `MONEY_DEFAULT_CURRENCY`. Amounts, arithmetic, and
/// formatting work without the provider; only the rule's default
/// currency needs it. A bad currency code fails the boot with a
/// clear message instead of quietly rejecting every amount.
pub struct MoneyServiceProvider;

impl ServiceProvider for MoneyServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<MoneyConfig>();
        if let Err(error) = config.currency() {
            panic!("invalid money configuration: {error}");
        }
        app.instance_as::<MoneyConfig>(Arc::new(config.clone()));
    }
}
