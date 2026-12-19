# rupirate-settings

[![crates.io](https://img.shields.io/crates/v/rupirate-settings.svg)](https://crates.io/crates/rupirate-settings)
[![downloads](https://img.shields.io/crates/d/rupirate-settings.svg)](https://crates.io/crates/rupirate-settings)
[![license](https://img.shields.io/crates/l/rupirate-settings.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-settings/LICENSE)
[![docs.rs](https://docs.rs/rupirate-settings/badge.svg)](https://docs.rs/rupirate-settings)

Settings gives your Laravel Rust application typed, cached key-value settings that change at runtime: a site name, a feature flag, a mail sender, an API key. Values live in a database table as JSON and are read through a typed API, so a setting stored as a number never silently comes back as a string. You group one area's settings into a struct and load and save it as one unit, or use single keys for one-off values. Secrets are encrypted with the app key, and a hot setting costs no query because reads are cached in memory.

## Features

- Typed settings groups: a struct per area, loaded and saved as one unit, with defaults for missing keys.
- A typed key-value API over any serializable type, stored as JSON.
- Encrypted settings with the app key, readable after key rotation.
- Locking: lock a key against writes and deletes until you unlock it.
- A settings migrator to add, rename, update, delete, and encrypt values, scoped to a group when you want.
- An in-memory cache with an optional TTL, kept fresh by writes, plus events on save, delete, and group load.
- Database, memory, and Redis stores, and your own store through `Settings::from_store`.
- Console commands: `settings:list`, `settings:get`, `settings:set`, `settings:forget`, `settings:lock`, and `settings:unlock`.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["settings"] }
```

```bash
cargo add rupirate --features settings
```

For the Redis store, enable the forwarding feature instead: `features = ["settings_redis"]`.

Or install the crate directly:

```toml
[dependencies]
rupirate-settings = "0.3.1"
```

Examples use the facade paths (`rupirate::settings::`). If you installed the crate directly, use `rupirate_settings::` instead.

Register the provider:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::settings::SettingsServiceProvider);
});
```

Then run your application's `migrate` command once. The package ships two migrations: one creates the `settings` table, and one adds its `locked` column. There is no config file to write. Every setting comes from an environment variable and has a default.

## Quick Start

Define a group for the general settings, then load it, change it, and save it in a handler:

```rust
use laravel::container::Inject;
use rupirate::settings::{Settings, SettingsGroup};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default)]
pub struct GeneralSettings {
    pub site_name: String,
    pub site_active: bool,
}

impl SettingsGroup for GeneralSettings {
    fn group() -> &'static str {
        "general"
    }
}

pub async fn update_site(settings: Inject<Settings>) -> laravel::Result<String> {
    let mut general = settings.load_group::<GeneralSettings>().await?;
    general.site_name = "Acme".into();
    general.site_active = true;
    settings.save_group(&general).await?;

    settings.set_encrypted("api.key", "sk-live-123").await?;
    let name = settings.get_or("general.site_name", "Untitled".into()).await?;
    Ok(name)
}
```

Each group field is stored under its own key, so `site_name` lands under `general.site_name`. A group loads before any of its settings are stored: missing keys fall back to the struct's `Default` values. The API key is stored as ciphertext, and `get_encrypted` is the only way back to the plaintext.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `SETTINGS_TABLE` | `settings` | The database table settings live in. |
| `SETTINGS_CACHE` | `true` | Cache all settings in memory after the first read. |
| `SETTINGS_CACHE_TTL` | `0` | How long the cache lives, in seconds. `0` never expires. |
| `SETTINGS_DRIVER` | `database` | Where settings live: `database`, `memory`, or `redis` (with the `redis` feature). |
| `SETTINGS_REDIS_CONNECTION` | `default` | Named framework Redis connection for the redis driver. |
| `SETTINGS_REDIS_PREFIX` | `settings` | Key prefix for the redis driver. |

Keys are dotted paths of at most 255 bytes. Values are at most 1 MiB as JSON.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-settings/DOCUMENTATION.md) for the full guide: the typed API, groups, encryption, locking, settings migrations, caching, events, commands, and stores.

## Limitations

- The cache is process-local. A write on one app instance does not clear another instance's cache. Call `clear_cache()` or set `SETTINGS_CACHE=false` when workers share the table.
- Encrypted values cannot live in groups. Loading a group with an encrypted field fails, so keep secrets on `set_encrypted` and `get_encrypted`.
- The shipped migrations always create a table named `settings`. A custom `SETTINGS_TABLE` needs its own migration.
- Database behavior is verified against SQLite. Other databases are untested, and the Redis store is not verified against a live Redis server in this crate's own test runs.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-settings/LICENSE).
