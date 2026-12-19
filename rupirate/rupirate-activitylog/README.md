# rupirate-activitylog

[![crates.io](https://img.shields.io/crates/v/rupirate-activitylog.svg)](https://crates.io/crates/rupirate-activitylog)
[![downloads](https://img.shields.io/crates/d/rupirate-activitylog.svg)](https://crates.io/crates/rupirate-activitylog)
[![license](https://img.shields.io/crates/l/rupirate-activitylog.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-activitylog/LICENSE)
[![docs.rs](https://docs.rs/rupirate-activitylog/badge.svg)](https://docs.rs/rupirate-activitylog)

Audit log of model changes with diffs, for Laravel Rust. You log who did what to which model, store the changed attributes as a diff, and read the log back by subject, causer, log name, event, or batch. Models can also log their own creates, updates, and deletes automatically from the framework's model events, with sensitive-named attributes redacted by default.

## Features

- Fluent manual logging: subject, causer, properties, event, log name, batch, and custom `created_at`.
- Change diffs as `{"attributes": {...}, "old": {...}}`, with only the keys that changed.
- Automatic model-event logging with `LogsActivity` and `LogOptions`: log only, log except, redact, log only dirty, per-event control, custom descriptions.
- Sensitive-named attributes (`password`, `secret`, `token`, and similar) stored as `"[redacted]"` by default in automatic logging.
- Batch UUIDs group the entries of one unit of work, readable back together.
- Composable query API: subject, causer, log name, event, and batch filters combine, with count, first, and paging.
- One concept class per job, reached from the logger: `query()`, `cleaner()`, `batch()`, `model_events()`, and `ActivityLogger::builder()`.
- `activitylog:clean` deletes entries older than the retention, with a `--days` override.
- `tap()` changes an entry just before it is saved, and `ACTIVITYLOG_ENABLED` switches logging off.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["activitylog"] }
```

```bash
# Or with cargo:
cargo add rupirate --features activitylog
```

Or install the crate directly:

```toml
[dependencies]
rupirate-activitylog = "0.3.1"
```

Examples use the facade paths (`rupirate::activitylog::...`). If you installed the crate directly, use `rupirate_activitylog::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::activitylog::ActivityLogServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(ActivityLogServiceProvider);
    });
}
```

Then run the migrations:

```bash
cargo run -- migrate
```

The provider registers `ActivityLogger` as a singleton, the package migration (creating the `activity_log` table), and the `activitylog:clean` command.

## Quick Start

This example is a blog. User `3` edits post `7`, and you log the title change with its diff, then read the post's history back:

```rust
use laravel::container::Inject;
use rupirate::activitylog::{diff, ActivityLogger};

async fn update_post(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let old = serde_json::json!({ "title": "Old" }).as_object().unwrap().clone();
    let new = serde_json::json!({ "title": "New" }).as_object().unwrap().clone();

    let activity = logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .with_properties(diff(&old, &new))
        .event("updated")
        .save()
        .await?;

    assert_eq!(activity.description, "updated post");
    assert_eq!(activity.attributes().unwrap()["title"], "New");
    assert_eq!(activity.old().unwrap()["title"], "Old");

    let history = logger.query().subject("post", 7).limit(25).get().await?;
    assert_eq!(history[0].id, activity.id);

    Ok(())
}
```

The subject is what the entry happened to and the causer is who did it. Both are a type string plus an `i64` id, and both are optional.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `ACTIVITYLOG_DEFAULT_LOG` | `default` | Log name used when an entry does not name one. |
| `ACTIVITYLOG_RETENTION_DAYS` | `365` | Entries older than this many days are removed by `activitylog:clean`. |
| `ACTIVITYLOG_ENABLED` | `true` | Master switch. When `false`, manual saves fail and automatic model-event logging is skipped. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-activitylog/DOCUMENTATION.md) for the full guide: manual logging, diffs, querying, batches, automatic model-event logging, cleanup, and the API reference.

## Limitations

- Automatic logging reads JSON columns as `null`, because the framework keeps a JSON value encoded and opaque. Override `activity_attributes` or use `model_events().updated_with_maps(...)` for JSON attributes.
- Subject and causer ids are `i64`. Models with non-integer keys cannot be automatic subjects.
- The logger keeps no request scope. A batch is caller-managed, so you hold the `logger.batch()` value, or its `batch.uuid()`, for the unit of work.
- Bulk updates and query deletes dispatch no model events, so they are not logged automatically.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-activitylog/LICENSE).
