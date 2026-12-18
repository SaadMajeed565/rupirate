# rupirate-settings

Typed, cached key-value settings for Laravel Rust, with settings
groups, encryption, locking, and migrations.

Settings live in a database table as JSON and are read through a typed
API. You group one area's settings into a struct, or use single keys
for one-off values. It is inspired by
[spatie/laravel-settings](https://github.com/spatie/laravel-settings)
for Laravel PHP, rebuilt natively in Rust. It is not affiliated with
Spatie or Laravel.

## Features

- Typed settings groups: a struct per area, loaded and saved as one unit, with defaults for missing keys.
- Typed key-value API over any serializable type, stored as JSON.
- Encrypted settings with the app key, readable after key rotation.
- Locking: lock a key against writes and deletes until you unlock it.
- Settings migrator: add, rename, update, delete, and encrypt values, scoped to a group.
- In-memory cache with a TTL, kept fresh by writes, plus events on save, delete, and load.
- Database store with shipped migrations, an in-memory store for tests, a Redis store behind the `redis` feature, and your own store through `Settings::from_store`.
- Console commands: `settings:list`, `settings:get`, `settings:set`, `settings:forget`, `settings:lock`, `settings:unlock`.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["settings"] }
```

```bash
# Or with cargo:
cargo add rupirate --features settings
```

Examples use the facade paths (`rupirate::settings::`). If you installed the crate directly, use `rupirate_settings::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-settings = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-settings = { path = "../rupirate-settings" }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::settings::SettingsServiceProvider);
})
```

Then run `laravel migrate` once. The package ships migrations that
create the `settings` table (`id`, `key` unique, `value` as JSON text,
`locked` as a boolean).

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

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
    fn group() -> &'static str { "general" }
}

pub async fn show(settings: Inject<Settings>) -> laravel::Result<String> {
    let mut general = settings.load_group::<GeneralSettings>().await?;
    general.site_name = "Acme".into();
    settings.save_group(&general).await?;
    settings.set_encrypted("api.key", "sk-live-123").await?;
    Ok(general.site_name)
}
```

## Configuration

| Setting | Env | Default |
|---|---|---|
| `table` | `SETTINGS_TABLE` | `settings` |
| `cache` | `SETTINGS_CACHE` | `true` |
| `cache_ttl` | `SETTINGS_CACHE_TTL` | `0` (never expires) |
| `driver` | `SETTINGS_DRIVER` | `database` |
| `redis_connection` | `SETTINGS_REDIS_CONNECTION` | `default` |
| `redis_prefix` | `SETTINGS_REDIS_PREFIX` | `settings` |

`driver` is `database` by default. Set it to `memory` for an
in-memory store: handy for tests, or for apps with no database
(nothing persists across restarts). Set it to `redis` with the
crate's `redis` feature for the Redis store. Keys are at most 255
bytes and values at most 1 MiB as JSON.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-settings/DOCUMENTATION.md) for the full guide.

## Limitations

- The cache is process-local. A write on one app instance does not clear another instance's cache: call `clear_cache()` or set `SETTINGS_CACHE=false` when workers share the table.
- Encrypted values cannot live in groups: loading a group with an encrypted field fails. Keep secrets on `set_encrypted` / `get_encrypted`.
- The Redis store is behind the `redis` feature and is not verified against a live Redis server in this crate's own test runs; the live test is opt-in through `SETTINGS_TEST_REDIS_URL`.
- The shipped migrations always create a table named `settings`. A custom `SETTINGS_TABLE` needs its own migration.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-settings/LICENSE).
