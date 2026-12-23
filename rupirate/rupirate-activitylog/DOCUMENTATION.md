# rupirate-activitylog

- [Introduction](#introduction)
- [Installation](#installation)
  - [Migrations](#migrations)
- [Getting Started](#getting-started)
- [Manual Logging](#manual-logging)
  - [Setting the subject and the causer](#setting-the-subject-and-the-causer)
  - [Setting properties](#setting-properties)
  - [Setting the event, the log name, and the date](#setting-the-event-the-log-name-and-the-date)
  - [Changing an entry before it is saved](#changing-an-entry-before-it-is-saved)
  - [Validation](#validation)
- [Change Diffs](#change-diffs)
- [Querying the Log](#querying-the-log)
  - [One entry by id](#one-entry-by-id)
- [Batches](#batches)
- [Automatic Model-Event Logging](#automatic-model-event-logging)
  - [Implementing LogsActivity](#implementing-logsactivity)
  - [Wiring the listeners](#wiring-the-listeners)
  - [LogOptions](#logoptions)
  - [Logging only some attributes](#logging-only-some-attributes)
  - [Suppressing entries](#suppressing-entries)
  - [Custom descriptions and log names](#custom-descriptions-and-log-names)
  - [Logging from hand-built maps](#logging-from-hand-built-maps)
- [Cleanup](#cleanup)
- [Disabling Logging](#disabling-logging)
- [Configuration](#configuration)
  - [Building the logger in code](#building-the-logger-in-code)
- [API Reference](#api-reference)
  - [ActivityLogger](#activitylogger)
  - [LogEntry](#logentry)
  - [ActivityQuery](#activityquery)
  - [Activity](#activity)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-activitylog` keeps an audit trail for your Laravel Rust app: one row per thing that happened, saying what happened, who caused it, what it happened to, and what changed. Every row lives in the `activity_log` table, so you query it like any other table.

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

This guide uses one example throughout: a blog. A user with id `3` edits a post with id `7`, and you log that edit so the post's history shows who changed the title and when. Swap in your own models and ids. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["activitylog"] }
```

```bash
# Or with cargo:
cargo add rupirate --features activitylog
```

Or install the crate directly:

```toml
[dependencies]
rupirate-activitylog = "0.4.0"
```

Examples in this guide use the facade paths (`rupirate::activitylog::...`). If you installed the crate directly, use `rupirate_activitylog::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::activitylog::ActivityLogServiceProvider;

fn register_provider() {
    Application::configure().with_providers(|providers| {
        providers.add(ActivityLogServiceProvider);
    });
}
```

The provider registers `ActivityLogger` as a singleton built from the package config. It also registers the package migration and the `activitylog:clean` command.

Then run the migrations:

```bash
cargo run -- migrate
```

### Migrations

The package ships one migration file, `database/migrations/2026_12_02_000001_create_activity_log_table.rs`. It creates the `activity_log` table:

| Column | What it holds |
|---|---|
| `id` | The entry id. |
| `log_name` | The log the entry belongs to, nullable. |
| `description` | What happened, as text. |
| `subject_type`, `subject_id` | What the entry happened to, nullable. |
| `causer_type`, `causer_id` | Who caused it, nullable. |
| `properties` | Arbitrary JSON, usually the change diff, nullable. |
| `event` | The event name, such as `created` or `updated`, nullable. |
| `batch_uuid` | The batch the entry belongs to, nullable. |
| `created_at`, `updated_at` | Timestamps. |

It indexes the subject, the causer, the log name, the event, the batch, and `created_at`, so the cleanup query does not scan the whole table.

## Getting Started

You receive the logger by injection, or resolve it from the container. Here is the blog edit logged end to end, with the history read back:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn record_edit(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let activity = logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .event("updated")
        .save()
        .await?;

    assert_eq!(activity.description, "updated post");
    assert_eq!(activity.subject_type.as_deref(), Some("post"));
    assert_eq!(activity.subject_id, Some(7));
    assert_eq!(activity.causer_type.as_deref(), Some("user"));
    assert_eq!(activity.causer_id, Some(3));
    assert_eq!(activity.event.as_deref(), Some("updated"));
    assert_eq!(activity.log_name.as_deref(), Some("default"));

    let history = logger.query().subject("post", 7).limit(25).get().await?;
    assert_eq!(history[0].id, activity.id);

    Ok(())
}
```

The `log_name` is `"default"` because the entry did not name a log. Entries come back newest first. The rest of this guide takes each piece in turn, using the same blog state.

## Manual Logging

You build every manual entry from `ActivityLogger::log()` and finish it with `.save().await`. The builder is `LogEntry` in `src/logger.rs`. You may leave any part unset: an entry without a subject has no `subject_type` and no `subject_id`, an entry without a causer has no causer, and an entry without a log name uses the default log.

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_with_properties(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .with_properties(serde_json::json!({ "ip": "10.0.0.1" }))
        .event("updated")
        .save()
        .await?;
    Ok(())
}
```

### Setting the subject and the causer

You name the subject with `performed_on()` and the causer with `caused_by()`. Both take a type string and an `i64` id. The type string is yours to choose. Use the model's morph name (`"post"`, `"user"`) so it matches what automatic logging stores. The short aliases `on()` and `by()` do the same thing.

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_subject_and_causer(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .save()
        .await?;

    // The aliases do the same work.
    logger.log("updated post").on("post", 7).by("user", 3).save().await?;

    Ok(())
}
```

You log an entry with no causer model by calling `caused_by_anonymous()`, or its alias `by_anonymous()`. This is also the default when you set no causer at all, which suits system work such as a nightly job:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_anonymous(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let activity = logger.log("nightly cleanup").by_anonymous().save().await?;
    assert_eq!(activity.causer_type, None);
    assert_eq!(activity.causer_id, None);
    Ok(())
}
```

### Setting properties

You attach arbitrary JSON with `with_properties()`, which replaces the whole properties object. You add one key at a time with `with_property()`, which merges the key into the properties built so far. You read one property back with `Activity::property()`:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_properties(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let activity = logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .with_properties(serde_json::json!({ "ip": "10.0.0.1" }))
        .with_property("reason", serde_json::json!("typo fix"))
        .save()
        .await?;

    assert_eq!(activity.property("ip"), Some(&serde_json::json!("10.0.0.1")));
    assert_eq!(activity.property("reason"), Some(&serde_json::json!("typo fix")));
    assert_eq!(activity.property("missing"), None);

    Ok(())
}
```

**Note:** if you called `with_properties()` with a value that is not an object, `with_property()` keeps your value and drops the single key instead of replacing your data. Set properties as an object when you plan to add keys one by one.

### Setting the event, the log name, and the date

You set the event name with `event()` and the log name with `in_log()`. A separate log name keeps one kind of entry apart from the rest, for example moderation actions:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_moderation(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let activity = logger
        .log("post verified")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .event("verified")
        .in_log("moderation")
        .save()
        .await?;

    assert_eq!(activity.log_name.as_deref(), Some("moderation"));
    assert_eq!(activity.event.as_deref(), Some("verified"));

    Ok(())
}
```

You store a custom `created_at` with `created_at()`, for example when you import older activity. `updated_at` is still now:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_imported(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    logger
        .log("imported edit")
        .performed_on("post", 7)
        .created_at(laravel::time::Timestamp::from_second(1_700_000_000).unwrap())
        .save()
        .await?;
    Ok(())
}
```

### Changing an entry before it is saved

You change an entry just before it is saved with `tap()`. The callback receives an `ActivityDraft` with every field of the entry, and your changes apply in the order you call the builder methods, so a `tap()` after `with_properties()` sees those properties:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_tapped(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let activity = logger
        .log("updated post")
        .performed_on("post", 7)
        .tap(|draft| {
            draft.description = "Post updated by an editor".to_string();
            draft.properties = Some(serde_json::json!({ "reviewed": true }));
        })
        .save()
        .await?;

    assert_eq!(activity.description, "Post updated by an editor");
    assert_eq!(activity.property("reviewed"), Some(&serde_json::json!(true)));

    Ok(())
}
```

### Validation

Entries are validated when they are saved, after `tap()` has run, so a tapped entry cannot slip past the checks. The rules are:

- Log names, subject and causer types, events, batch ids, and property keys are capped at 255 characters.
- Descriptions are capped at 10000 characters.
- Properties are capped at 4 MiB of serialized JSON (`MAX_PROPERTIES_BYTES`).
- A subject or causer must be a type and id pair or neither, never half a pair.
- Binary and vector column values over 8192 elements are recorded by size instead of expanding into the audit row.

A save that breaks a rule returns an error and writes nothing.

## Change Diffs

You compute a diff between two attribute maps with `diff()`, in `src/activity.rs`. It returns `{"attributes": {...}, "old": {...}}` with only the keys that changed, were added, or were removed:

```rust
use rupirate::activitylog::diff;

fn compute_diff() {
    let old = serde_json::json!({ "title": "Old", "views": 1 })
        .as_object()
        .unwrap()
        .clone();
    let new = serde_json::json!({ "title": "New", "views": 1 })
        .as_object()
        .unwrap()
        .clone();

    let properties = diff(&old, &new);
    assert_eq!(properties["attributes"], serde_json::json!({ "title": "New" }));
    assert_eq!(properties["old"], serde_json::json!({ "title": "Old" }));
}
```

The unchanged `views` key appears in neither map. You attach the diff with `with_changes()`, which computes it for you, and you read the two halves back with `Activity::attributes()` and `Activity::old()`. Both return `None` when the entry stored no diff:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_the_diff(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let old = serde_json::json!({ "title": "Old", "views": 1 })
        .as_object()
        .unwrap()
        .clone();
    let new = serde_json::json!({ "title": "New", "views": 1 })
        .as_object()
        .unwrap()
        .clone();

    let activity = logger
        .log("updated post")
        .performed_on("post", 7)
        .caused_by("user", 3)
        .with_changes(&old, &new)
        .event("updated")
        .save()
        .await?;

    assert_eq!(activity.attributes().unwrap()["title"], "New");
    assert_eq!(activity.old().unwrap()["title"], "Old");

    Ok(())
}
```

The diff compares values shallowly. A nested object that changed in one key is recorded as the whole new object against the whole old object.

## Querying the Log

You query the log with `ActivityQuery` in `src/query.rs`, reached through `logger.query()`. Filters combine with AND, so one query answers "updates to this post by this user in the moderation log" instead of three list calls intersected by hand. Entries come back newest first, and the limit is clamped to the range 1 to 1000, so a limit of `0`, a negative limit, or a very large limit cannot return zero rows or an unbounded list.

| Filter | Result |
|---|---|
| `subject(type, id)` | Activities performed on one model. |
| `causer(type, id)` | Activities caused by one model. |
| `anonymous_causer()` | Activities with no causer model. |
| `in_log(log_name)` | Activities in one log name. |
| `event(event)` | Activities with one event name. |
| `batch(batch_uuid)` | Activities in one batch. |
| `limit(n)` / `offset(n)` | Page size (1 to 1000) and entries to skip. |
| `oldest_first()` | Oldest entries first instead of newest. |

You finish with `get()` for the page, `first()` for one entry, or `count()` for how many entries match, ignoring limit and offset:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn query_the_log(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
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
    let oldest = logger.query().subject("post", 7).oldest_first().first().await?;

    assert!(total >= for_post.len() as i64);
    assert!(latest.is_some() || total == 0);
    assert!(oldest.is_some() || total == 0);
    let _ = (by_user, combined);

    Ok(())
}
```

### One entry by id

One entry by id is `logger.find(id)`, and deleting one entry is `logger.delete(id)`, which returns whether a row was removed:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn find_and_delete(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let activity = logger.log("updated post").performed_on("post", 7).save().await?;

    let found = logger.find(activity.id).await?;
    assert_eq!(found.unwrap().id, activity.id);

    assert!(logger.delete(activity.id).await?);
    assert!(!logger.delete(activity.id).await?);
    assert!(logger.find(activity.id).await?.is_none());

    Ok(())
}
```

The flat list methods (`all`, `in_log`, `for_event`, `activities_for`, `activities_by`, `activities_in_batch`) remain as deprecated shims. Use `logger.query()` in new code.

## Batches

You group the entries of one unit of work with a batch id, so a request that touches several models leaves one group you can read back together. The logger keeps no request scope of its own: you start the batch, log through it, and read the group back. The batch class is `ActivityBatch` in `src/batch.rs`:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_a_batch(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let batch = logger.batch();

    batch.log("created post").performed_on("post", 7).caused_by("user", 3).save().await?;
    batch.log("notified author").performed_on("post", 7).by_anonymous().save().await?;

    let grouped = batch.activities(25).await?;
    assert_eq!(grouped.len(), 2);
    assert_eq!(grouped[0].batch_uuid.as_deref(), Some(batch.uuid()));

    Ok(())
}
```

The batch id is a fresh UUID v4 string, read it with `batch.uuid()`. You reopen the same batch later with `logger.batch_with_id(uuid)`, and you combine it with the other filters through `batch.query()`. Entries outside the batch have a `None` `batch_uuid` and never appear in the group. You can also put one manual entry in a batch with `in_batch(uuid)` on the entry builder. The caller-owned form remains as a deprecated shim: `ActivityLogger::start_batch()` returns an id you pass to `in_batch()` on every entry.

## Automatic Model-Event Logging

You log a model's creates, updates, and deletes automatically from the framework's model events. The framework dispatches `Created`, `Updated`, and `Deleted` after single-model writes, and `Updated` carries the old and new value of every changed column. The machinery is in `src/model_logging.rs` and `src/model_events.rs`.

### Implementing LogsActivity

You implement `LogsActivity` on the model. Only `activity_subject_id()` is required. The blog's `Post` model looks like this:

```rust
use laravel::model::model;
use rupirate::activitylog::{LogOptions, LogsActivity};

#[model]
pub struct Post {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub views: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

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

The defaults suit a plain `#[model]` struct. The subject type is the model's morph name, so `Post` logs as `"post"`. The attributes are the model's real columns, read through `Model::META.columns`, so relation fields are never logged. Without an `activity_options` override, the options are `LogOptions::defaults()`, which logs every attribute of every event. You override `activity_subject_type()` when the stored type should differ from the morph name, and `activity_attributes()` when a column needs a different JSON shape.

### Wiring the listeners

You call the model-event logger from the model's listeners. Listeners take the event and an injected `ActivityLogger`, and the causer is yours to pass: the framework does not tell the listener who the current user is.

```rust
// doccheck: skip - needs the Post model from the section above in scope.
use laravel::container::Inject;
use laravel::event::{listener, Event};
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

You pass the causer as `Some(("user", user_id))` when you know it. Each helper returns `Ok(None)` without writing when logging is off or the options suppress the entry, and `Ok(Some(activity))` when it wrote. The created entry stores all logged attributes with an empty `old` map. The updated entry stores a diff. The deleted entry stores the attributes as they were. The flat `log_model_created`, `log_model_updated`, and `log_model_deleted` methods on the logger remain as deprecated shims.

**Note:** bulk updates and query deletes never instantiate models, so they dispatch no events and are not logged automatically. Load the models and update them one by one when the audit trail must see them. A queued `Updated` listener holds only the names of the changed columns, not their values, so the update helper panics there. Read the values in a listener that is not queued.

### LogOptions

You build the options from `LogOptions::defaults()` and chain the fluent methods. The full list is in `src/model_logging.rs`:

| Method | Effect |
|---|---|
| `log_only([...])` | Log only these attributes. `"*"` means every attribute. |
| `log_all()` | Log every attribute, clearing earlier `log_only` and `log_except` lists. |
| `log_except([...])` | Never log these attributes. |
| `redact([...])` | Record these attributes as changed, storing `"[redacted]"` instead of the value. |
| `allow_sensitive_values()` | Store sensitive-named attributes with their real values. |
| `log_only_dirty()` | On updates, log only the attributes that actually changed. |
| `dont_log_if_attributes_changed_only([...])` | Skip the update when only these attributes changed. |
| `dont_submit_empty_logs()` | Skip the entry when no attribute is left to log. |
| `use_log_name(name)` | Write this model's entries to another log. |
| `record_events([...])` | Record only these events. The default is created, updated, and deleted. |
| `do_not_record_events([...])` | Never record these events. |
| `set_description_for_event(fn)` | Build the description from the event name. |

### Logging only some attributes

You whitelist the attributes that may appear in the log. This is where you keep secrets out of the audit trail: never log passwords, tokens, or encrypted payloads. As a backstop, attributes whose names look sensitive (`password`, `remember_token`, anything containing `secret`, `token`, `api_key`, `private_key`, `credit_card`, `cvv`, or `ssn`) are stored as `"[redacted]"` by default, so automatic logging never copies a credential into the audit table. You redact personal data the same way with `redact(["email"])`, and you opt out of the backstop with `allow_sensitive_values()` only when a sensitive-named column is not actually a credential.

```rust
use rupirate::activitylog::LogOptions;

fn post_options() -> LogOptions {
    LogOptions::defaults()
        .log_only(["title", "body", "status"])
        .log_except(["internal_notes"])
        .redact(["author_email"])
}
```

You add `log_only_dirty()` when an update should log only the attributes that changed, instead of every whitelisted attribute with its current value:

```rust
use rupirate::activitylog::LogOptions;

fn dirty_options() -> LogOptions {
    LogOptions::defaults().log_only(["title", "body"]).log_only_dirty()
}
```

### Suppressing entries

You skip an update entirely when only uninteresting attributes changed, for example the timestamp column the framework refreshes on every write:

```rust
use rupirate::activitylog::LogOptions;

fn quiet_options() -> LogOptions {
    LogOptions::defaults()
        .log_only(["title", "body"])
        .dont_log_if_attributes_changed_only(["updated_at"])
}
```

You skip entries with nothing left to log by adding `dont_submit_empty_logs()`. This matters when `log_only` names attributes the update did not touch: without it, the update still writes an entry with empty attributes.

```rust
use rupirate::activitylog::LogOptions;

fn status_options() -> LogOptions {
    LogOptions::defaults()
        .log_only(["status"])
        .log_only_dirty()
        .dont_submit_empty_logs()
}
```

You record only some events with `record_events()`, or exclude some with `do_not_record_events()`:

```rust
use rupirate::activitylog::LogOptions;

fn delete_only_options() -> LogOptions {
    LogOptions::defaults().record_events(["deleted"])
}
```

### Custom descriptions and log names

You build the description from the event name with `set_description_for_event()`, and you send a model's entries to another log with `use_log_name()`:

```rust
use rupirate::activitylog::LogOptions;

fn described_options() -> LogOptions {
    LogOptions::defaults()
        .set_description_for_event(|event| format!("a post was {event}"))
        .use_log_name("blog")
}
```

The created entry for a post then reads `"a post was created"` and lands in the `"blog"` log.

### Logging from hand-built maps

You log an update from maps you built yourself with `updated_with_maps()` on the model-event logger. Use it when the framework's `Changes` value cannot carry what you need, for example a JSON column: the `Changes` conversion reads JSON columns as `null`, because the framework keeps a JSON value encoded and opaque. The method takes the same model and causer as `updated()`:

```rust
// doccheck: skip - needs a Post value from the blog app in scope.
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn log_from_maps(
    logger: Inject<ActivityLogger>,
    post: &Post,
) -> laravel::Result<()> {
    let old = serde_json::json!({ "title": "Old", "meta": { "tags": ["rust"] } })
        .as_object()
        .unwrap()
        .clone();
    let new = serde_json::json!({ "title": "New", "meta": { "tags": ["rust", "laravel"] } })
        .as_object()
        .unwrap()
        .clone();

    logger
        .model_events()
        .updated_with_maps(post, &old, &new, Some(("user", 3)))
        .await?;

    Ok(())
}
```

You can also override `LogsActivity::activity_attributes()` on the model and build the attribute map with serde yourself. That override feeds every helper, including the created and deleted ones.

## Cleanup

You delete old entries with `activitylog:clean`, in `src/commands.rs`. It deletes entries older than the configured retention and prints how many rows it removed:

```bash
cargo run -- activitylog:clean
# Deleted 12 activity entries older than 365 days.
```

You override the retention for one run with `--days`:

```bash
cargo run -- activitylog:clean --days 30
```

You call the same logic from code with `ActivityCleaner` in `src/cleaner.rs`, reached through `logger.cleaner()`:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

async fn clean_the_log(logger: Inject<ActivityLogger>) -> laravel::Result<()> {
    let deleted = logger.cleaner().older_than_retention().await?;
    let older = logger.cleaner().older_than(30).await?;
    let _ = (deleted, older);
    Ok(())
}
```

Both run one `DELETE ... WHERE created_at < cutoff` statement, so a large log is not loaded into memory row by row. A retention of `u32::MAX` days underflows the cutoff computation and falls back to the Unix epoch, so nothing is older and nothing is deleted. A retention of 0 days deletes every entry created before now, so the command refuses it without `--force`:

```bash
cargo run -- activitylog:clean --days 0 --force
```

The flat `clean()` and `clean_older_than(days)` methods remain as deprecated shims.

## Disabling Logging

You switch logging off for the whole package with `ACTIVITYLOG_ENABLED=false`, or at runtime with `set_logging_enabled(false)` on the logger:

```rust
use laravel::container::Inject;
use rupirate::activitylog::ActivityLogger;

fn toggle_logging(logger: Inject<ActivityLogger>) {
    logger.set_logging_enabled(false);
    assert!(!logger.logging_enabled());
    logger.set_logging_enabled(true);
    assert!(logger.logging_enabled());
}
```

A manual save while logging is off fails with an error, so a disabled logger never silently drops a manual entry. Automatic model-event logging skips silently instead: the helper returns `Ok(None)`. Call `set_logging_enabled(true)` to turn logging back on, and read the current state with `logging_enabled()`.

## Configuration

The config struct is `ActivityLogConfig` in `src/config.rs`. Every setting is an env var, read when the provider's config hook runs:

| Env var | Default | Effect |
|---|---|---|
| `ACTIVITYLOG_DEFAULT_LOG` | `default` | Log name used when an entry does not name one. |
| `ACTIVITYLOG_RETENTION_DAYS` | `365` | Entries older than this many days are removed by `activitylog:clean`. |
| `ACTIVITYLOG_ENABLED` | `true` | Master switch. When `false`, manual saves fail and automatic model-event logging is skipped. |

You override the section in `src/config/` like any other config section.

### Building the logger in code

You can also build a logger in code instead of resolving the singleton, with named settings instead of positional arguments:

```rust
use rupirate::activitylog::ActivityLogger;

fn build_in_code() -> ActivityLogger {
    ActivityLogger::builder()
        .default_log("blog")
        .retention_days(90)
        .enabled(true)
        .build()
}
```

The builder defaults match the config section: the `default` log, 365 days of retention, logging enabled. `ActivityLogger::new(default_log, retention_days, enabled)` remains supported, and `ActivityLogger::from_config(&ActivityLogConfig)` is how the provider builds the singleton.

## API Reference

### ActivityLogger

| Method | What it does |
|---|---|
| `log(description)` | Start a manual entry. Returns a `LogEntry`. |
| `query()` | Start a composable query. Returns an `ActivityQuery`. |
| `cleaner()` | Retention cleanup. Returns an `ActivityCleaner`. |
| `batch()` / `batch_with_id(uuid)` | Start a batch, or reopen one by id. Returns an `ActivityBatch`. |
| `model_events()` | Automatic model-event logging. Returns a `ModelEventLogger`. |
| `find(id)` | One entry by id, or `None`. |
| `delete(id)` | Delete one entry. Returns whether a row was removed. |
| `retention_days()` | The configured retention in days. |
| `logging_enabled()` / `set_logging_enabled(bool)` | Read or set the master switch at runtime. |
| `builder()` | Build a logger with named settings. |
| `new(default_log, retention_days, enabled)` | Build a logger positionally. |
| `from_config(&ActivityLogConfig)` | Build from package config. |

### LogEntry

| Method | What it does |
|---|---|
| `performed_on(type, id)` / `on(type, id)` | Set the subject. |
| `caused_by(type, id)` / `by(type, id)` | Set the causer. |
| `caused_by_anonymous()` / `by_anonymous()` | Set no causer model. |
| `with_properties(value)` | Replace the whole properties object. |
| `with_property(key, value)` | Merge one key into the properties. |
| `with_changes(&old, &new)` | Store the diff of two attribute maps as properties. |
| `event(name)` | Set the event name. |
| `in_log(name)` | Set the log name. |
| `in_batch(uuid)` | Put the entry in a batch. |
| `created_at(timestamp)` | Store a custom `created_at`. |
| `tap(fn)` | Change the `ActivityDraft` just before saving. |
| `save()` | Validate and write the entry. Returns the `Activity`. |

### ActivityQuery

| Method | What it does |
|---|---|
| `subject(type, id)`, `causer(type, id)`, `anonymous_causer()` | Filter by subject or causer. |
| `in_log(name)`, `event(name)`, `batch(uuid)` | Filter by log name, event, or batch. |
| `limit(n)`, `offset(n)` | Page size (clamped to 1 to 1000) and entries to skip. |
| `oldest_first()` | Oldest entries first instead of newest. |
| `get()` | The matching page, newest first by default. |
| `first()` | The first matching entry, or `None`. |
| `count()` | How many entries match, ignoring limit and offset. |

`ActivityCleaner` has `older_than_retention()` and `older_than(days)`, both returning how many rows were deleted. `ActivityBatch` has `log(description)`, `uuid()`, `activities(limit)`, and `query()`. `ModelEventLogger` has `created(model, causer)`, `updated(model, changes, causer)`, `updated_with_maps(model, old, new, causer)`, and `deleted(model, causer)`, each returning `Ok(Some(activity))` when it wrote and `Ok(None)` when logging is off or the options suppress the entry.

### Activity

| Field or method | What it holds |
|---|---|
| `id`, `description`, `created_at`, `updated_at` | The entry itself. |
| `log_name`, `event`, `batch_uuid` | Optional grouping fields. |
| `subject_type`, `subject_id` | What the entry happened to. |
| `causer_type`, `causer_id` | Who caused it. |
| `properties` | The stored JSON, or `None`. |
| `property(key)` | One custom property by key. |
| `attributes()` / `old()` | The two halves of a stored diff. |

The free function `diff(&old, &new)` computes a diff without logging it, and `db_value_to_json(value)` converts one framework database value to JSON the same way automatic logging does.

## Limitations

- Automatic logging reads JSON columns as `null`. The framework keeps a JSON value encoded and opaque, with no public reader, so its content cannot be recovered from a `Changes` entry. Override `activity_attributes` with a serde-based map, or call `updated_with_maps` with maps built by hand.
- Subject and causer ids are `i64`. Models with non-integer keys cannot be automatic subjects, because the table stores `subject_id` and `causer_id` as big integers.
- The logger keeps no request scope, so a batch id is caller-managed. Hold the `logger.batch()` value, or its `batch.uuid()`, for the unit of work.
- Bulk updates and query deletes dispatch no model events and are not logged automatically. A queued `Updated` listener holds only changed column names, so the update helper cannot read values there.
- Properties are capped at 4 MiB of serialized JSON per entry. Keep what you log proportional to what the audit trail needs, and never log passwords, tokens, or encrypted payloads in manual entries: they store exactly the properties you pass. Sensitive-named attributes are redacted by default in automatic logging only.
- The database paths are verified on SQLite. The queries use the framework query builder, but they have not been run live on Postgres or MySQL.
- There is no logger-level `use_log()` that changes the default log for later entries. The logger is a shared singleton, so a mutable default would race between requests. Name the log per entry with `in_log()` or per model with `LogOptions::use_log_name()`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-activitylog/LICENSE).
