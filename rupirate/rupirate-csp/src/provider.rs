use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::CspConfig;
use crate::policy::CspPolicy;

/// Entry point for the csp package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_csp::CspServiceProvider);
/// })
/// ```
///
/// Then attach the [`add_csp_headers`](crate::add_csp_headers)
/// middleware to the routes that should carry the policy. The
/// provider builds the configured policy (the `basic` preset unless
/// `CSP_PRESET` says otherwise) and registers it for that
/// middleware. A bad preset or report URI fails the boot with a
/// clear message instead of sending a broken header later.
pub struct CspServiceProvider;

impl ServiceProvider for CspServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<CspConfig>();
        let policy = policy_from_config(config)
            .unwrap_or_else(|error| panic!("invalid csp configuration: {error}"));
        app.instance_as::<CspPolicy>(Arc::new(policy));
    }
}

/// Build the configured policy. Split out of the provider so the
/// rules are testable without booting an application.
pub(crate) fn policy_from_config(config: &CspConfig) -> laravel::Result<CspPolicy> {
    // Validate the preset and report URI even when disabled, so a
    // bad value fails the boot now instead of the day someone
    // flips CSP_ENABLED back on.
    let mut policy = match config.preset.as_str() {
        "basic" => CspPolicy::basic(),
        "none" => CspPolicy::new(),
        other => {
            return Err(laravel::Error::msg(format!(
                "unknown CSP_PRESET `{other}`: use `basic` or `none`"
            )));
        }
    };
    if config.report_only {
        policy = policy.report_only();
    }
    if !config.report_uri.trim().is_empty() {
        policy.try_report_uri(config.report_uri.trim().to_owned())?;
    }
    policy.validate()?;
    if !config.enabled {
        return Ok(CspPolicy::new());
    }
    Ok(policy)
}
