//! Live Redis store test. Runs only with the `redis` feature and
//! `SETTINGS_TEST_REDIS_URL` set to a reachable Redis server; with
//! the variable unset the test returns immediately, so the feature
//! suite stays green on machines without Redis.
#![cfg(feature = "redis")]

use laravel::Application;
use rupirate_settings::{Settings, SettingsServiceProvider};

fn create() -> Application {
    let url = std::env::var("SETTINGS_TEST_REDIS_URL")
        .unwrap_or_else(|_| "redis://127.0.0.1:16379".to_string());
    // A per-process prefix, so parallel runs never share settings.
    let prefix = format!("settings-test-{}", std::process::id());
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("REDIS_URL", url)
        .with_env("SETTINGS_DRIVER", "redis")
        .with_env("SETTINGS_REDIS_PREFIX", prefix)
        .with_env("SETTINGS_CACHE", "false")
        .with_providers(|providers| {
            providers.add(SettingsServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn redis_store_round_trips_and_locks(app: Application) {
    if std::env::var_os("SETTINGS_TEST_REDIS_URL").is_none() {
        return;
    }
    let settings = app.resolve::<Settings>().await;
    // Start clean in case a previous run with this pid left rows.
    settings.forget_with_prefix("site.").await.ok();
    settings.set("site.name", "Acme").await.unwrap();
    settings.set("site.users", 42).await.unwrap();
    assert_eq!(
        settings.get::<String>("site.name").await.unwrap(),
        Some("Acme".to_string())
    );
    assert_eq!(settings.all().await.unwrap().len(), 2);
    assert!(settings.lock("site.name").await.unwrap());
    assert!(settings.set("site.name", "Other").await.is_err());
    assert_eq!(settings.locked_keys().await.unwrap(), vec!["site.name"]);
    assert!(settings.unlock("site.name").await.unwrap());
    assert!(settings.forget("site.name").await.unwrap());
    assert!(!settings.forget("site.name").await.unwrap());
    assert!(!settings.lock("missing.key").await.unwrap());
    settings.forget("site.users").await.unwrap();
}
