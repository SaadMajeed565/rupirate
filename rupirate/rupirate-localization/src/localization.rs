//! The assembled service: one allowlist shared by negotiation,
//! routing, and translation.

use crate::catalog::{Catalog, Translator};
use crate::config::LocalizationConfig;
use crate::error::{truncate, LocalizationError, LocalizationResult};
use crate::locale::{parse_locale_list, Locale};
use crate::negotiator::LocaleNegotiator;
use crate::routes::LocalizedRoutes;

/// The localization service the provider registers and the
/// middleware injects.
///
/// It holds the three concept services over one supported-locale
/// allowlist, so the locales a URL can name, the locales
/// negotiation can choose, and the locales alternates advertise
/// can never drift apart:
///
/// - [`Localization::negotiator`] chooses the current locale.
/// - [`Localization::routes`] builds localized URLs and
///   alternates.
/// - [`Localization::translator`] looks messages up, once you add
///   catalogs with [`Localization::add_catalog`].
#[derive(Debug, Clone)]
pub struct Localization {
    negotiator: LocaleNegotiator,
    routes: LocalizedRoutes,
    translator: Translator,
    cookie: Option<String>,
}

impl Localization {
    /// Build from supported locales and a default, with the
    /// default also as the message fallback and the `locale`
    /// cookie on.
    pub fn new(supported: Vec<Locale>, default: Locale) -> LocalizationResult<Self> {
        let negotiator = LocaleNegotiator::new(supported, default.clone())?;
        let routes = LocalizedRoutes::from_negotiator(negotiator.clone());
        Ok(Self {
            negotiator,
            routes,
            translator: Translator::new(default),
            cookie: Some("locale".to_owned()),
        })
    }

    /// Build from the config section, as the provider does. A bad
    /// list, a default outside the list, or a bad fallback is a
    /// configuration error here, at startup.
    pub fn from_config(config: &LocalizationConfig) -> LocalizationResult<Self> {
        // Empty default/supported inherit the framework app
        // locale in the provider; a direct caller passing empties
        // gets `en`, the framework default.
        let default_raw = if config.default.trim().is_empty() {
            "en"
        } else {
            config.default.trim()
        };
        let supported = if config.supported.trim().is_empty() {
            parse_locale_list(default_raw)?
        } else {
            parse_locale_list(&config.supported)?
        };
        let default = Locale::parse(default_raw).map_err(|_| {
            LocalizationError::InvalidConfiguration(format!(
                "`{}` is not a valid default locale",
                truncate(default_raw)
            ))
        })?;
        let fallback = if config.fallback.trim().is_empty() {
            default.clone()
        } else {
            Locale::parse(config.fallback.trim()).map_err(|_| {
                LocalizationError::InvalidConfiguration(format!(
                    "`{}` is not a valid fallback locale",
                    truncate(config.fallback.trim())
                ))
            })?
        };
        let cookie = config.cookie.trim();
        let cookie = if cookie.is_empty() {
            None
        } else if cookie
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            && cookie.len() <= 64
        {
            Some(cookie.to_owned())
        } else {
            return Err(LocalizationError::InvalidConfiguration(format!(
                "`{}` is not a valid cookie name",
                truncate(cookie)
            )));
        };
        let negotiator = LocaleNegotiator::new(supported, default)?;
        let routes = LocalizedRoutes::from_negotiator(negotiator.clone())
            .hide_default_locale(config.hide_default_locale);
        Ok(Self {
            negotiator,
            routes,
            translator: Translator::new(fallback),
            cookie,
        })
    }

    /// Hide the default locale's URL prefix. See
    /// [`LocalizedRoutes::hide_default_locale`].
    pub fn hide_default_locale(mut self, hide: bool) -> Self {
        self.routes = self.routes.hide_default_locale(hide);
        self
    }

    /// The cookie name that remembers the locale, or `None` when
    /// the cookie source is disabled.
    pub fn cookie_name(&self) -> Option<&str> {
        self.cookie.as_deref()
    }

    /// Set or disable the locale cookie.
    pub fn cookie(mut self, name: Option<String>) -> Self {
        // Same validation as the config path: the name is written
        // into a Set-Cookie header, so an unvalidated name is a
        // header-injection primitive. Invalid disables the cookie.
        self.cookie = name.filter(|name| {
            !name.is_empty()
                && name.len() <= 64
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        });
        self
    }

    /// Add a message catalog for one locale.
    pub fn add_catalog(&mut self, locale: Locale, catalog: Catalog) -> &mut Self {
        self.translator.add_catalog(locale, catalog);
        self
    }

    /// The negotiator: path, cookie, and header to a locale.
    pub fn negotiator(&self) -> &LocaleNegotiator {
        &self.negotiator
    }

    /// Localized URL generation and alternates.
    pub fn routes(&self) -> &LocalizedRoutes {
        &self.routes
    }

    /// Message lookup with fallback.
    pub fn translator(&self) -> &Translator {
        &self.translator
    }

    /// The supported locales, in configured order.
    pub fn supported(&self) -> &[Locale] {
        self.negotiator.supported()
    }

    /// The default locale.
    pub fn default_locale(&self) -> &Locale {
        self.negotiator.default_locale()
    }
}
