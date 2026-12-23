use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::LocalizationConfig;
use crate::localization::Localization;
#[cfg(feature = "translatable")]
use crate::translatable::options::TranslationDefaults;

/// Entry point for the localization package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_localization::LocalizationServiceProvider);
/// })
/// ```
///
/// The provider builds the [`Localization`] service from
/// [`LocalizationConfig`] and registers it for the
/// [`detect_locale`](crate::detect_locale) middleware. A bad
/// supported list or a default outside it fails the boot with a
/// clear message. Message catalogs are added in code with
/// [`Localization::add_catalog`]; configuration names locales, it
/// does not carry translations.
///
/// With the `translatable` feature it also registers the
/// `TranslationDefaults` service from the same configuration.
/// Models need no registration and no migrations from this
/// package: a model implements `Translatable` and stores each
/// translated field in its own JSON column, which the
/// application's migration creates.
pub struct LocalizationServiceProvider;

impl ServiceProvider for LocalizationServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        // Inherit the framework app locale (Laravel Rust 0.5
        // APP_LOCALE / APP_FALLBACK_LOCALE) wherever the package
        // settings are empty, so framework mail/lang and this
        // package do not split-brain on language.
        let mut config = app.config().section::<LocalizationConfig>().clone();
        if config.default.trim().is_empty() {
            config.default = app.config().app.locale.clone();
        }
        if config.supported.trim().is_empty() {
            config.supported = config.default.clone();
        }
        if config.fallback.trim().is_empty() {
            config.fallback = app.config().app.fallback_locale.clone();
        }
        let localization = Localization::from_config(&config)
            .unwrap_or_else(|error| panic!("invalid localization configuration: {error}"));
        app.instance_as::<Localization>(Arc::new(localization));
        #[cfg(feature = "translatable")]
        app.singleton(|app| async move {
            let config = app.config().section::<LocalizationConfig>();
            Ok(TranslationDefaults::from_config(config))
        });
    }
}
