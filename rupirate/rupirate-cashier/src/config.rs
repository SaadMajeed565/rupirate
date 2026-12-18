use laravel::config::Section;

/// Which billing provider a [`Cashier`](crate::Cashier) talks to.
///
/// Stripe is the default and the historical provider. Paddle is a
/// merchant of record: it is the legal seller, so it calculates,
/// collects, and remits sales tax and VAT, and it issues the
/// invoices. The concept classes (`customers()`, `subscriptions()`,
/// `checkout()`, `portal()`, `invoices()`, `webhooks()`) are the
/// same either way; the places where the two models genuinely
/// differ are called out per method and in DOCUMENTATION.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BillingProvider {
    /// Stripe (`STRIPE_SECRET`, `POST /stripe/webhook`).
    #[default]
    Stripe,
    /// Paddle Billing (`PADDLE_API_KEY`, `POST /paddle/webhook`).
    /// Requires the crate's `paddle` feature.
    Paddle,
}

impl BillingProvider {
    /// The provider's name, as used in `CASHIER_PROVIDER` and logs.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Stripe => "stripe",
            Self::Paddle => "paddle",
        }
    }

    /// Parse a provider name (`stripe` or `paddle`, any case).
    /// Anything else is `None`, so a typo fails loudly instead of
    /// silently billing through the wrong provider.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "stripe" => Some(Self::Stripe),
            "paddle" => Some(Self::Paddle),
            _ => None,
        }
    }
}

impl std::fmt::Display for BillingProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Configuration for the cashier package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
///
/// Building one by hand: the struct gained fields in 0.5.0, so use
/// `..Default::default()` for the ones you do not set.
#[derive(Clone, Section)]
pub struct CashierConfig {
    /// Which provider bills: `stripe` (the default) or `paddle`.
    /// Selecting `paddle` requires the crate's `paddle` feature;
    /// selecting a provider whose feature is not compiled in makes
    /// every billing call fail with a clear error instead of
    /// silently using the other provider.
    #[env("CASHIER_PROVIDER", default = "stripe")]
    pub provider: String,

    /// The Stripe secret key (`sk_test_...` / `sk_live_...`). Keep it out of
    /// source: set `STRIPE_SECRET` in the environment.
    #[env("STRIPE_SECRET", default = "")]
    pub secret_key: String,

    /// The Stripe webhook endpoint secret (`whsec_...`), for verifying the
    /// `Stripe-Signature` header on incoming webhooks.
    #[env("STRIPE_WEBHOOK_SECRET", default = "")]
    pub webhook_secret: String,

    /// The Paddle API key (`pdl_live_apikey_...` /
    /// `pdl_sdbx_apikey_...`). Keep it out of source: set
    /// `PADDLE_API_KEY` in the environment. A sandbox key only works
    /// against the sandbox API, and a live key only against live.
    #[env("PADDLE_API_KEY", default = "")]
    pub paddle_api_key: String,

    /// The Paddle notification destination secret (`pdl_ntfset_...`),
    /// for verifying the `Paddle-Signature` header on incoming
    /// webhooks. Each destination has its own secret.
    #[env("PADDLE_WEBHOOK_SECRET", default = "")]
    pub paddle_webhook_secret: String,

    /// Whether Paddle calls go to the sandbox API
    /// (`sandbox-api.paddle.com`) instead of live (`api.paddle.com`).
    #[env("PADDLE_SANDBOX", default = false)]
    pub paddle_sandbox: bool,

    /// The default currency for prices and invoices, as a three-letter code.
    #[env("CASHIER_CURRENCY", default = "usd")]
    pub currency: String,

    /// How old a Stripe webhook's timestamp may be, in seconds, before its
    /// signature is rejected (Stripe's own default is 300).
    #[env("CASHIER_WEBHOOK_TOLERANCE", default = 300)]
    pub webhook_tolerance: u64,

    /// How old a Paddle webhook's timestamp may be, in seconds, before
    /// its signature is rejected. Paddle's SDKs default to 5 seconds;
    /// raise it only if your server clock cannot stay in sync. The
    /// event-id deduplication still absorbs replays inside the window.
    #[env("PADDLE_WEBHOOK_TOLERANCE", default = 5)]
    pub paddle_webhook_tolerance: u64,
}

impl CashierConfig {
    /// The selected provider, or an error naming the bad value when
    /// `CASHIER_PROVIDER` is neither `stripe` nor `paddle`.
    pub fn billing_provider(&self) -> laravel::Result<BillingProvider> {
        BillingProvider::parse(&self.provider).ok_or_else(|| {
            laravel::Error::msg(format!(
                "CASHIER_PROVIDER must be `stripe` or `paddle`, got {:?}",
                self.provider
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_names_parse_and_reject_typos() {
        assert_eq!(
            BillingProvider::parse("stripe"),
            Some(BillingProvider::Stripe)
        );
        assert_eq!(
            BillingProvider::parse(" Paddle "),
            Some(BillingProvider::Paddle)
        );
        assert_eq!(BillingProvider::parse("paddel"), None);
        assert_eq!(BillingProvider::parse(""), None);
        assert_eq!(BillingProvider::default(), BillingProvider::Stripe);
    }

    #[test]
    fn default_config_is_stripe_with_documented_defaults() {
        // The `Section` derive supplies `Default` from the env
        // defaults, so `..Default::default()` in a struct literal
        // means the documented defaults, not empty strings.
        let config = CashierConfig::default();
        assert_eq!(config.provider, "stripe");
        assert_eq!(config.currency, "usd");
        assert_eq!(config.webhook_tolerance, 300);
        assert_eq!(config.paddle_webhook_tolerance, 5);
        assert!(!config.paddle_sandbox);
        assert!(config.secret_key.is_empty());
        assert!(config.paddle_api_key.is_empty());
    }

    #[test]
    fn a_bad_provider_name_is_a_clear_error() {
        let config = CashierConfig {
            provider: "braintree".to_string(),
            ..Default::default()
        };
        let error = config.billing_provider().unwrap_err();
        assert!(error.to_string().contains("braintree"));
    }
}
