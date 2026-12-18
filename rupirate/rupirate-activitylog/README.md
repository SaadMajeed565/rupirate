# rupirate-activitylog

Audit log of model changes with diffs, for Laravel Rust.

You log who did what to which model, with the changed attributes stored as a diff, and read the log back by subject, causer, log name, event, or batch. Models can also log their own creates, updates, and deletes automatically from the framework's model events. It is inspired by Spatie `spatie/laravel-activitylog` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Fluent manual logging: subject, causer, properties, event, log name, batch, and custom `created_at`.
- Change diffs in Spatie's shape: `{"attributes": {...}, "old": {...}}` with only changed keys.
- Automatic model-event logging with `LogsActivity` and `LogOptions`: log only, log except, log only dirty, per-event control, custom descriptions.
- Batch UUIDs group the entries of one unit of work, readable back together.
- Composable query API: subject, causer, log name, event, and batch filters combine, with count, first, and paging.
- Concept classes for each job: query, cleaner, batch, model events, and a named-settings builder.
- `activitylog:clean` deletes entries older than the retention, with a `--days` override.
- `tap()` changes an entry just before it is saved, and `ACTIVITYLOG_ENABLED` switches logging off.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["activitylog"] }
```

```bash
# Or with cargo:
cargo add rupirate --features activitylog
```

Examples use the facade paths (`rupirate::activitylog::`). If you installed the crate directly, use `rupirate_activitylog::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-activitylog = "0.3.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-activitylog = { path = "../rupirate-activitylog" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::activitylog::ActivityLogServiceProvider);
})
```

Run migrations (`laravel migrate`) to create the `activity_log` table.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::container::Inject;
use rupirate::activitylog::{diff, ActivityLogger};

async fn update_post(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let old = serde_json::json!({ "title": "Old" });
    let new = serde_json::json!({ "title": "New" });
    let old_map = old.as_object().unwrap().clone();
    let new_map = new.as_object().unwrap().clone();

    logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .with_properties(diff(&old_map, &new_map))
        .event("updated")
        .save()
        .await?;

    let history = logger.query().subject("post", 7).limit(25).get().await?;
    Ok(())
}
```

Each concept has its own class, reached from the logger: `query` reads with combined filters, `cleaner` deletes past retention, `batch` groups entries, `model_events` logs model creates, updates, and deletes, and `ActivityLogger::builder` configures a logger with named settings. The flat list and `log_model_*` methods remain as deprecated shims.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `ACTIVITYLOG_DEFAULT_LOG` | `default` | Log name when an entry doesn't name one |
| `ACTIVITYLOG_RETENTION_DAYS` | `365` | Entries older than this are removed by `activitylog:clean` |
| `ACTIVITYLOG_ENABLED` | `true` | Master switch; `false` fails manual saves and skips automatic logging |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-activitylog/DOCUMENTATION.md) for the full guide.

## Limitations

- Automatic logging reads JSON columns as `null`: the framework keeps a JSON value encoded and opaque, so override `activity_attributes` or use `model_events().updated_with_maps(...)` for JSON attributes.
- Subject and causer ids are `i64`; models with non-integer keys cannot be automatic subjects.
- The logger keeps no request scope: a batch is caller-managed, so hold the `logger.batch()` value (or its `batch.uuid()`) for the unit of work.
- Bulk updates and query deletes never instantiate models, so they dispatch no events and are not logged automatically.

## License

Licensed under the [MIT License](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-activitylog/LICENSE).
