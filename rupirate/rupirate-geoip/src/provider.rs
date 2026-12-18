use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::GeoIpConfig;
use crate::geoip::GeoIp;

/// Entry point for the geoip package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::geoip::GeoIpServiceProvider);
/// })
/// ```
///
/// Then set `GEOIP_DRIVER` (`maxmind`, `ip-api`, `ipinfo`, or
/// `ipapi`) and the driver's key or database path. The provider
/// discovers the `GEOIP_*` configuration and registers one
/// [`GeoIp`] for handlers to inject. A named driver with a missing
/// database or malformed key fails the boot with a clear message;
/// with no driver set the application boots and lookups fail
/// closed, while the fail-open `locate` answers the fallback.
pub struct GeoIpServiceProvider;

impl ServiceProvider for GeoIpServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<GeoIpConfig>().clone();
        match GeoIp::from_config(&config) {
            Ok(geoip) => {
                app.instance_as::<GeoIp>(Arc::new(geoip));
            }
            Err(error) => panic!("invalid geoip configuration: {error}"),
        }
        app.instance_as::<GeoIpConfig>(Arc::new(config));
    }
}
