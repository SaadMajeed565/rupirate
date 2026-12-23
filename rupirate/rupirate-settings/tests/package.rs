use laravel::event::Event;
use laravel::testing::MakesConsoleRequests;
use laravel::Application;
use rupirate_settings::{
    events::{SettingsDeleted, SettingsLoaded, SettingsSaved},
    Settings, SettingsConfig, SettingsGroup, SettingsServiceProvider,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Minimal test application: testing env, an in-memory SQLite database
/// (migrated fresh per test), and the settings provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SettingsServiceProvider);
        })
        .create()
}

static SAVED_SEEN: AtomicUsize = AtomicUsize::new(0);
static DELETED_SEEN: AtomicUsize = AtomicUsize::new(0);
static LOADED_SEEN: AtomicUsize = AtomicUsize::new(0);
static LAST_LOADED_FROM_CACHE: AtomicBool = AtomicBool::new(false);

async fn count_saved(_event: Event<SettingsSaved>) {
    SAVED_SEEN.fetch_add(1, Ordering::SeqCst);
}

async fn count_deleted(_event: Event<SettingsDeleted>) {
    DELETED_SEEN.fetch_add(1, Ordering::SeqCst);
}

async fn count_loaded(event: Event<SettingsLoaded>) {
    LOADED_SEEN.fetch_add(1, Ordering::SeqCst);
    LAST_LOADED_FROM_CACHE.store(event.from_cache, Ordering::SeqCst);
}

/// Test application with listeners for the settings events.
fn create_with_listener() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SettingsServiceProvider);
        })
        .with_events(|events, _| {
            events.listen(count_saved);
            events.listen(count_deleted);
            events.listen(count_loaded);
        })
        .create()
}

/// Test application with a 1-second cache TTL, to prove the
/// `SETTINGS_CACHE_TTL` env var reaches the service through the
/// provider.
fn create_with_ttl() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SETTINGS_CACHE_TTL", "1")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SettingsServiceProvider);
        })
        .create()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
