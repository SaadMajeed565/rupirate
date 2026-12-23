# rupirate-pulse

- [Introduction](#introduction)
- [Installation](#installation)
  - [Recorder features](#recorder-features)
  - [Migrations](#migrations)
- [Getting Started](#getting-started)
- [Recorders](#recorders)
  - [Usage and slow routes](#usage-and-slow-routes)
  - [Slow queries](#slow-queries)
  - [Slow jobs](#slow-jobs)
  - [Exceptions](#exceptions)
  - [Recording by hand](#recording-by-hand)
- [Cards](#cards)
  - [Queue depths](#queue-depths)
  - [Server snapshot](#server-snapshot)
- [Queue Operations](#queue-operations)
  - [Job metrics](#job-metrics)
  - [Failed jobs](#failed-jobs)
  - [Supervisor pools](#supervisor-pools)
- [Scheduled Tasks](#scheduled-tasks)
- [The Dashboard](#the-dashboard)
  - [Enabling the dashboard](#enabling-the-dashboard)
  - [Dashboard routes](#dashboard-routes)
  - [Your own dashboard handlers](#your-own-dashboard-handlers)
- [Storage, Buffering, and Sampling](#storage-buffering-and-sampling)
- [Commands](#commands)
- [Security Model](#security-model)
- [Configuration](#configuration)
  - [Building the service in code](#building-the-service-in-code)
- [Migrating from rupirate-horizon](#migrating-from-rupirate-horizon)
- [API Reference](#api-reference)
  - [Pulse](#pulse)
  - [Summary and queue types](#summary-and-queue-types)
  - [PulseError](#pulseerror)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-pulse` is the in-app performance and queue-operations layer for your Laravel Rust application. It records which routes, queries, and jobs got slow, what is throwing, how your queues are moving, which jobs failed, and whether your scheduled tasks ran, then shows all of it as cards on one dashboard.

The core pieces are:

- **`Pulse`**, the entry point and the bounded recording buffer. You resolve it from the container and take the recorder or card you need from it.
- **Recorders**, one type per signal: `Usage`, `SlowRoutes`, `SlowQueries`, `SlowJobs`, and `Exceptions`. Recorders sanitize and buffer. They never write to the database and never fail the work they observe.
- **Queue operations**: `JobMetrics` for throughput, outcomes, and runtimes; `Queues` for current depths; `FailedJobs` for inspection, deletion, and opt-in retry; and `Supervisors` for worker pools rendered as commands.
- **Scheduled tasks**: `ScheduledTasks` records each task's last run, duration, and outcome from the framework scheduler events and judges it against its expected schedule, so a task that stops firing reports as missed instead of silently absent.
- **Cards**: queue depths and a live `Servers` snapshot, read at dashboard time.
- **`Aggregates`**, the minute-bucket storage behind the summary cards.
- **`DashboardAuth`** and the `require_pulse_token` middleware, the one gate on the dashboard. The dashboard is off by default and refuses everyone until a token is set.

Recording is fail-open and bounded. A recorder pushes a sanitized entry into a capped in-memory buffer, a background loop flushes the buffer into minute aggregates in your database, and a full buffer drops entries and counts the loss instead of blocking your application. Storage is bounded by distinct keys times minutes kept, never by requests served or jobs run.

```mermaid
flowchart LR
    R[Request middleware] --> B[Bounded buffer]
    Q[Query listener] --> B
    J[Job events] --> B
    B -->|background flush| A[(pulse_aggregates)]
    J --> M[(pulse_job_metrics)]
    S[Scheduler events] --> T[(pulse_scheduled_tasks)]
    S --> B
    T --> D
    A --> D[Dashboard and summary]
    M --> D
```

This guide uses one example throughout: a shop application. Its checkout page at `/checkout` feels slow, its `SendInvoice` job runs on the `database` connection's `invoices` queue, and that queue is backing up. Pulse shows the slow route, the slow query behind it, the exceptions it throws, the queue depth and oldest pending invoice, and the failed invoices. Swap in your own routes, queues, and jobs. The flow stays the same.

Dependency health checks belong to `rupirate-health` and external marketing analytics to `rupirate-analytics`. Pulse keeps the running application's own signals.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["pulse"] }
```

```bash
# Or with cargo:
cargo add rupirate --features pulse
```

Or install the crate directly:

```toml
[dependencies]
rupirate-pulse = "0.3.0"
```

Examples in this guide use the facade paths (`rupirate::pulse::...`). If you installed the crate directly, use `rupirate_pulse::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::pulse::PulseServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PulseServiceProvider);
});
```

The provider discovers the `PULSE_*` configuration, registers one `Pulse` service, registers the migrations and the `pulse:prune` and `pulse:summary` commands, and validates the configuration at boot. A bad setting fails the boot with a message naming the setting. At boot it also registers the slow-query listener, hands the queues card the framework queue manager, and starts the background flush loop in every process that records, web, worker, or console. With the `queues` feature it listens to the framework `JobProcessed` event for slow jobs and job metrics. With the `schedule` feature it listens to the framework scheduler events for scheduled-task starts, finishes, and skips. It registers the dashboard routes only when `PULSE_DASHBOARD_ENABLED=true`.

Then run the migrations:

```bash
cargo run -- migrate
```

### Recorder features

Which recorders compile is a cargo feature choice. All four families are on by default, and the facade install gets all four:

| Feature | What it records |
|---|---|
| `requests` | The `record_pulse` middleware, request usage, slow routes, and exceptions. |
| `queries` | Slow queries, through the framework database listener. |
| `queues` | Slow jobs, queue depths, job metrics, failed-job inspection and retry, and supervisor pools. |
| `schedule` | Scheduled-task monitoring: registration, run recording from the scheduler events, and missed and late detection. |

A queue-only install records no routes or queries. It is a direct install with the other families turned off:

```toml
[dependencies]
rupirate-pulse = { version = "0.3.0", default-features = false, features = ["queues"] }
```

An application-only install drops `queues` the same way. Every combination carries the same dependency tree. The features gate the code surface, not the install size.

### Migrations

The package ships three migration files:

| File | What it does |
|---|---|
| `database/migrations/2026_12_15_000001_create_pulse_aggregates_table.rs` | Creates `pulse_aggregates`: one row per minute bucket, signal kind, and sanitized key, with a unique key on those three columns. |
| `database/queue_migrations/2026_12_18_000001_create_pulse_job_metrics_table.rs` | Creates `pulse_job_metrics`, with the `queues` feature: one row per minute bucket, connection, queue, job, and outcome. |
| `database/schedule_migrations/2026_12_21_000001_create_pulse_scheduled_tasks_table.rs` | Creates `pulse_scheduled_tasks`, with the `schedule` feature: one row per monitored task, holding its expected schedule and last run. |

The aggregate tables aggregate at write time. A busy minute increments counters on existing rows instead of adding a row per request or per job. `pulse_scheduled_tasks` holds one state row per task. Its run history aggregates into `pulse_aggregates` like every other signal.

## Getting Started

Attach the `record_pulse` middleware to the routes you want measured. In the shop, that is the checkout route:

```rust
use laravel::routing::Router;
use laravel::Application;
use rupirate::pulse::{record_pulse, PulseServiceProvider};

async fn checkout() -> &'static str {
    "checkout"
}

fn app() {
    Application::configure()
        .with_providers(|providers| {
            providers.add(PulseServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/checkout", checkout).middleware(record_pulse);
            });
        });
}
```

**Note:** The framework gives packages no global-middleware registration, so attachment is explicit. A route without the middleware is not measured. Attach it to your `web` and `api` groups to measure the whole application.

Register the shop's scheduled tasks so a task that never fires is visible. Registration is explicit, one call per task, covered in [Scheduled Tasks](#scheduled-tasks) below.

Slow queries, slow jobs, job throughput, and scheduled-task runs need no wiring. The provider registers on the framework query listener and job events at boot, in every process that registers the provider. Register the provider in your worker processes too, or their jobs record nothing.

Watch the shop's invoice queue by naming it in the environment:

```bash
PULSE_QUEUES=database:invoices
```

Read the last hour back in code. `pulse.summary(...)` flushes the buffer first, so the cards include the current minute:

```rust
use laravel::container::Inject;
use rupirate::pulse::Pulse;

async fn shop_report(pulse: Inject<Pulse>) -> laravel::Result<()> {
    let summary = pulse.summary(3600).await?;
    println!(
        "Last hour: {} requests, {} exceptions",
        summary.total_requests, summary.total_exceptions
    );
    for totals in &summary.slow_routes {
        println!(
            "slow route {}: {} time(s), max {} ms",
            totals.key, totals.count, totals.max_duration_ms
        );
    }
    for totals in &summary.slow_queries {
        println!(
            "slow query {}: {} time(s), max {} ms",
            totals.key, totals.count, totals.max_duration_ms
        );
    }

    let queues = pulse.job_metrics().summary(3600).await?;
    println!(
        "Jobs: {} attempts, {} failed ({:.1}% failure rate)",
        queues.totals.attempts,
        queues.totals.failed,
        queues.totals.failure_rate * 100.0
    );

    for depth in pulse.queues().depths().await {
        println!(
            "{}:{} pending {:?}, oldest pending at {:?}",
            depth.connection, depth.queue, depth.pending, depth.oldest_pending_at
        );
    }

    let failed = pulse.failed_jobs().list(25, 0).await?;
    println!("{} failed job(s) shown", failed.len());
    Ok(())
}
```

The window is in seconds and clamps to between 60 seconds and 31 days. Each summary card holds at most 10 keys when you read through `pulse.summary(...)`.

Enable the dashboard when you want the cards in a browser, and schedule pruning daily:

```bash
PULSE_DASHBOARD_ENABLED=true
PULSE_ACCESS_TOKEN=replace-with-a-long-random-token
```

```bash
cargo run -- pulse:prune
```

The rest of this guide takes each piece in turn, using the same shop.

## Recorders

Each signal is its own type, reached from `Pulse`: `usage()`, `slow_routes()`, `slow_queries()`, `slow_jobs()`, and `exceptions()`. The recorder types live in `src/recorders/`. Which of them exist depends on the features you compiled.

Recorders only sanitize and buffer. They never touch the database, never block on I/O, and never change the response or fail the job they observe.

### Usage and slow routes

The middleware in `src/middleware.rs` times every request it wraps, then feeds three recorders after the response is built. `Usage` records counts and durations per method and normalized path, subject to `PULSE_SAMPLE_RATE`. A request at or above `PULSE_SLOW_ROUTE_MS` (1000 ms by default) also records through `SlowRoutes`, regardless of sampling. A 5xx response records through `Exceptions`.

Paths normalize before recording. Identifier-shaped segments, such as numbers, UUIDs, emails, and long tokens, collapse to `{id}`, so `/users/42` and `/users/43` aggregate together under `GET /users/{id}` and no identifier is stored. The query string, headers, and body are never read.

Excluded path prefixes never record, so monitoring does not monitor itself. `PULSE_EXCLUDE_PATHS` defaults to `pulse,health,up`. The check matches whole prefixes: `/pulse` and `/pulse/api/summary` are excluded, `/pulse-check` is not.

You can also feed the recorders directly, for requests served outside the middleware:

```rust
use rupirate::pulse::Pulse;

fn record_checkout(pulse: &Pulse) {
    // Sampled usage, and a slow-route entry because 2400 ms is
    // past the default 1000 ms threshold.
    pulse.usage().record("GET", "/checkout", 2400);
    pulse.slow_routes().record("GET", "/checkout", 2400);
    // Below the threshold, this records usage only.
    pulse.slow_routes().record("GET", "/checkout", 120);
}
```

### Slow queries

The provider registers `SlowQueries` on the framework database listener, which reports every successful query with its elapsed time and SQL. Only queries at or above `PULSE_SLOW_QUERY_MS` (1000 ms by default) are fingerprinted and buffered. Everything else costs one comparison.

Recorded SQL is a fingerprint. String literals, numbers, and comments are removed, `IN (?, ?, ?)` collapses to `IN (?)`, and whitespace normalizes, so two executions of one query shape share a key and no literal value is stored. Query bindings are never read, so no bound value can reach storage. Pulse's own aggregate writes are ignored, so recording cannot feed itself.

For custom instrumentation, record a statement with an explicit duration:

```rust
use rupirate::pulse::Pulse;

fn record_query(pulse: &Pulse) {
    // Records under a fingerprint with the literal removed.
    pulse
        .slow_queries()
        .record_sql("SELECT * FROM orders WHERE email = 'ada@example.com'", 2400);
    // Below the default threshold: records nothing.
    pulse
        .slow_queries()
        .record_sql("SELECT * FROM orders WHERE id = 42", 10);
}
```

### Slow jobs

The provider listens to the framework `JobProcessed` event, which every worker attempt dispatches with its duration and outcome. Attempts at or above `PULSE_SLOW_JOB_MS` (1000 ms by default) record by job name through `SlowJobs`. This is the slow tail. Every attempt's throughput and outcome record through job metrics, covered below, from the same event.

For a custom worker, record an attempt with explicit fields:

```rust
use rupirate::pulse::Pulse;

fn record_invoice_job(pulse: &Pulse) {
    pulse.slow_jobs().record_attempt("SendInvoice", 3200);
}
```

### Exceptions

The middleware records every 5xx response by method, normalized path, and status, for example `GET /checkout 500`. Excluded paths are skipped.

Handled exceptions record explicitly, by name. The framework exposes no global exception-report hook a package can subscribe to, so your error handling calls the recorder:

```rust
use rupirate::pulse::Pulse;

fn record_payment_failure(pulse: &Pulse, error: &str) {
    pulse.exceptions().record("PaymentFailed", Some(error));
}
```

Only the name is stored by default. Set `PULSE_STORE_EXCEPTION_MESSAGES=true` to keep the message beside the name, sanitized and truncated either way. Messages carry user data. Names aggregate.

### Recording by hand

`Pulse::push` buffers one entry of your own kind and key:

```rust
use rupirate::pulse::Pulse;

fn record_export(pulse: &Pulse) {
    pulse.push("export", "nightly-report".to_owned(), 1500);
}
```

The kind must be a `&'static str`. Hand-pushed keys still pass the buffer's defenses: control characters are stripped and the key truncates to 191 characters. Entries of a kind the summary does not know are stored in `pulse_aggregates` but appear on no summary card. Read them back with `pulse.aggregates().buckets(since)`.

`pulse.buffered()` reports entries waiting in the buffer and `pulse.dropped()` reports entries dropped because the buffer was full, since boot. A rising dropped count means flushes cannot keep up. Raise `PULSE_BUFFER_CAPACITY` or lower `PULSE_SAMPLE_RATE`.

## Cards

Cards read live state at dashboard time. Nothing about them is stored.

### Queue depths

`pulse.queues().depths()` reads the current depth of every watched queue through the framework queue manager. Watched queues come from `PULSE_QUEUES`, as `connection:queue` pairs separated by commas. An entry without a connection uses the default connection, and an empty setting reports the default connection's `default` queue. At most 32 queues may be watched.

```rust
use rupirate::pulse::Pulse;

async fn invoice_depth(pulse: &Pulse) {
    for depth in pulse.queues().depths().await {
        println!(
            "{}:{} pending {:?}, delayed {:?}, reserved {:?}, oldest pending at {:?}, approximate {}",
            depth.connection,
            depth.queue,
            depth.pending,
            depth.delayed,
            depth.reserved,
            depth.oldest_pending_at,
            depth.approximate
        );
    }
}
```

Each `QueueDepth` carries the connection, the queue, pending, delayed, and reserved counts, the oldest pending job's dispatch time as Unix seconds, and whether the counts are estimates, as on SQS. The oldest-pending age is the wait-time signal: a growing age means workers are behind.

A driver that cannot count reports `None` depths rather than invented zeros. The `sync` and `discard` connections report real zeros, as the framework does. If the provider could not resolve a queue manager at boot, depths are `None` and the queue names still report.

### Server snapshot

`pulse.servers().snapshot()` reads a live snapshot of the host this process runs on: 1, 5, and 15 minute load averages, total and available memory, uptime, and the CPU count available to the process.

```rust
use rupirate::pulse::Pulse;

fn host(pulse: &Pulse) {
    let server = pulse.servers().snapshot();
    println!(
        "load {:?} / {:?} / {:?}, cpus {:?}",
        server.load_1m, server.load_5m, server.load_15m, server.cpus
    );
}
```

Values come from `/proc` on Linux at read time. Nothing is stored and no heartbeat daemon runs. Fields the platform does not expose are `None`, never invented. For a fleet view, run pulse on each host or export to your metrics system.

## Queue Operations

The `queues` feature is on by default and runs under the same provider, configuration, and dashboard as the performance recorders. Reach each concept from `Pulse`: `job_metrics()`, `queues()`, `failed_jobs()`, and `supervisors()`.

### Job metrics

Every job attempt the framework reports through `JobProcessed` aggregates into `pulse_job_metrics`: one row per minute, connection, queue, job, and outcome. Storage is bounded by queues times jobs times minutes kept, never by jobs run. Metrics live in your application database, and depths come from whichever driver each connection uses. There is no Redis assumption.

Outcomes record as the framework reports them, such as `succeeded`, `failed`, and `retrying`. `PULSE_QUEUE_RECORDING_ENABLED=false` stops throughput recording while keeping depths and failed-job inspection. `PULSE_ENABLED=false` stops everything. A recording failure is logged and swallowed. Monitoring must never fail the job it monitors.

Read a window back as a `QueueSummary`:

```rust
use rupirate::pulse::Pulse;

async fn invoice_metrics(pulse: &Pulse) -> laravel::Result<()> {
    let summary = pulse.job_metrics().summary(3600).await?;

    println!(
        "{} attempts, {} succeeded, {} failed, {} retrying",
        summary.totals.attempts,
        summary.totals.succeeded,
        summary.totals.failed,
        summary.totals.retrying
    );
    println!(
        "average {:.0} ms, max {} ms, failure rate {:.1}%",
        summary.totals.average_duration_ms,
        summary.totals.max_duration_ms,
        summary.totals.failure_rate * 100.0
    );

    // Totals per connection:queue and per job name.
    if let Some(invoices) = summary.queues.get("database:invoices") {
        println!("invoices queue: {} attempts", invoices.attempts);
    }
    if let Some(job) = summary.jobs.get("SendInvoice") {
        println!("SendInvoice: {} failed", job.failed);
    }

    // Attempts per minute, oldest first, for charting.
    for point in &summary.throughput {
        println!(
            "{}: {} attempts, {} failed",
            point.bucket_start, point.attempts, point.failed
        );
    }

    // When each queue last recorded an attempt, Unix seconds.
    for (queue, at) in &summary.last_activity {
        println!("{queue} last active at {at}");
    }
    Ok(())
}
```

`failure_rate` is the share of attempts that failed for good, from 0.0 to 1.0. Attempts that will retry count under `retrying`, not `failed`. `last_activity` is the worker signal the framework exposes. There is no worker registry to read, so recent activity is reported as activity, not dressed up as worker state.

For a custom worker, record an attempt with explicit fields and time:

```rust
use rupirate::pulse::Pulse;

async fn record_attempt(pulse: &Pulse) -> laravel::Result<()> {
    pulse
        .job_metrics()
        .record_attempt("database", "invoices", "SendInvoice", "succeeded", 240, 1_700_000_040)
        .await
}
```

Names truncate to 255 characters and the outcome to 64, so a pathological job name cannot bloat the table. The raw buckets are available through `pulse.job_metrics().buckets(since)`, oldest first, capped at 10,000 rows.

**Note:** Job metrics start when the provider is registered in the worker process. Jobs run by a process without the provider are not recorded, and sync jobs dispatch no job events.

### Failed jobs

The framework keeps failed jobs in a database table. `pulse.failed_jobs()` reads that table, named by `PULSE_FAILED_JOBS_TABLE` and checked as a plain identifier, and presents each job safe to show an operator.

The payload is never included. A `FailedJob` carries the id, connection, queue, the job name and display name when the payload parses, and the shape of its data: keys and value types only, never values. Job payloads routinely carry personal data and secrets. The error text is scrubbed of obvious secrets and truncated to `PULSE_ERROR_PREVIEW_CHARS` (500 by default), with `error_truncated` telling you whether it was cut. The full payload and error stay in the table, under your own access control.

```rust
use rupirate::pulse::Pulse;

async fn failed_invoices(pulse: &Pulse) -> laravel::Result<()> {
    let total = pulse.failed_jobs().count().await?;
    println!("{total} failed job(s) stored");

    // Newest first. The limit clamps to 1..=100.
    for job in pulse.failed_jobs().list(25, 0).await? {
        println!(
            "{} {}:{} {:?} failed at {}, retryable: {}",
            job.id, job.connection, job.queue, job.job_name, job.failed_at, job.retryable
        );
        println!("  data shape: {:?}", job.data_shape);
        println!("  error: {}", job.error_preview);
    }

    if let Some(job) = pulse.failed_jobs().find("01JEXAMPLEID").await? {
        println!("found {} on {}", job.id, job.queue);
    }
    Ok(())
}
```

Delete one failed job with `forget`. It returns whether a row was removed. Deleting is final. The payload goes with it:

```rust
use rupirate::pulse::Pulse;

async fn forget_one(pulse: &Pulse) -> laravel::Result<()> {
    let removed = pulse.failed_jobs().forget("01JEXAMPLEID").await?;
    println!("removed: {removed}");
    Ok(())
}
```

Retry is opt-in and narrow. Set `PULSE_RETRY_CONNECTION` to the one database queue connection whose failed jobs may retry, and pulse reinserts the payload into `PULSE_JOBS_TABLE` unchanged with attempts reset, then deletes the failed row:

```bash
PULSE_RETRY_CONNECTION=database
PULSE_JOBS_TABLE=jobs
```

```rust
use rupirate::pulse::Pulse;

async fn retry_one(pulse: &Pulse) -> laravel::Result<()> {
    pulse.failed_jobs().retry("01JEXAMPLEID").await
}
```

Each `FailedJob` reports `retryable` so your interface only offers the action where it works. An unknown id fails with `PulseError::FailedJobNotFound`. Retry while disabled, or for a job that failed on another connection, fails with `PulseError::RetryNotAllowed`. The framework exposes no public requeue for other drivers, and pulse does not fake one. Use the framework `queue:retry` command there.

**Warning:** A retried payload goes back exactly as stored. Its dispatch timestamp and deduplication id inside the payload are not refreshed, because the payload format is the framework's private shape.

If your application discards failed jobs and the table does not exist, reads fail with a framework error naming the table. The dashboard summary reports a failed count of 0 in that case rather than failing the whole summary.

### Supervisor pools

Workers are `queue:work` processes your process manager runs. The framework has no supervisor process or worker registry to configure, so a `SupervisorPool` declares what should run and renders the exact commands. Pulse does not start, stop, or balance processes it cannot see.

A pool is a name, a connection, its queues in priority order, a process count, and a concurrency. The shop runs three invoice workers, each running two jobs at a time, draining `high` before `invoices`:

```rust
use rupirate::pulse::{Pulse, PulseError, SupervisorPool};

fn shop_pools(pulse: &Pulse) -> Result<(), PulseError> {
    let supervisors = pulse.supervisors().with_pool(
        SupervisorPool::new("invoices", "database")
            .queues(&["high", "invoices"])
            .processes(3)
            .concurrency(2),
    )?;

    for (name, commands) in supervisors.commands()? {
        for command in commands {
            println!("{name}: cargo run -- {command}");
        }
    }
    Ok(())
}
```

This prints the same command three times, once per process:

```text
invoices: cargo run -- queue:work database --queue=high,invoices --concurrency=2
```

The framework worker claims jobs safely across processes, so a pool is one command run `processes` times under your process manager. Hand the commands to your process manager configuration or your deployment checklist.

Pool names, connections, and queues must be plain identifiers: letters, digits, dashes, and underscores, at most 64 characters. A pool holds 1 to 32 queues, 1 to 256 processes, and a concurrency of 1 to 256. Validation runs when you add a pool and when you render commands, so a rendered command never needs shell quoting and cannot smuggle flags. An invalid pool, or a pool name already taken, fails with `PulseError::InvalidInput` naming the broken rule. Defaults are one process, concurrency 1, and the `default` queue.

## Scheduled Tasks

The `schedule` feature is on by default. `pulse.scheduled_tasks()` monitors your scheduled tasks: when each last ran, how long it took, whether it succeeded, when it is expected next, and whether it missed its expected time.

The framework scheduler dispatches an event as each task starts, finishes, and is skipped, and each event carries the task name and its five-field cron expression. The provider listens to those events, so runs record themselves in the `schedule:run` process with no wiring. What the framework does not expose is the schedule itself. There is no registry a package can enumerate, so pulse cannot list a task that has never run unless you register it. Registration is explicit, one call per task, and it is what makes a task that never fires report as missed instead of absent.

Register at boot, beside the schedule definition. Registration is idempotent, keeps run history, and updates the schedule and grace when they change:

```rust
use rupirate::pulse::Pulse;

async fn register_tasks(pulse: &Pulse) -> laravel::Result<()> {
    pulse
        .scheduled_tasks()
        .monitor("emails:send")
        .cron("0 8 * * *")
        .register()
        .await?;
    pulse
        .scheduled_tasks()
        .monitor("reports:generate")
        .cron("0 6 * * MON-FRI")
        .grace_seconds(900)
        .register()
        .await
}
```

Name each task with `Task::name` in the schedule definition and register the same name. Without a name, the scheduler reports a command task by its full command line, arguments included, and the two spellings will not meet: the registered row would wait forever while runs accumulate under the command line. Task names are sanitized before storage like every recorded key, so a credential-shaped argument does not store its value.

The expression is the same five-field cron expression the framework runs, evaluated in UTC: minute, hour, day of month, month, and day of week, with lists, ranges, steps, month and weekday names, and the `L`, `W`, and `#` calendar forms. When both day fields are restricted, a day matching either field fires, as the framework does. An expression pulse cannot read fails registration with the field named, instead of monitoring against a guessed schedule.

Recurring work the cron scheduler does not drive, such as a tick or an external timer, registers on an interval instead. The interval counts from the last start, or from registration before the first run:

```rust
use rupirate::pulse::Pulse;

async fn register_heartbeat(pulse: &Pulse) -> laravel::Result<()> {
    pulse
        .scheduled_tasks()
        .monitor("cache:warm")
        .every_seconds(3600)
        .register()
        .await
}
```

A task nobody registered still appears after its first run, learned from its events with its expression included, and is judged from then on. Only the never-ran case needs registration.

### States: missed, late, due

Read every task and how it stands, missed and failed first:

```rust
use rupirate::pulse::{Pulse, TaskState};

async fn task_report(pulse: &Pulse) -> laravel::Result<()> {
    for task in pulse.scheduled_tasks().list().await? {
        println!(
            "{}: {:?}, last outcome {}, last duration {:?} ms, next expected {:?}",
            task.name,
            task.state,
            task.last_outcome,
            task.last_duration_ms,
            task.next_expected_at
        );
        if task.state == TaskState::Missed {
            println!("  missed its expected run at {:?}", task.expected_at);
        }
        if task.last_run_late {
            println!("  last run started {:?} seconds late", task.last_lateness_seconds);
        }
    }
    Ok(())
}
```

Each `ScheduledTask` carries the name, expression or interval, grace, state, registration time, last start and finish as Unix seconds, last duration, last outcome (`never`, `running`, `succeeded`, or `failed`), last exit code, last lateness, run, failure, and skip counts, the last skip time, the next expected run, and the expected time the task is due or missed for.

The state is one of:

| State | Meaning |
|---|---|
| `pending` | Registered, not yet due, and never run. |
| `ok` | Ran for its latest expected time and finished cleanly. |
| `running` | A run is in progress. |
| `due` | An expected time has passed within the grace period and no run has started for it yet. |
| `missed` | An expected time passed beyond the grace period with no run and no recorded skip for it. |
| `failed` | The last run failed and nothing newer is due. |
| `unknown` | Pulse cannot evaluate the schedule, because no expression or interval is registered or the expression cannot be read. Runs still record. Only the expectation is unknown. |

The grace period is how long past an expected time a run may start before the task counts as missed. It defaults to `PULSE_SCHEDULE_GRACE_SECONDS` (300 seconds) and a task may declare its own at registration with `grace_seconds(...)`, from 0 to 604800. Expectations start at registration: a task registered at noon for an 08:00 schedule owes nothing for that morning.

A run that starts past its grace period is late, not missed. `last_lateness_seconds` records how late it started against its expected time and `last_run_late` flags it past grace. Late is the warning before missed: a task creeping later each day is visible before it stops.

A due run the scheduler skips covers its expected time. A `when` or `skip` predicate, another runner claiming the task, and an overlap lock all dispatch a skipped event, and pulse records it in `skips` and `last_skipped_at`. A task your predicate holds back on weekends is not reported missed for Saturday.

A failed task dispatches a finished event and then a failed event. Pulse records the finish once, from the finished event, so failures never double count. A predicate or lock failure dispatches only the failed event and records no run. The task did not run, and missed detection says so.

State lives in `pulse_scheduled_tasks`, one row per task, because the scheduler records from its own process and the dashboard reads from another. Run history aggregates into `pulse_aggregates` under the `scheduled_task` and `scheduled_task_failed` kinds, so the summary cards rank tasks by longest run and by failures, and pruning bounds the history. `pulse:prune` also deletes task rows nobody has registered, run, or skipped within retention once they are due or missed. A monthly task still waiting for its next run is kept however old its last run is.

`PULSE_SCHEDULE_RECORDING_ENABLED=false` stops run recording while keeping registration and status reads. `PULSE_ENABLED=false` stops recording too. A recording failure is logged and swallowed. A listener error would fail `schedule:run`, and monitoring must never fail the task it monitors.

For a custom scheduler, record runs with explicit fields and time. `list_at` and `find_at` judge tasks as of an explicit time, which is how the package tests missed detection without waiting:

```rust
use rupirate::pulse::Pulse;

async fn record_run(pulse: &Pulse) -> laravel::Result<()> {
    let tasks = pulse.scheduled_tasks();
    tasks
        .record_start_at("emails:send", Some("0 8 * * *"), 1_797_840_000)
        .await?;
    tasks
        .record_finish_at("emails:send", Some("0 8 * * *"), true, 45_000, Some(0), 1_797_840_045)
        .await
}
```

**Note:** Scheduled-task runs record only in processes that register the provider. Register it in the application the scheduler runs, which is the same application that defines the schedule.

## The Dashboard

The dashboard shows the cards as one HTML page and as JSON. It is off by default, because it shows routes, SQL fingerprints, exceptions, queue depths and throughput, failed jobs, scheduled tasks, and host state.

### Enabling the dashboard

Enable it and set a token of at least 16 characters:

```bash
PULSE_DASHBOARD_ENABLED=true
PULSE_ACCESS_TOKEN=replace-with-a-long-random-token
```

Then present the token in the `X-Pulse-Token` header:

```bash
curl -H "X-Pulse-Token: replace-with-a-long-random-token" https://shop.example.com/pulse
```

Every dashboard route requires the token, compared in constant time. With no token set, the dashboard refuses everyone even when enabled. A disabled dashboard and a wrong token get the same refusal, so probing cannot tell them apart. `PULSE_DASHBOARD_PREFIX` moves the dashboard under another path prefix, such as `ops/pulse`.

Recorded keys are escaped at render time as well as sanitized at record time, so a hostile path or job name cannot become markup. Dashboard responses carry `cache-control: no-store` and `x-content-type-options: nosniff`, and the HTML page carries a `default-src 'none'` content security policy.

### Dashboard routes

With the default prefix, the routes are:

| Route | What it returns |
|---|---|
| `GET /pulse` | The cards as HTML: last hour requests and exceptions, load, dropped entries, slow routes, slow queries, slow jobs, exceptions, busiest routes, scheduled tasks with their states, queue depths, job throughput, and the newest 25 failed jobs. |
| `GET /pulse/api/summary?window=3600` | The cards as JSON: `summary`, `queues`, `server`, `buffered`, and `dropped`, plus `queue_summary` and `failed_count` with the `queues` feature and `scheduled_tasks` with the `schedule` feature. |
| `GET /pulse/api/failed?limit=50&offset=0` | Failed jobs as JSON, redacted. `queues` feature only. |
| `POST /pulse/api/failed/{id}/retry` | Retry one failed job. `queues` feature only, and only where retry is enabled. |
| `DELETE /pulse/api/failed/{id}` | Delete one failed job. `queues` feature only. |

The `window` parameter is in seconds, defaults to 3600, and clamps to between 60 seconds and 31 days. The failed list `limit` defaults to 50 and clamps to 1..=100.

Refusals map to HTTP statuses through `PulseError`: 403 for a missing or wrong token and for a disallowed retry, 404 for an unknown failed job id, and 422 for invalid input.

### Your own dashboard handlers

Authorization is a shared token, because the provider registers the dashboard without an application user type to authorize against. For session-based authorization, leave the dashboard disabled and mount your own handlers over the `Pulse` concepts behind your own auth middleware. The summary, depths, metrics, and failed jobs are all public API, as the examples above show.

To gate your own handlers with the same token check, use the `require_pulse_token` middleware or `pulse.dashboard_auth().authorized(presented)`:

```rust
use rupirate::pulse::Pulse;

fn may_see(pulse: &Pulse, presented: Option<&str>) -> bool {
    pulse.dashboard_auth().authorized(presented)
}
```

`authorized` is false when the dashboard is disabled, when no token is configured, and when no token is presented. It fails closed in every direction.

## Storage, Buffering, and Sampling

Aggregates live in `pulse_aggregates`, one row per minute, signal kind, and key. Job metrics live in `pulse_job_metrics`, one row per minute, connection, queue, job, and outcome. Scheduled-task state lives in `pulse_scheduled_tasks`, one row per monitored task. Signal kinds are `route`, `slow_route`, `slow_query`, `slow_job`, `exception`, `scheduled_task`, and `scheduled_task_failed`. `pulse:prune` deletes buckets older than `PULSE_RETENTION_DAYS` (7 by default) and scheduled-task rows gone stale. Schedule it daily. Aggregation bounds the storage, and pruning bounds the history.

Recorders push into a capped in-memory buffer, `PULSE_BUFFER_CAPACITY` entries (1024 by default). A background loop the provider starts flushes every `PULSE_FLUSH_SECONDS` (5 by default) in every process that records, so recording never writes to the database on the request path. Dashboard reads flush first, and you can flush by hand:

```rust
use rupirate::pulse::Pulse;

async fn flush_now(pulse: &Pulse) -> laravel::Result<()> {
    let flushed = pulse.flush().await?;
    println!("flushed {flushed} entries, {} dropped since boot", pulse.dropped());
    Ok(())
}
```

`flush` returns how many entries were written. A flush failure loses those entries. Recording is best-effort by design and never retries on the request path. `pulse.flush_if_due()` flushes when the configured interval has elapsed and logs failures instead of returning them, for custom flush scheduling.

One flush costs one upsert per distinct bucket, kind, and key, capped at 1024 distinct keys per flush. Excess entries drop with a log line, so hostile traffic minting unique paths cannot turn one flush into unbounded rows.

`PULSE_SAMPLE_RATE` keeps a percent of requests for usage, from 1 to 100. Sampling applies to usage only. Slow routes, slow queries, slow jobs, and exceptions always record. Sampled totals are therefore a share of traffic, not a census. At a rate of 10, `total_requests` counts roughly one request in ten.

**Warning:** Buffered entries are lost if the process exits before a flush. Pulse is operational signal, not an audit log. Do not build billing or compliance on it.

Reading the raw aggregate buckets is public API, newest first, capped at 20,000 rows so a dashboard request cannot load unbounded history:

```rust
use rupirate::pulse::Pulse;

async fn raw_buckets(pulse: &Pulse) -> laravel::Result<()> {
    let since = 1_700_000_000;
    for bucket in pulse.aggregates().buckets(since).await? {
        println!(
            "{} {} {}: {} time(s), max {} ms",
            bucket.bucket_start, bucket.kind, bucket.entry_key, bucket.count, bucket.max_duration_ms
        );
    }
    Ok(())
}
```

`pulse.aggregates().summary(window_seconds, per_card)` reads a summary with your own card size, at most 100 keys per card. `pulse.aggregates().prune()`, `pulse.job_metrics().prune()`, and `pulse.scheduled_tasks().prune()` delete old buckets and stale tasks directly and return the rows removed.

## Commands

| Command | What it does |
|---|---|
| `cargo run -- pulse:summary` | Prints the window's requests, exceptions, slow routes, slow queries, and exceptions, plus scheduled-task counts with missed and failed tasks named with the `schedule` feature, and job attempts, failures, and per-queue totals with the `queues` feature. `--window` sets the window in seconds and defaults to 3600. |
| `cargo run -- pulse:prune` | Deletes aggregate and job-metric buckets older than `PULSE_RETENTION_DAYS`, deletes stale scheduled tasks, and prints how many rows went. |

```bash
cargo run -- pulse:summary --window=3600
cargo run -- pulse:prune
```

## Security Model

- The dashboard is off by default, token-gated in constant time, and refuses everyone with no token set. A token shorter than 16 characters fails the boot.
- Recorded keys are sanitized before storage: normalized paths, fingerprinted SQL, truncated names, redacted exception text, and sanitized scheduled-task names, so a command line carrying a credential-shaped argument does not store its value. Query strings, headers, bodies, and query bindings are never read.
- Exception messages are off by default.
- Failed-job payloads show the job name and data shape only, never values. Error previews are scrubbed and truncated. Retry is disabled until one database connection is opted in.
- Dashboard rendering escapes every recorded key.
- Recording is bounded and fail-open: a capped buffer, a drop counter, sampling, per-flush key caps, and flush failures logged and swallowed. Instrumentation never breaks the application.
- The two configurable table names must be plain identifiers. Table names cannot be bound parameters, so the identifier check is the injection guard.
- The configuration holds the dashboard token and has no `Debug` implementation, so it cannot leak into a log line by accident. Never serialize or log `pulse.config()`.

## Configuration

Every setting is a `PULSE_*` environment variable, read into `PulseConfig` in `src/config.rs`. A bad value fails the boot with a message naming the setting.

| Env var | Default | Effect |
|---|---|---|
| `PULSE_ENABLED` | `true` | Whether recorders record at all. Off makes the middleware and listeners no-ops and stops job metrics. |
| `PULSE_DASHBOARD_ENABLED` | `false` | Register the dashboard routes. |
| `PULSE_DASHBOARD_PREFIX` | `pulse` | Path prefix the dashboard is served under. A plain path prefix, at most 64 characters. |
| `PULSE_ACCESS_TOKEN` | _(empty)_ | Token dashboard requests present in `X-Pulse-Token`. Empty refuses everyone. At least 16 characters when the dashboard is enabled. |
| `PULSE_DASHBOARD_WRITE_TOKEN` | _(empty)_ | Separate token for dashboard mutations (failed-job retry/delete), presented in `X-Pulse-Write-Token`. Empty disables dashboard mutations; must differ from the access token. |
| `PULSE_RETENTION_DAYS` | `7` | Days of minute aggregates and job metrics `pulse:prune` keeps, and how long a scheduled task may go unseen before it is stale. From 1 to 365. |
| `PULSE_SLOW_ROUTE_MS` | `1000` | A request at or above this duration also records as a slow route. From 1 to 3,600,000. |
| `PULSE_SLOW_QUERY_MS` | `1000` | A query at or above this duration records as a slow query. From 1 to 3,600,000. |
| `PULSE_SLOW_JOB_MS` | `1000` | A job attempt at or above this duration records as a slow job. From 1 to 3,600,000. |
| `PULSE_BUFFER_CAPACITY` | `1024` | Most entries the buffer holds between flushes. Past this, entries drop and count. From 1 to 100,000. |
| `PULSE_FLUSH_SECONDS` | `5` | Interval between background flushes, in seconds. At most 3600. Values below 1 clamp to 1. |
| `PULSE_SAMPLE_RATE` | `100` | Percent of requests recorded for usage, from 1 to 100. Slow routes and exceptions always record. |
| `PULSE_QUEUES` | _(empty)_ | Queues the dashboard reports depths for, as `connection:queue` pairs separated by commas. Empty reports the default connection's `default` queue. At most 32 queues. |
| `PULSE_EXCLUDE_PATHS` | `pulse,health,up` | Path prefixes never recorded, comma separated. At most 32 prefixes. |
| `PULSE_STORE_EXCEPTION_MESSAGES` | `false` | Keep the sanitized exception message beside the exception name. |
| `PULSE_QUEUE_RECORDING_ENABLED` | `true` | Record job attempts into `pulse_job_metrics`. `PULSE_ENABLED=false` turns this off too. |
| `PULSE_SCHEDULE_RECORDING_ENABLED` | `true` | Record scheduled-task runs from the scheduler events. `PULSE_ENABLED=false` turns this off too. Registration and status reads keep working. |
| `PULSE_SCHEDULE_GRACE_SECONDS` | `300` | How long past an expected time a scheduled run may start before the task counts as missed. From 0 to 604800. A task may declare its own grace at registration. |
| `PULSE_FAILED_JOBS_TABLE` | `failed_jobs` | The failed-jobs table to inspect. Must be a plain identifier. |
| `PULSE_JOBS_TABLE` | `jobs` | The jobs table a retry inserts into. Must be a plain identifier. |
| `PULSE_RETRY_CONNECTION` | _(empty)_ | The one queue connection whose failed jobs may retry. Empty disables retry entirely. |
| `PULSE_ERROR_PREVIEW_CHARS` | `500` | Longest failed-job error text shown, in characters. From 1 to 10,000. |

A shop tuning example:

```bash
PULSE_SLOW_ROUTE_MS=500
PULSE_SLOW_QUERY_MS=250
PULSE_SAMPLE_RATE=25
PULSE_QUEUES=database:invoices,database:default
PULSE_RETENTION_DAYS=14
```

### Building the service in code

The provider builds `Pulse` from the environment for the container. In tests, build it directly from a `PulseConfig`. Every field is public, and `PulseConfig::default()` carries the defaults above:

```rust
use rupirate::pulse::{Pulse, PulseConfig};

fn test_pulse() -> Pulse {
    let config = PulseConfig {
        slow_route_ms: 500,
        sample_rate: 25,
        ..PulseConfig::default()
    };
    config.validate().expect("valid pulse config");
    Pulse::new(config)
}
```

`config.validate()` returns an error naming the first unsafe setting. `config.watched_queues()` parses `PULSE_QUEUES` into `WatchedQueue` values, `config.is_excluded(path)` applies the excluded prefixes, and `config.prefix()` returns the dashboard prefix without slashes.

## Migrating from rupirate-horizon

Queue operations lived in a separate package, `rupirate-horizon`, before pulse 0.2.0. They are part of pulse now: one dashboard, one token, one configuration, and one command pair instead of two. For a queue-only install, use `default-features = false, features = ["queues"]` on a direct install, which records no routes or queries.

| rupirate-horizon 0.1 | rupirate-pulse 0.2 |
|---|---|
| `Horizon` / `HorizonServiceProvider` | `Pulse` / `PulseServiceProvider` |
| `HorizonConfig`, `HORIZON_*` env vars | `PulseConfig`, `PULSE_*` env vars. `HORIZON_RECORDING_ENABLED` becomes `PULSE_QUEUE_RECORDING_ENABLED`. Retention, dashboard, token, and queues keep their meaning under `PULSE_*`. |
| `HorizonError` | `PulseError`, with the same variants plus the pulse ones. |
| `horizon.metrics()` (`Metrics` / `Summary` / `Totals` / `MetricBucket`) | `pulse.job_metrics()` (`JobMetrics` / `QueueSummary` / `QueueTotals` / `JobMetricBucket`) |
| `horizon.queues().depths(&manager)` | `pulse.queues().depths()`, with the provider-resolved manager. `QueueDepth` also gains `oldest_pending_at` and `approximate`. |
| `horizon.failed_jobs()` / `horizon.supervisors()` | `pulse.failed_jobs()` / `pulse.supervisors()` |
| `/horizon`, `X-Horizon-Token`, `horizon:prune`, `horizon:summary` | `/pulse`, `X-Pulse-Token`, `pulse:prune`, `pulse:summary`. Failed-job endpoints sit under `/pulse/api/failed`. |
| `horizon_metrics` table | `pulse_job_metrics` table. Old data is not migrated. Drop the old table after upgrading. |

Pulse 0.1 users: `QueueDepth` gains `oldest_pending_at` and `approximate`, `PulseError` gains the failed-job variants, and the default install now also records job throughput and serves the failed-job dashboard endpoints. Retry stays disabled until `PULSE_RETRY_CONNECTION` is set. Turn off the `queues` feature or set `PULSE_QUEUE_RECORDING_ENABLED=false` to opt out of throughput recording.

## API Reference

### Pulse

`Pulse` lives in `src/pulse.rs`. Resolve it from the container, or build it with `Pulse::new(config)` in tests.

| Method | What it does |
|---|---|
| `config()` | The `PulseConfig` every recorder runs under. Holds the token. Never serialize or log it. |
| `usage()`, `slow_routes()`, `exceptions()` | Request recorders. `requests` feature. |
| `slow_queries()` | The slow-query recorder. `queries` feature. |
| `slow_jobs()`, `queues()`, `job_metrics()`, `failed_jobs()`, `supervisors()` | Queue operations. `queues` feature. |
| `scheduled_tasks()` | Scheduled-task monitoring: `monitor`, `list`, `find`, `prune`, and explicit run recording. `schedule` feature. |
| `servers()` | The server snapshot card. Always present. |
| `aggregates()` | Minute-bucket storage: `record`, `buckets`, `summary`, `prune`. |
| `dashboard_auth()` | Token authorization for your own handlers. |
| `summary(window_seconds)` | Flush, then read the dashboard `Summary`. Window clamps to 60 seconds to 31 days, 10 keys per card. |
| `push(kind, key, duration_ms)` | Buffer one entry by hand. |
| `flush()` | Write buffered entries. Returns how many were flushed. |
| `flush_if_due()` | Flush when the interval has elapsed, logging failures. |
| `buffered()` / `dropped()` | Entries waiting, and entries dropped since boot. |
| `in_sample()` | Whether this request is in the usage sample. |

Recorder methods: `Usage::record(method, path, duration_ms)`, `SlowRoutes::record(method, path, duration_ms)`, `Exceptions::record_response(method, path, status)`, `Exceptions::record(name, message)`, `SlowQueries::record_sql(sql, duration_ms)`, and `SlowJobs::record_attempt(job_name, duration_ms)`. None of them return a result. Recording never fails the caller.

### Summary and queue types

`Summary` (in `src/aggregates.rs`) carries `since`, the cards `routes`, `slow_routes`, `slow_queries`, `slow_jobs`, `exceptions`, `scheduled_tasks`, and `scheduled_task_failures` as `Vec<KeyTotals>`, and `total_requests` and `total_exceptions`. A `KeyTotals` is a `key`, a `count`, an `average_duration_ms`, and a `max_duration_ms`. Busiest routes rank by count. Slow cards rank by longest duration. Exceptions rank by count.

`QueueSummary` (in `src/job_metrics.rs`) carries `since`, overall `totals`, `queues` and `jobs` maps of `QueueTotals`, `throughput` points per minute, and `last_activity` per queue. A `QueueTotals` is `attempts`, `succeeded`, `failed`, `retrying`, `average_duration_ms`, `max_duration_ms`, and `failure_rate`.

`QueueDepth` (in `src/recorders/queues.rs`), `FailedJob` (in `src/failed_jobs.rs`), and `ScheduledTask` with `TaskState` (in `src/scheduled_tasks.rs`) are covered in their sections above. The cron evaluator is `Cron` in `src/cron.rs`: `Cron::parse(expression)`, `next_after(unix_seconds)`, and `previous_at_or_before(unix_seconds)`, all in UTC. `ServerSnapshot` (in `src/recorders/servers.rs`) carries the load, memory, uptime, and CPU fields, each optional.

### PulseError

`PulseError` lives in `src/error.rs`. Messages name the rule, never a recorded value.

| Variant | Meaning | HTTP status |
|---|---|---|
| `Unauthorized` | The dashboard is disabled, or the request carried no valid token. One refusal covers both. | 403 |
| `RetryNotAllowed` | Retry is disabled, or the job's connection is not the configured retry connection. | 403 |
| `FailedJobNotFound` | No failed job has this id. | 404 |
| `InvalidInput(String)` | The input was invalid, such as a malformed supervisor pool. | 422 |

`error.status()` returns the status and `error.into_laravel_error()` converts into a framework error carrying it.

## Limitations

- Request recording needs the middleware attached. A route without it is not measured.
- Handled exceptions record explicitly. Only 5xx responses record automatically.
- There is no cache hit/miss card and no per-user usage card. The framework exposes no cache event hook and no application user type for a package to read, so both are absent rather than faked.
- The server card is a live single-host snapshot from `/proc`, not stored fleet heartbeats. On platforms without `/proc`, its fields report as unknown.
- Buffered entries are lost on process exit before a flush, and a failed flush loses its entries. Pulse is operational signal, not an audit log.
- Sampled usage totals are a share of traffic, not a census, whenever `PULSE_SAMPLE_RATE` is below 100.
- The dashboard authorizes by shared token, not by user session. Mount your own handlers over the same concepts for session authorization.
- No worker registry exists in the framework, so pulse reports recent queue activity and depths, never invented worker state. Supervisor pools render commands. Your process manager runs them.
- Failed-job retry works only for a database queue connection you opt in, and the reinserted payload's dispatch timestamp and deduplication id are not refreshed. Other drivers keep `queue:retry`.
- Job metrics and slow jobs record only in processes that register the provider. Sync jobs dispatch no job events and record nothing.
- Scheduled-task monitoring needs explicit registration per task to report a task that never runs, because the framework exposes no schedule registry to enumerate. Unregistered tasks appear after their first run. Sub-minute repeat intervals are not carried on scheduler events, so a sub-minute task is judged on its cron expression, at minute grain.
- Scheduled-task runs record only in processes that register the provider, which includes the `schedule:run` process when the provider is registered in the application.
- The package test suite runs on SQLite. The aggregates, job-metrics, and scheduled-task SQL is plain upsert-style SQL and the migrations use the framework schema builder, but Postgres and MySQL have not been run live.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pulse/LICENSE).
