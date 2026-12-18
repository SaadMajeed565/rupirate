use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::config::SuspiciousLoginConfig;
use crate::monitor::SuspiciousLoginMonitor;
use crate::suspicious_login::SuspiciousLogin;

// Laravel Rust 0.2: `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");

/// Entry point for the suspicious-login package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_suspicious_login::SuspiciousLoginServiceProvider);
/// })
/// ```
///
/// Then run `laravel migrate` for the `suspicious_login_attempts`
/// table, and call the monitor from your login handler (or use the
/// `attempt` / `login` helpers, which do the credential check through
/// the guard for you).
pub struct SuspiciousLoginServiceProvider;

impl ServiceProvider for SuspiciousLoginServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        // The lightweight sync service (in-memory known logins).
        app.singleton(|app| async move {
            Ok(SuspiciousLogin::new(
                app.config().section::<SuspiciousLoginConfig>(),
            ))
        });

        // The risk-scored monitor (database attempt history).
        app.singleton(|app| async move {
            let config = app.config().section::<SuspiciousLoginConfig>();
            config.validate().map_err(|err| laravel::Error::msg(err))?;
            let monitor = SuspiciousLoginMonitor::new(config);
            monitor
                .policy()
                .validate()
                .map_err(|err| laravel::Error::msg(err))?;
            Ok(monitor)
        });

        app.migrations().add(migrations());

        // Discovers the `#[command]` functions in this crate.
        app.discover(env!("CARGO_CRATE_NAME"));
    }
    /// Validate configuration at boot, so a typo fails startup
    /// instead of the first request. The monitor itself is not
    /// resolved here: an application may bind a customised monitor
    /// (locator, reputation, policy) and that binding must win.
    async fn boot(&self, app: &laravel::container::Container) -> laravel::Result<()> {
        let config = app.config().section::<SuspiciousLoginConfig>();
        config.validate().map_err(laravel::Error::msg)?;
        crate::policy::Policy::from_config(config)
            .validate()
            .map_err(laravel::Error::msg)
    }
}