struct MailSettings {
    from: String,
    host: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
struct GeneralSettings {
    site_name: String,
    site_active: bool,
    mail: MailSettings,
}

impl SettingsGroup for GeneralSettings {
    fn group() -> &'static str {
        "general"
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct MailFrom {
    name: String,
    address: String,
}

#[laravel::test(app = create)]
async fn settings_round_trip_typed_values(app: Application) {
    let settings = app.resolve::<Settings>().await;

    settings.set("site.name", "Acme").await.unwrap();
    settings.set("site.users", 42).await.unwrap();
    settings.set("site.open", true).await.unwrap();
    settings
        .set(
            "mail.from",
            MailFrom {
                name: "Acme".into(),
                address: "hi@acme.test".into(),
            },
        )
        .await
        .unwrap();

    assert_eq!(
        settings.get::<String>("site.name").await.unwrap(),
        Some("Acme".to_owned())
    );
    assert_eq!(settings.get::<i64>("site.users").await.unwrap(), Some(42));
    assert_eq!(settings.get::<bool>("site.open").await.unwrap(), Some(true));
    assert_eq!(
        settings.get::<MailFrom>("mail.from").await.unwrap(),
        Some(MailFrom {
            name: "Acme".into(),
            address: "hi@acme.test".into()
        })
    );
    assert_eq!(settings.get::<String>("missing").await.unwrap(), None);
    assert_eq!(
        settings
            .get_or("missing", "fallback".to_owned())
            .await
            .unwrap(),
        "fallback"
    );
    assert!(settings.has("site.name").await.unwrap());
    assert!(!settings.has("missing").await.unwrap());
}

#[laravel::test(app = create)]
async fn settings_forget_and_prefix(app: Application) {
    let settings = app.resolve::<Settings>().await;

    settings.set("mail.from", "a@example.com").await.unwrap();
    settings.set("mail.host", "smtp").await.unwrap();
    settings.set("site.name", "Acme").await.unwrap();

    assert!(settings.forget("mail.from").await.unwrap());
    assert!(!settings.forget("mail.from").await.unwrap());

    let mail = settings.all_with_prefix("mail.").await.unwrap();
    assert_eq!(mail.len(), 1);
    assert!(mail.contains_key("mail.host"));

    assert_eq!(settings.forget_with_prefix("mail.").await.unwrap(), 1);
    assert_eq!(settings.all().await.unwrap().len(), 1);
}

#[laravel::test(app = create)]
async fn settings_wrong_type_and_bad_key_are_errors(app: Application) {
    let settings = app.resolve::<Settings>().await;

    settings.set("n", 7).await.unwrap();
    assert!(settings.get::<String>("n").await.is_err());
    assert!(settings.set("bad key", 1).await.is_err());
    assert!(settings.get::<String>("bad key").await.is_err());
}

#[laravel::test(app = create)]
async fn settings_cache_stays_fresh(app: Application) {
    let settings = app.resolve::<Settings>().await;

    settings.set("k", "v1").await.unwrap();
    assert_eq!(settings.all().await.unwrap().len(), 1);
    settings.set("k", "v2").await.unwrap();
    assert_eq!(
        settings.get::<String>("k").await.unwrap(),
        Some("v2".to_owned())
    );
    settings.clear_cache();
    assert_eq!(
        settings.get::<String>("k").await.unwrap(),
        Some("v2".to_owned())
    );
}

#[laravel::test(app = create)]
async fn settings_commands_work(app: Application) {
    app.command("settings:set site.name Acme")
        .await
        .assert_successful()
        .assert_error_output_contains("Setting `site.name` stored.");
    app.command("settings:set site.users 42")
        .await
        .assert_successful();
    app.command("settings:get site.name")
        .await
        .assert_successful()
        .assert_output_contains("\"Acme\"");
    app.command("settings:get site.users")
        .await
        .assert_successful()
        .assert_output_contains("42");
    app.command("settings:list")
        .await
        .assert_successful()
        .assert_output_contains("site.name = \"Acme\"");
    app.command("settings:forget site.users")
        .await
        .assert_successful()
        .assert_error_output_contains("Setting `site.users` deleted.");
    app.command("settings:get site.users")
        .await
        .assert_successful()
        .assert_error_output_contains("Setting `site.users` is not set.");
}

#[laravel::test(app = create)]
async fn settings_groups_round_trip(app: Application) {
    let settings = app.resolve::<Settings>().await;

    // Defaults before anything is stored.
    let group = settings.load_group::<GeneralSettings>().await.unwrap();
    assert_eq!(group, GeneralSettings::default());

    let mut saved = GeneralSettings {
        site_name: "Acme".into(),
        site_active: true,
        mail: MailSettings {
            from: "hi@acme.test".into(),
            host: "smtp".into(),
        },
    };
    settings.save_group(&saved).await.unwrap();
    assert_eq!(
        settings.load_group::<GeneralSettings>().await.unwrap(),
        saved
    );

    // A single key set by hand overlays into the matching field.
    settings.set("general.site_name", "Other").await.unwrap();
    saved.site_name = "Other".into();
    assert_eq!(
        settings.load_group::<GeneralSettings>().await.unwrap(),
        saved
    );

    // A leaf key overlays into a nested field.
    settings.set("general.mail.host", "relay").await.unwrap();
    saved.mail.host = "relay".into();
    assert_eq!(
        settings.load_group::<GeneralSettings>().await.unwrap(),
        saved
    );

    assert_eq!(settings.forget_group::<GeneralSettings>().await.unwrap(), 4);
    assert_eq!(
        settings.load_group::<GeneralSettings>().await.unwrap(),
        GeneralSettings::default()
    );
}

#[laravel::test(app = create)]
async fn settings_groups_wrong_type_fails_without_echoing_value(app: Application) {
    let settings = app.resolve::<Settings>().await;
    let secret = "super-secret-token-9f3c";
    settings.set("general.site_active", secret).await.unwrap();
    let err = settings
        .load_group::<GeneralSettings>()
        .await
        .expect_err("wrong-typed field must fail the load");
    let message = err.to_string();
    assert!(!message.contains(secret));
    assert!(message.contains("general"));
}

#[laravel::test(app = create)]
async fn settings_migrator_flows(app: Application) {
    let settings = app.resolve::<Settings>().await;
    let migrator = settings.migrator();

    migrator.add("general.site_name", "Acme").await.unwrap();
    assert!(migrator.add("general.site_name", "Again").await.is_err());
    assert_eq!(
        settings.get::<String>("general.site_name").await.unwrap(),
        Some("Acme".to_owned())
    );

    migrator
        .update("general.site_name", |_| serde_json::json!("Renamed"))
        .await
        .unwrap();
    assert!(migrator
        .update("general.missing", |value| value)
        .await
        .is_err());
    assert!(migrator
        .rename("general.missing", "general.x")
        .await
        .is_err());

    migrator
        .rename("general.site_name", "general.name")
        .await
        .unwrap();
    assert_eq!(
        settings.get::<String>("general.name").await.unwrap(),
        Some("Renamed".to_owned())
    );
    assert!(!settings.has("general.site_name").await.unwrap());
    // Renaming onto itself is a no-op that keeps the value, and
    // renaming onto an existing key refuses instead of overwriting.
    migrator
        .rename("general.name", "general.name")
        .await
        .unwrap();
    assert_eq!(
        settings.get::<String>("general.name").await.unwrap(),
        Some("Renamed".to_owned())
    );
    migrator.add("general.other", "Other").await.unwrap();
    assert!(migrator
        .rename("general.other", "general.name")
        .await
        .is_err());
    assert_eq!(
        settings.get::<String>("general.name").await.unwrap(),
        Some("Renamed".to_owned())
    );

    migrator.add("general.users", 41).await.unwrap();
    migrator
        .update_typed::<i64>("general.users", |n| n + 1)
        .await
        .unwrap();
    assert_eq!(
        settings.get::<i64>("general.users").await.unwrap(),
        Some(42)
    );

    let group = migrator.in_group("blog").unwrap();
    group.add("title", "My Blog").await.unwrap();
    group.rename("title", "name").await.unwrap();
    assert_eq!(
        settings.get::<String>("blog.name").await.unwrap(),
        Some("My Blog".to_owned())
    );
    assert!(migrator.in_group("bad group").is_err());
    assert!(migrator.in_group("a.b").is_err());
    assert!(!group.delete("missing").await.unwrap());

    assert!(migrator.delete("blog.name").await.unwrap());
    assert!(!settings.has("blog.name").await.unwrap());
}

#[laravel::test(app = create)]
async fn settings_migrator_encrypts_and_decrypts(app: Application) {
    let settings = app.resolve::<Settings>().await;
    let migrator = settings.migrator();

    migrator.add("api.key", "plain-key").await.unwrap();
    migrator.encrypt("api.key").await.unwrap();
    assert!(settings.is_encrypted("api.key").await.unwrap());
    assert!(migrator.encrypt("api.key").await.is_err());
    assert_eq!(
        settings.get_encrypted::<String>("api.key").await.unwrap(),
        Some("plain-key".to_owned())
    );

    migrator.decrypt("api.key").await.unwrap();
    assert!(!settings.is_encrypted("api.key").await.unwrap());
    assert!(migrator.decrypt("api.key").await.is_err());
    assert_eq!(
        settings.get::<String>("api.key").await.unwrap(),
        Some("plain-key".to_owned())
    );

    migrator
        .add_encrypted("api.token", "tok-123")
        .await
        .unwrap();
    assert!(settings.is_encrypted("api.token").await.unwrap());
    migrator
        .update_encrypted::<String>("api.token", |_| "tok-456".to_owned())
        .await
        .unwrap();
    assert_eq!(
        settings.get_encrypted::<String>("api.token").await.unwrap(),
        Some("tok-456".to_owned())
    );
}

#[laravel::test(app = create)]
async fn settings_locking_database_backed(app: Application) {
    let settings = app.resolve::<Settings>().await;

    settings.set("site.name", "Acme").await.unwrap();
    settings.set("site.other", "kept").await.unwrap();
    assert!(!settings.is_locked("site.name").await.unwrap());
    assert!(settings.locked_keys().await.unwrap().is_empty());

    assert!(settings.lock("site.name").await.unwrap());
    assert!(settings.is_locked("site.name").await.unwrap());
    assert_eq!(settings.locked_keys().await.unwrap(), vec!["site.name"]);

    assert!(settings.set("site.name", "Other").await.is_err());
    assert!(settings.forget("site.name").await.is_err());
    assert!(settings.forget_with_prefix("site.").await.is_err());
    assert!(settings
        .migrator()
        .update("site.name", |value| value)
        .await
        .is_err());
    assert_eq!(
        settings.get::<String>("site.name").await.unwrap(),
        Some("Acme".to_owned())
    );
    assert!(settings.has("site.other").await.unwrap());

    // A group save skips locked fields and saves the rest.
    let group = GeneralSettings {
        site_name: "Changed".into(),
        site_active: true,
        mail: MailSettings::default(),
    };
    settings.set("general.site_name", "Locked").await.unwrap();
    settings.lock("general.site_name").await.unwrap();
    settings.save_group(&group).await.unwrap();
    assert_eq!(
        settings.get::<String>("general.site_name").await.unwrap(),
        Some("Locked".to_owned())
    );
    assert!(settings
        .get::<bool>("general.site_active")
        .await
        .unwrap()
        .unwrap());

    assert!(settings.unlock("site.name").await.unwrap());
    assert!(settings.set("site.name", "Other").await.is_ok());
    assert_eq!(
        settings.get::<String>("site.name").await.unwrap(),
        Some("Other".to_owned())
    );
}

#[laravel::test(app = create)]
async fn settings_encryption_round_trip(app: Application) {
    let settings = app.resolve::<Settings>().await;
    let secret = "super-secret-token-9f3c";

    settings.set_encrypted("auth.token", secret).await.unwrap();
    assert!(settings.is_encrypted("auth.token").await.unwrap());

    // The raw value is a marker object, never plaintext.
    let raw = settings.get_raw("auth.token").await.unwrap().unwrap();
    assert!(!raw.to_string().contains(secret));
    assert!(raw.get("__rupirate_encrypted").is_some());

    // `all` never leaks plaintext either.
    let all = settings.all().await.unwrap();
    assert!(all
        .values()
        .all(|value| !value.to_string().contains(secret)));

    // A plain read fails with a type error, not the secret.
    let err = settings
        .get::<String>("auth.token")
        .await
        .expect_err("plain read of an encrypted key must fail");
    assert!(!err.to_string().contains(secret));

    assert_eq!(
        settings
            .get_encrypted::<String>("auth.token")
            .await
            .unwrap(),
        Some(secret.to_owned())
    );
    assert_eq!(
        settings.get_encrypted::<String>("missing").await.unwrap(),
        None
    );

    // Encrypted twice gives different ciphertexts.
    settings.set_encrypted("auth.token2", secret).await.unwrap();
    let first = settings.get_raw("auth.token").await.unwrap().unwrap();
    let second = settings.get_raw("auth.token2").await.unwrap().unwrap();
    assert_ne!(first, second);

    // Plain values refuse the encrypted read.
    settings.set("plain.key", "hello").await.unwrap();
    assert!(!settings.is_encrypted("plain.key").await.unwrap());
    assert!(settings.get_encrypted::<String>("plain.key").await.is_err());

    // A wrong-type encrypted read never echoes the secret.
    settings.set_encrypted("auth.number", 7).await.unwrap();
    let err = settings
        .get_encrypted::<String>("auth.number")
        .await
        .expect_err("wrong-type encrypted read must fail");
    assert!(!err.to_string().contains('7'));
}

#[laravel::test(app = create_with_listener)]
async fn settings_events_fire(app: Application) {
    SAVED_SEEN.store(0, Ordering::SeqCst);
    DELETED_SEEN.store(0, Ordering::SeqCst);
    LOADED_SEEN.store(0, Ordering::SeqCst);
    let settings = app.resolve::<Settings>().await;

    settings.set("events.a", 1).await.unwrap();
    settings.set("events.b", 2).await.unwrap();
    assert_eq!(SAVED_SEEN.load(Ordering::SeqCst), 2);

    settings.forget("events.a").await.unwrap();
    assert_eq!(DELETED_SEEN.load(Ordering::SeqCst), 1);
    // Forgetting a missing key dispatches nothing.
    settings.forget("events.a").await.unwrap();
    assert_eq!(DELETED_SEEN.load(Ordering::SeqCst), 1);

    settings.set("general.site_name", "Acme").await.unwrap();
    let saved = SAVED_SEEN.load(Ordering::SeqCst);
    settings.load_group::<GeneralSettings>().await.unwrap();
    assert_eq!(LOADED_SEEN.load(Ordering::SeqCst), 1);
    assert!(!LAST_LOADED_FROM_CACHE.load(Ordering::SeqCst));
    settings.load_group::<GeneralSettings>().await.unwrap();
    assert_eq!(LOADED_SEEN.load(Ordering::SeqCst), 2);
    assert!(LAST_LOADED_FROM_CACHE.load(Ordering::SeqCst));
    // The load itself stored nothing.
    assert_eq!(SAVED_SEEN.load(Ordering::SeqCst), saved);
}

#[laravel::test(app = create)]
async fn settings_cache_ttl_expires(app: Application) {
    let settings = app.resolve::<Settings>().await;
    settings.set("ttl.key", "v1").await.unwrap();

    let ttl_settings = Settings::new(SettingsConfig {
        table: "settings".into(),
        cache: true,
        cache_ttl: 1,
        driver: "database".into(),
        ..Default::default()
    });
    let no_cache = Settings::new(SettingsConfig {
        table: "settings".into(),
        cache: false,
        cache_ttl: 0,
        driver: "database".into(),
        ..Default::default()
    });

    // Prime the TTL instance's cache (only `all` loads the whole table).
    assert_eq!(ttl_settings.all().await.unwrap().len(), 1);
    assert_eq!(
        ttl_settings.get::<String>("ttl.key").await.unwrap(),
        Some("v1".to_owned())
    );
    // Change the value behind its back.
    no_cache.set("ttl.key", "v2").await.unwrap();
    // Still cached.
    assert_eq!(
        ttl_settings.get::<String>("ttl.key").await.unwrap(),
        Some("v1".to_owned())
    );
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    // Expired: the next read loads the table again.
    assert_eq!(
        ttl_settings.get::<String>("ttl.key").await.unwrap(),
        Some("v2".to_owned())
    );
}

#[laravel::test(app = create_with_ttl)]
async fn settings_cache_ttl_env_var_reaches_the_service(app: Application) {
    let settings = app.resolve::<Settings>().await;
    let no_cache = Settings::new(SettingsConfig {
        table: "settings".into(),
        cache: false,
        cache_ttl: 0,
        driver: "database".into(),
        ..Default::default()
    });
    settings.set("ttl.env", "v1").await.unwrap();
    assert_eq!(settings.all().await.unwrap().len(), 1);
    no_cache.set("ttl.env", "v2").await.unwrap();
    assert_eq!(
        settings.get::<String>("ttl.env").await.unwrap(),
        Some("v1".to_owned())
    );
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(
        settings.get::<String>("ttl.env").await.unwrap(),
        Some("v2".to_owned())
    );
}

#[laravel::test(app = create)]
async fn settings_group_field_with_invalid_renamed_key_fails(app: Application) {
    let settings = app.resolve::<Settings>().await;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
    struct Renamed {
        #[serde(rename = "bad key")]
        site_name: String,
    }

    impl SettingsGroup for Renamed {
        fn group() -> &'static str {
            "renamed"
        }
    }

