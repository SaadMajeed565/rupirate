# rupirate-pulse

[![crates.io](https://img.shields.io/crates/v/rupirate-pulse.svg)](https://crates.io/crates/rupirate-pulse)
[![downloads](https://img.shields.io/crates/d/rupirate-pulse.svg)](https://crates.io/crates/rupirate-pulse)
[![license](https://img.shields.io/crates/l/rupirate-pulse.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pulse/LICENSE)
[![docs.rs](https://docs.rs/rupirate-pulse/badge.svg)](https://docs.rs/rupirate-pulse)

Application performance and queue operations for Laravel Rust, in one package. Pulse records slow routes, slow queries, slow jobs, exceptions, and request usage, tracks queue throughput, depths, and failed jobs, monitors scheduled tasks for missed and late runs, and shows all of it on one token-gated dashboard. Signals aggregate into minute buckets in your own database, so storage stays bounded and there is no separate metrics stack to run.

## Features

- Slow routes, slow queries, and slow jobs past configurable thresholds, plus sampled request usage and 5xx exceptions.
- Queue operations: throughput, outcomes, failure rate, and runtimes per minute; queue depths with oldest-pending age; failed-job inspection, deletion, and opt-in retry; supervisor pools rendered as `queue:work` commands.
- Scheduled-task monitoring: last run, duration, and outcome per task from the framework scheduler events, with missed and late detection against the expected cron expression or interval and the next expected run.
- One recorder type per signal, reached from the `Pulse` service, plus queue-depth and server-snapshot cards.
- Recorder families are cargo features, all on by default: `requests`, `queries`, `queues`, and `schedule`. A queue-only install records no routes or queries.
- Minute-aggregate storage with pruning. Storage is bounded by distinct keys times minutes kept, never by requests served.
- Bounded, fail-open recording: a capped in-memory buffer, background flushes, usage sampling, and a dropped-entry counter. Recording never blocks or breaks your application.
- Sanitized keys: paths collapse identifiers to `{id}`, SQL is fingerprinted so literals vanish, query bindings are never read, and exception messages are off by default.
- A dashboard that is off by default and refuses everyone until an access token is set.
- Console commands for a summary and for pruning old aggregates.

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

Examples use the facade paths (`rupirate::pulse::...`). If you installed the crate directly, use `rupirate_pulse::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::pulse::PulseServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(PulseServiceProvider);
});
```

Then run the migrations:

```bash
cargo run -- migrate
```

The provider registers the `Pulse` service, the package migrations (creating the `pulse_aggregates` table, `pulse_job_metrics` with the `queues` feature, and `pulse_scheduled_tasks` with the `schedule` feature), the `pulse:prune` and `pulse:summary` commands, the slow-query listener, the job-event listener, and the scheduler-event listeners. It registers the dashboard routes only when `PULSE_DASHBOARD_ENABLED=true`.

## Quick Start

Attach the `record_pulse` middleware to the routes you want measured. Slow queries, slow jobs, and job throughput record themselves through the framework query listener and job events, with no extra wiring:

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

Read the last hour back in code:

```rust
use laravel::container::Inject;
use rupirate::pulse::Pulse;

async fn report(pulse: Inject<Pulse>) -> laravel::Result<()> {
    let summary = pulse.summary(3600).await?;
    println!(
        "{} requests, {} exceptions",
        summary.total_requests, summary.total_exceptions
    );
    for totals in &summary.slow_routes {
        println!("slow route {}: max {} ms", totals.key, totals.max_duration_ms);
    }

    let queues = pulse.job_metrics().summary(3600).await?;
    println!(
        "{} job attempts, {} failed",
        queues.totals.attempts, queues.totals.failed
    );

    for depth in pulse.queues().depths().await {
        println!("{}:{} pending: {:?}", depth.connection, depth.queue, depth.pending);
    }

    for task in pulse.scheduled_tasks().list().await? {
        println!("{}: {:?}, next expected {:?}", task.name, task.state, task.next_expected_at);
    }
    Ok(())
}
```

Register each scheduled task so a task that never fires reports as missed instead of absent. The framework exposes no schedule registry a package can enumerate, so registration is explicit, one call per task at boot beside the schedule definition. Name the task with `Task::name` in the schedule and register the same name:

```rust
use rupirate::pulse::Pulse;

async fn register_tasks(pulse: &Pulse) -> laravel::Result<()> {
    pulse
        .scheduled_tasks()
        .monitor("emails:send")
        .cron("0 8 * * *")
        .register()
        .await
}
```

Runs record themselves from the framework scheduler events. An unregistered task still appears after its first run, learned from its events.

To see the cards in a browser, set `PULSE_DASHBOARD_ENABLED=true` and a long `PULSE_ACCESS_TOKEN`, then request `/pulse` with the token in the `X-Pulse-Token` header. Schedule `pulse:prune` daily to enforce retention.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PULSE_ENABLED` | `true` | Whether recorders record at all. |
| `PULSE_DASHBOARD_ENABLED` | `false` | Register the dashboard routes. |
| `PULSE_DASHBOARD_PREFIX` | `pulse` | Path prefix the dashboard is served under. |
| `PULSE_ACCESS_TOKEN` | _(empty)_ | Token for the `X-Pulse-Token` header. Empty refuses everyone. |
| `PULSE_DASHBOARD_WRITE_TOKEN` | _(empty)_ | Separate token for dashboard mutations (failed-job retry/delete), presented in `X-Pulse-Write-Token`. Empty disables dashboard mutations; must differ from the access token. |
| `PULSE_RETENTION_DAYS` | `7` | Days of minute aggregates `pulse:prune` keeps. |
| `PULSE_SLOW_ROUTE_MS` | `1000` | Request duration that also records as a slow route. |
| `PULSE_SLOW_QUERY_MS` | `1000` | Query duration that records as a slow query. |
| `PULSE_SLOW_JOB_MS` | `1000` | Job duration that records as a slow job. |
| `PULSE_BUFFER_CAPACITY` | `1024` | Most entries buffered between flushes. Past this, entries drop. |
| `PULSE_FLUSH_SECONDS` | `5` | Interval between background flushes, in seconds. |
| `PULSE_SAMPLE_RATE` | `100` | Percent of requests recorded for usage. Slow signals and exceptions always record. |
| `PULSE_QUEUES` | _(empty)_ | Watched queues as `connection:queue` pairs, comma separated. Empty reports the default connection's `default` queue. |
| `PULSE_EXCLUDE_PATHS` | `pulse,health,up` | Path prefixes never recorded. |
| `PULSE_STORE_EXCEPTION_MESSAGES` | `false` | Keep sanitized exception messages beside exception names. |
| `PULSE_QUEUE_RECORDING_ENABLED` | `true` | Record job attempts into `pulse_job_metrics`. |
| `PULSE_SCHEDULE_RECORDING_ENABLED` | `true` | Record scheduled-task runs from the scheduler events. |
| `PULSE_SCHEDULE_GRACE_SECONDS` | `300` | How long past an expected time a scheduled run may start before the task counts as missed. |
| `PULSE_FAILED_JOBS_TABLE` | `failed_jobs` | Failed-jobs table to inspect. |
| `PULSE_JOBS_TABLE` | `jobs` | Jobs table a retry inserts into. |
| `PULSE_RETRY_CONNECTION` | _(empty)_ | The one connection whose failed jobs may retry. Empty disables retry. |
| `PULSE_ERROR_PREVIEW_CHARS` | `500` | Longest failed-job error text shown, in characters. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pulse/DOCUMENTATION.md) for the full guide: every recorder and card, queue operations, failed jobs, supervisor pools, the dashboard, storage and sampling, migrating from rupirate-horizon, and the API reference.

## Limitations

- Request recording needs the middleware attached to each route or group you want measured. A route without it is not measured.
- Handled exceptions record explicitly through `pulse.exceptions().record(...)`. Only 5xx responses record automatically.
- There is no cache hit/miss card and no per-user usage card. The framework exposes no cache event hook and no application user type for a package to read, so both are absent rather than faked.
- Scheduled-task monitoring needs explicit registration per task to report a task that never runs. The framework exposes no schedule registry to enumerate. Unregistered tasks appear after their first run.
- Failed-job retry works only for a database queue connection you opt in with `PULSE_RETRY_CONNECTION`. Other drivers keep the framework `queue:retry` command.
- Supervisor pools render `queue:work` commands for your process manager. Pulse does not start, stop, or balance worker processes, and it reports recent queue activity rather than worker state.
- Buffered entries are lost if a process exits before a flush. Pulse is operational signal, not an audit log.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pulse/LICENSE).
