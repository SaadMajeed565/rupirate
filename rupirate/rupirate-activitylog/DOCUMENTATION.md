# rupirate-activitylog

## Contents

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Manual Logging](#manual-logging)
  - [Setting the Subject and the Causer](#setting-the-subject-and-the-causer)
  - [Setting Properties](#setting-properties)
  - [Setting the Event, the Log Name, and the Date](#setting-the-event-the-log-name-and-the-date)
  - [Changing an Entry Before It Is Saved](#changing-an-entry-before-it-is-saved)
- [Change Diffs](#change-diffs)
- [Querying the Log](#querying-the-log)
- [Batches](#batches)
- [Automatic Model-Event Logging](#automatic-model-event-logging)
  - [Implementing LogsActivity](#implementing-logsactivity)
  - [Wiring the Listeners](#wiring-the-listeners)
  - [LogOptions](#logoptions)
  - [Logging Only Some Attributes](#logging-only-some-attributes)
  - [Suppressing Entries](#suppressing-entries)
  - [Custom Descriptions and Log Names](#custom-descriptions-and-log-names)
  - [Logging from Hand-Built Maps](#logging-from-hand-built-maps)
- [Cleanup](#cleanup)
- [Disabling Logging](#disabling-logging)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to keep an audit trail: one row per thing that happened, saying what happened, who caused it, what it happened to, and what changed. Every row lives in the `activity_log` table, so you query it like any other table.

`ActivityLogger` is the entry point, not the whole API. Each concept has its own class, reached from the logger:

| Concept | Class | Entry point |
|---|---|---|
| Logging one entry | `LogEntry` in `src/logger.rs` | `logger.log("updated post")` |
| Querying the log | `ActivityQuery` in `src/query.rs` | `logger.query()` |
| Retention cleanup | `ActivityCleaner` in `src/cleaner.rs` | `logger.cleaner()` |
| Grouping entries | `ActivityBatch` in `src/batch.rs` | `logger.batch()` |
| Automatic model-event logging | `ModelEventLogger` in `src/model_events.rs` | `logger.model_events()` |
| Configuring a logger | `ActivityLoggerBuilder` in `src/builder.rs` | `ActivityLogger::builder()` |

`Activity` is the row you read back, with helpers for the `attributes` and `old` parts of its properties. `LogsActivity` and `LogOptions` are the trait and options that log a model's creates, updates, and deletes for you. The flat list, clean, and `log_model_*` methods on `ActivityLogger` remain as deprecated shims and do the same work, so existing code compiles with warnings that name the replacement.

The running example in this guide is a blog. A user with id `3` edits a post with id `7`, and you log that edit so the post's history shows who changed the title and when.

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

Or install the crate directly:

```toml
[dependencies]
rupirate-activitylog = "0.3.0"
```

Register the provider in your application:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::activitylog::ActivityLogServiceProvider);
})
```

Run the migrations to create the `activity_log` table:

```bash
laravel migrate
```

The migration lives in `database/migrations/2026_12_02_000001_create_activity_log_table.rs`. It creates one row per activity with `log_name`, `description`, `subject_type`, `subject_id`, `causer_type`, `causer_id`, `properties` (JSON), `event`, `batch_uuid`, and timestamps. It indexes the subject, the causer, the log name, the event, the batch, and `created_at`, so the cleanup query does not scan the whole table.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

Resolve the logger and log your first entry. The example below is in `src/logger.rs`.

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn record_edit(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .event("updated")
        .save()
        .await?;
    Ok(())
}
```

You read the entry back with the query methods. The newest entry comes first.

```rust
let history = logger.query().subject("post", 7).limit(25).get().await?;
```

The first entry has `description` `"updated post"`, `subject_type` `"post"`, `subject_id` `7`, `causer_type` `"user"`, `causer_id` `3`, and `event` `"updated"`. Its `log_name` is `"default"` because you did not name a log.

## Manual Logging

You build every manual entry from `ActivityLogger::log()` and finish it with `.save().await`. The builder is in `src/logger.rs`.

```rust
logger
    .log("updated post")
    .performed_on("post", 7)
    .caused_by("user", 3)
    .with_properties(serde_json::json!({ "ip": "10.0.0.1" }))
    .event("updated")
    .save()
    .await?;
```

You may leave any part unset. An entry without a subject has no `subject_type` and no `subject_id`. An entry without a causer has no causer. An entry without a log name uses the default log.

Entries are validated when they are saved, after `tap()` has run. Log names, subject and causer types, events, batch ids, and property keys are capped at 255 characters, descriptions at 10000 characters, and properties at 4 MiB of serialized JSON. A subject or causer must be a type and id pair or neither, never half a pair. Binary and vector column values over 8192 elements are recorded by size instead of expanding into the audit row.

### Setting the Subject and the Causer

You name the subject with `performed_on()` and the causer with `caused_by()`. Both take a type string and an `i64` id.

```rust
logger
    .log("updated post")
    .performed_on("post", 7)
    .caused_by("user", 3)
    .save()
    .await?;
```

The type string is yours to choose. Use the model's morph name (`"post"`, `"user"`) so it matches what automatic logging stores. The short aliases `on()` and `by()` do the same thing.

```rust
logger.log("updated post").on("post", 7).by("user", 3).save().await?;
```

You log an entry with no causer model by calling `caused_by_anonymous()`, or its alias `by_anonymous()`. This is also the default when you set no causer at all.

```rust
logger.log("nightly cleanup").by_anonymous().save().await?;
```

### Setting Properties

You attach arbitrary JSON with `with_properties()`, which replaces the whole properties object.

```rust
logger
    .log("updated post")
    .with_properties(serde_json::json!({ "ip": "10.0.0.1", "reason": "typo fix" }))
    .save()
    .await?;
```

You add one key at a time with `with_property()`, which merges the key into the properties built so far.

```rust
logger
    .log("updated post")
    .with_properties(serde_json::json!({ "ip": "10.0.0.1" }))
    .with_property("reason", serde_json::json!("typo fix"))
    .save()
    .await?;
```

You read one property back with `Activity::property()`.

```rust
let activity = logger.query().limit(1).first().await?.unwrap();
assert_eq!(activity.property("reason"), Some(&serde_json::json!("typo fix")));
```

If you called `with_properties()` with a value that is not an object, `with_property()` keeps your value and drops the single key instead of replacing your data. Set properties as an object when you plan to add keys one by one.

### Setting the Event, the Log Name, and the Date

You set the event name with `event()` and the log name with `in_log()`.

```rust
logger
    .log("post verified")
    .performed_on("post", 7)
    .event("verified")
    .in_log("moderation")
    .save()
    .await?;
```

You store a custom `created_at` with `created_at()`, for example when you import older activity. `updated_at` is still now.

```rust
logger
    .log("imported edit")
    .created_at(laravel::time::Timestamp::from_second(1_700_000_000).unwrap())
    .save()
    .await?;
```

### Changing an Entry Before It Is Saved

You change an entry just before it is saved with `tap()`. The callback receives an `ActivityDraft` with every field of the entry, and your changes apply in the order you call the builder methods.

```rust
logger
    .log("updated post")
    .tap(|draft| {
        draft.description = "Post updated by an editor".to_string();
        draft.properties = Some(serde_json::json!({ "reviewed": true }));
    })
    .save()
    .await?;
```

## Change Diffs

You compute a diff between two attribute maps with `diff()`, in `src/activity.rs`. It returns `{"attributes": {...}, "old": {...}}` with only the keys that changed, were added, or were removed.

```rust
use rupirate::activitylog::diff;

let old = serde_json::json!({ "title": "Old", "views": 1 }).as_object().unwrap().clone();
let new = serde_json::json!({ "title": "New", "views": 1 }).as_object().unwrap().clone();
let properties = diff(&old, &new);
```

The result holds `attributes` `{"title": "New"}` and `old` `{"title": "Old"}`. The unchanged `views` key appears in neither map. You attach the diff with `with_changes()`, which computes it for you.

```rust
logger
    .log("updated post")
    .performed_on("post", 7)
    .with_changes(&old, &new)
    .save()
    .await?;
```

You read the two halves back with `Activity::attributes()` and `Activity::old()`. Both return `None` when the entry stored no diff.

```rust
let activity = logger.query().limit(1).first().await?.unwrap();
let title = activity.attributes().unwrap()["title"].as_str().unwrap();
```

The diff compares values shallowly. A nested object that changed in one key is recorded as the whole new object against the whole old object.

## Querying the Log

You query the log with `ActivityQuery` in `src/query.rs`. Filters combine with AND, so one query answers "updates to this post by this user in the moderation log" instead of three list calls intersected by hand. Entries come back newest first, and the limit is clamped to the range 1 to 1000, so a limit of `0`, a negative limit, or a very large limit cannot return zero rows or an unbounded list.

| Filter | Result |
| --- | --- |
| `subject(type, id)` | Activities performed on one model |
| `causer(type, id)` | Activities caused by one model |
| `anonymous_causer()` | Activities with no causer model |
| `in_log(log_name)` | Activities in one log name |
| `event(event)` | Activities with one event name |
| `batch(batch_uuid)` | Activities in one batch |
| `limit(n)` / `offset(n)` | Page size (1 to 1000) and entries to skip |
| `oldest_first()` | Oldest entries first instead of newest |

Finish with `get()` for the page, `first()` for one entry, or `count()` for how many entries match, ignoring limit and offset.

```rust
let for_post = logger.query().subject("post", 7).limit(25).get().await?;
let by_user = logger.query().causer("user", 3).limit(25).get().await?;
let combined = logger
    .query()
    .subject("post", 7)
    .causer("user", 3)
    .event("updated")
    .in_log("moderation")
    .get()
    .await?;
let total = logger.query().subject("post", 7).count().await?;
let latest = logger.query().subject("post", 7).first().await?;
```

One entry by id is `logger.find(42).await?`, and deleting one entry is `logger.delete(42).await?`, which returns whether a row was removed. The flat list methods (`all`, `in_log`, `for_event`, `activities_for`, `activities_by`, `activities_in_batch`) remain as deprecated shims.

## Batches

You group the entries of one unit of work with a batch id, so a request that touches several models leaves one group you can read back together. The logger keeps no request scope of its own: you start the batch, pass its id to every entry, and read the group back. The batch methods are in `src/logger.rs`.

```rust
let batch = logger.batch();

batch.log("created post").performed_on("post", 7).save().await?;
batch.log("notified author").caused_by("user", 3).save().await?;

let grouped = batch.activities(25).await?;
```

The batch id is a fresh UUID v4 string, read it with `batch.uuid()`. Reopen the same batch later with `logger.batch_with_id(uuid)`, and combine it with the other filters through `batch.query()`. Entries outside the batch have a `None` `batch_uuid` and never appear in the group. The caller-owned form remains as a deprecated shim: `ActivityLogger::start_batch()` returns an id you pass to `in_batch()` on every entry and read back with `activities_in_batch()`.

## Automatic Model-Event Logging

You log a model's creates, updates, and deletes automatically from the framework's model events. The framework dispatches `Created`, `Updated`, and `Deleted` after single-model writes, and `Updated` carries the old and new value of every changed column. The machinery is in `src/model_logging.rs`.

### Implementing LogsActivity

You implement `LogsActivity` on the model. Only `activity_subject_id()` is required.

```rust
use rupirate::activitylog::{LogOptions, LogsActivity};

impl LogsActivity for Post {
    fn activity_subject_id(&self) -> i64 {
        self.id
    }

    fn activity_options(&self) -> LogOptions {
        LogOptions::defaults()
            .log_only(["title", "body", "views"])
            .log_only_dirty()
            .dont_submit_empty_logs()
    }
}
```

The defaults suit a plain `#[model]` struct. The subject type is the model's morph name, so `Post` logs as `"post"`. The attributes are the model's real columns, read through `Model::META.columns`, so relation fields are never logged. The options are `LogOptions::defaults()`, which logs every attribute of every event.

### Wiring the Listeners

You call the model-event logger from the model's listeners. The flat `log_model_created`, `log_model_updated`, and `log_model_deleted` methods on the logger remain as deprecated shims. Listeners take the event and an injected `ActivityLogger`, and the causer is yours to pass: the framework does not tell the listener who the current user is.

```rust
use laravel::container::Inject;
use laravel::event::{Event, listener};
use laravel::model::{Created, Deleted, Updated};
use rupirate::activitylog::{ActivityLogger, LogsActivity};

#[listener]
async fn log_post_created(
    event: Event<Created<Post>>,
    logger: Inject<ActivityLogger>,
) -> laravel::Result<()> {
    logger.model_events().created(&event.model, None).await?;
    Ok(())
}

#[listener]
async fn log_post_updated(
    event: Event<Updated<Post>>,
    logger: Inject<ActivityLogger>,
) -> laravel::Result<()> {
    logger.model_events().updated(&event.model, &event.changes, None).await?;
    Ok(())
}

#[listener]
async fn log_post_deleted(
    event: Event<Deleted<Post>>,
    logger: Inject<ActivityLogger>,
) -> laravel::Result<()> {
    logger.model_events().deleted(&event.model, None).await?;
    Ok(())
}
```

You pass the causer as `Some(("user", user_id))` when you know it. Each helper returns `Ok(None)` without writing when logging is off or the options suppress the entry, and `Ok(Some(activity))` when it wrote. The created entry stores all logged attributes with an empty `old` map. The updated entry stores a diff. The deleted entry stores the attributes as they were.

> [!NOTE]
> Bulk updates and query deletes never instantiate models, so they dispatch no events and are not logged automatically. Load the models and update them one by one when the audit trail must see them. A queued `Updated` listener holds only the names of the changed columns, not their values, so the update helper panics there; read the values in a listener that is not queued.

### LogOptions

You build the options from `LogOptions::defaults()` and chain the fluent methods. The full list is in `src/model_logging.rs`.

| Method | Effect |
| --- | --- |
| `log_only([...])` | Log only these attributes; `"*"` means every attribute |
| `log_all()` | Log every attribute, clearing earlier `log_only` and `log_except` lists |
| `log_except([...])` | Never log these attributes |
| `redact([...])` | Record these attributes as changed, storing `"[redacted]"` instead of the value |
| `allow_sensitive_values()` | Store sensitive-named attributes with their real values |
| `log_only_dirty()` | On updates, log only the attributes that actually changed |
| `dont_log_if_attributes_changed_only([...])` | Skip the update when only these attributes changed |
| `dont_submit_empty_logs()` | Skip the entry when no attribute is left to log |
| `use_log_name(name)` | Write this model's entries to another log |
| `record_events([...])` | Record only these events (default: created, updated, deleted) |
| `do_not_record_events([...])` | Never record these events |
| `set_description_for_event(fn)` | Build the description from the event name |

### Logging Only Some Attributes

You whitelist the attributes that may appear in the log. This is where you keep secrets out of the audit trail: never log passwords, tokens, or encrypted payloads. As a backstop, attributes whose names look sensitive (`password`, `remember_token`, anything containing `secret`, `token`, `api_key`, `private_key`, `credit_card`, `cvv`, or `ssn`) are stored as `"[redacted]"` by default, so automatic logging never copies a credential into the audit table. You redact personal data the same way with `redact(["email"])`, and you opt out of the backstop with `allow_sensitive_values()` only when a sensitive-named column is not actually a credential.

```rust
LogOptions::defaults()
    .log_only(["title", "body", "status"])
    .log_except(["internal_notes"])
```

You add `log_only_dirty()` when an update should log only the attributes that changed, instead of every whitelisted attribute with its current value.

```rust
LogOptions::defaults()
    .log_only(["title", "body"])
    .log_only_dirty()
```

### Suppressing Entries

You skip an update entirely when only uninteresting attributes changed, for example the timestamp column the framework refreshes on every write.

```rust
LogOptions::defaults()
    .log_only(["title", "body"])
    .dont_log_if_attributes_changed_only(["updated_at"])
```

You skip entries with nothing left to log by adding `dont_submit_empty_logs()`. This matters when `log_only` names attributes the update did not touch: without it, the update still writes an entry with empty attributes.

```rust
LogOptions::defaults()
    .log_only(["status"])
    .log_only_dirty()
    .dont_submit_empty_logs()
```

You record only some events with `record_events()`, or exclude some with `do_not_record_events()`.

```rust
LogOptions::defaults().record_events(["deleted"])
```

### Custom Descriptions and Log Names

You build the description from the event name with `set_description_for_event()`, and you send a model's entries to another log with `use_log_name()`.

```rust
LogOptions::defaults()
    .set_description_for_event(|event| format!("a post was {event}"))
    .use_log_name("blog")
```

The created entry for a post then reads `"a post was created"` and lands in the `"blog"` log.

### Logging from Hand-Built Maps

You log an update from maps you built yourself with `updated_with_maps()` on the model-event logger. Use it when the framework's `Changes` value cannot carry what you need, for example a JSON column: the `Changes` conversion reads JSON columns as `null`, because the framework keeps a JSON value encoded and opaque. The method takes the same model and causer as `updated()`.

```rust
logger
    .model_events()
    .updated_with_maps(&post, &old_map, &new_map, Some(("user", 3)))
    .await?;
```

You can also override `LogsActivity::activity_attributes()` on the model and build the attribute map with serde yourself. That override feeds every helper, including the created and deleted ones.

## Cleanup

You delete old entries with `activitylog:clean`, in `src/commands.rs`. It deletes entries older than the configured retention and prints how many rows it removed.

```bash
laravel activitylog:clean
```

You override the retention for one run with `--days`.

```bash
laravel activitylog:clean --days 30
```

You call the same logic from code with `ActivityCleaner` in `src/cleaner.rs`. The flat `clean()` and `clean_older_than(days)` methods remain as deprecated shims.

```rust
let deleted = logger.cleaner().older_than_retention().await?;
let deleted = logger.cleaner().older_than(30).await?;
```

Both run one `DELETE ... WHERE created_at < cutoff` statement, so a large log is not loaded into memory row by row. A retention of `u32::MAX` days underflows the cutoff computation and falls back to the Unix epoch, so nothing is older and nothing is deleted. A retention of 0 days deletes every entry created before now, so the command refuses it without `--force`:

```bash
laravel activitylog:clean --days 0 --force
```

## Disabling Logging

You switch logging off for the whole package with `ACTIVITYLOG_ENABLED=false`, or at runtime with `set_logging_enabled(false)` on the logger. The switch is in `src/config.rs` and `src/logger.rs`.

```rust
logger.set_logging_enabled(false);
```

A manual save while logging is off fails with an error, so a disabled logger never silently drops a manual entry. Automatic model-event logging skips silently instead, like upstream's `disableLogging()`: the helper returns `Ok(None)`. Call `set_logging_enabled(true)` to turn logging back on, and read the current state with `logging_enabled()`.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `ACTIVITYLOG_DEFAULT_LOG` | `default` | Log name when an entry doesn't name one |
| `ACTIVITYLOG_RETENTION_DAYS` | `365` | Entries older than this are removed by `activitylog:clean` |
| `ACTIVITYLOG_ENABLED` | `true` | Master switch; `false` fails manual saves and skips automatic logging |

You override the section in `src/config/` like any other config section. The section struct is `ActivityLogConfig` in `src/config.rs`.

## Limitations

- Automatic logging reads JSON columns as `null`. The framework keeps a JSON value encoded and opaque, with no public reader, so its content cannot be recovered from a `Changes` entry. Override `activity_attributes` with a serde-based map, or call `updated_with_maps` with maps built by hand.
- Subject and causer ids are `i64`. Models with non-integer keys cannot be automatic subjects, because the table stores `subject_id` and `causer_id` as big integers.
- The logger keeps no request scope, so a batch id is caller-managed. Hold the `logger.batch()` value, or its `batch.uuid()`, for the unit of work.
- Bulk updates and query deletes dispatch no model events and are not logged automatically. A queued `Updated` listener holds only changed column names, so the update helper cannot read values there.
- Properties are capped at 4 MiB of serialized JSON per entry. Keep what you log proportional to what the audit trail needs, and never log passwords, tokens, or encrypted payloads: whitelist attributes with `log_only` instead. Sensitive-named attributes are redacted by default in automatic logging, but manual entries store exactly the properties you pass.
- Database proofs are SQLite only. Postgres is not available on this machine, so the queries are verified against SQLite.
- There is no logger-level `use_log()` that changes the default log for later entries. The logger is a shared singleton, so a mutable default would race between requests; name the log per entry with `in_log()` or per model with `LogOptions::use_log_name()`.

## License

Licensed under the [MIT License](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-activitylog/LICENSE).