    let err = settings
        .save_group(&Renamed {
            site_name: "Acme".into(),
        })
        .await
        .expect_err("a renamed field that isn't a valid key must fail");
    assert!(err.to_string().contains("invalid settings key"));
    assert_eq!(settings.all().await.unwrap().len(), 0);
}

#[laravel::test(app = create)]
async fn settings_concurrent_load_and_write_stays_fresh(app: Application) {
    let settings = app.resolve::<Settings>().await;
    settings.set("race.key", 0).await.unwrap();
    // Prime the cache, then hammer it: a load racing a write must
    // never leave a stale snapshot cached.
    assert_eq!(settings.all().await.unwrap().len(), 1);
    for i in 1..=30 {
        let (_, _) = tokio::join!(settings.all(), settings.set("race.key", i));
    }
    assert_eq!(settings.get::<i64>("race.key").await.unwrap(), Some(30));
    assert_eq!(
        settings
            .all()
            .await
            .unwrap()
            .get("race.key")
            .unwrap()
            .as_i64(),
        Some(30)
    );
}

#[laravel::test(app = create)]
async fn settings_commands_lock_unlock_and_redact(app: Application) {
    let settings = app.resolve::<Settings>().await;
    settings
        .set_encrypted("auth.token", "super-secret-token-9f3c")
        .await
        .unwrap();
    settings.set("site.name", "Acme").await.unwrap();

    app.command("settings:list")
        .await
        .assert_successful()
        .assert_output_contains("auth.token = [encrypted]")
        .assert_output_contains("site.name = \"Acme\"")
        .assert_output_missing("super-secret-token-9f3c");

    app.command("settings:get auth.token")
        .await
        .assert_successful()
        .assert_error_output_contains("Setting `auth.token` is encrypted.");

    app.command("settings:lock site.name")
        .await
        .assert_successful()
        .assert_error_output_contains("Setting `site.name` locked.");
    assert!(settings.is_locked("site.name").await.unwrap());
    app.command("settings:set site.name Other")
        .await
        .assert_failed()
        .assert_error_output_contains("locked");
    app.command("settings:unlock site.name")
        .await
        .assert_successful()
        .assert_error_output_contains("Setting `site.name` unlocked.");
    assert!(!settings.is_locked("site.name").await.unwrap());
    app.command("settings:lock missing.key")
        .await
        .assert_successful()
        .assert_error_output_contains("Setting `missing.key` is not set.");
}
