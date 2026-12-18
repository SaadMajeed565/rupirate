# rupirate-pulse

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Recorders](#recorders)
  - [Usage and Slow Routes](#usage-and-slow-routes)
  - [Slow Queries](#slow-queries)
  - [Slow Jobs](#slow-jobs)
  - [Exceptions](#exceptions)
- [Cards](#cards)
  - [Queues](#queues)
  - [Servers](#servers)
- [Queue Operations](#queue-operations)
  - [Job Metrics](#job-metrics)
  - [Failed Jobs](#failed-jobs)
  - [Supervisor Pools](#supervisor-pools)
- [The Dashboard](#the-dashboard)
- [Storage, Buffering, and Sampling](#storage-buffering-and-sampling)
- [Commands](#commands)
- [Configuration](#configuration)
- [Security Model](#security-model)
- [Migrating from rupirate-horizon](#migrating-from-rupirate-horizon)
- [Limitations](#limitations)
- [License](#license)

## Introduction

The framework exports OpenTelemetry traces and structured logs. Answering "which routes, queries, and jobs got slow this hour, and what is throwing" still means leaving the application for a tracing backend.

This package is the in-app layer, in the shape of laravel/pulse and laravel/horizon rebuilt natively in Rust as one package. Recorders aggregate production signals into minute buckets in your database, queue operations track throughput and failed jobs, and one token-gated dashboard shows all of it as cards.

The running example is a shop application whose checkout page feels slow and whose invoice queue is backing up. Pulse shows the slow route, the slow query behind it, the exceptions it throws, the queue depth and oldest pending job, and the failed invoices — without a separate metrics stack.

Dependency health belongs to rupirate-health and external marketing analytics to rupirate-analytics. Pulse keeps the running app's own signals and does not duplicate either.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["pulse"] }
```

```bash
# Or with cargo:
cargo add rupirate --features pulse
```

Examples use the facade paths (`rupirate::pulse::`). If you installed the crate directly, use `rupirate_pulse::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-pulse = "0.2.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-pulse = { path = "../rupirate-pulse" }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::pulse::PulseServiceProvider);
})
```

Run `migrate` once. It creates the `pulse_aggregates` table, and `pulse_job_metrics` with the `queues` feature.

Recorder families are features, all on by default: `requests` (middleware, usage, slow routes, exceptions), `queries` (slow queries), and `queues` (slow jobs, depths, job metrics, failed jobs, supervisor pools). A queue-only install — the former rupirate-horizon — is `default-features = false, features = ["queues"]` and records no routes or queries; an app-only install drops `queues`. Every combination carries the same dependency tree.

## Getting Started

Attach the middleware to the routes you want measured, usually your `web` and `api` groups:

```rust
use rupirate::pulse::record_pulse;

route.get("/checkout", checkout).middleware(record_pulse);
```

Slow queries, slow jobs, and job throughput need no wiring: the provider registers on the framework query listener and job events at boot.

Read the last hour in code:

```rust
use laravel::container::Inject;
use rupirate::pulse::Pulse;

async fn report(pulse: Inject<Pulse>) -> laravel::Result<()> {
    let summary = pulse.summary(3600).await?;
    for totals in &summary.slow_routes {
        println!("{}: max {} ms", totals.key, totals.max_duration_ms);
    }
    Ok(())
}
```

Enable the dashboard when you want the cards in a browser:

```bash
PULSE_DASHBOARD_ENABLED=true
PULSE_ACCESS_TOKEN=a-long-random-token-value
```

Schedule `pulse:prune` daily.

## Recorders

Each signal is its own type, reached from `Pulse`: `usage()`, `slow_routes()`, `slow_queries()`, `slow_jobs()`, and `exceptions()`. Recorders sanitize and buffer; they never write to the database and never fail the work they observe.

### Usage and Slow Routes

The middleware times every request it wraps. Usage records counts and durations per method and normalized path, subject to `PULSE_SAMPLE_RATE`. A request at or above `PULSE_SLOW_ROUTE_MS` also records as a slow route, regardless of sampling.

Paths normalize before recording: identifier segments (numbers, UUIDs, emails, long tokens) collapse to `{id}`, so `/users/42` and `/users/43` aggregate together and no identifier is stored. The query string, headers, and body are never read.

> [!NOTE]
> The framework gives packages no global-middleware registration, so attachment is explicit. A route without the middleware is not measured.

Excluded path prefixes (`PULSE_EXCLUDE_PATHS`, defaulting to the dashboard, health, and liveness paths) never record, so monitoring does not monitor itself.

### Slow Queries

The provider registers on the framework database listener, which reports every successful query with its elapsed time and SQL. Only queries at or above `PULSE_SLOW_QUERY_MS` record; everything else costs one comparison.

Recorded SQL is a fingerprint: string literals, numbers, and comments are removed and `IN (?, ?, ?)` collapses to `IN (?)`. Query bindings are never read. The framework hides bound values unless a query opts into `bind_visible`, and pulse drops them either way, so no bound value can reach storage.

Pulse's own aggregate writes are ignored by the recorder, so recording cannot feed itself.

### Slow Jobs

The provider listens to the framework `JobProcessed` event, which every worker attempt dispatches with its duration. Attempts at or above `PULSE_SLOW_JOB_MS` record by job name. Recording happens in every worker process that registers the provider.

### Exceptions

The middleware records every 5xx response by method, normalized path, and status. The framework exposes no global exception-report hook a package can subscribe to, so handled exceptions record explicitly:

```rust
pulse.exceptions().record("PaymentFailed", Some(&error.to_string()));
```

Only the name is stored by default. Set `PULSE_STORE_EXCEPTION_MESSAGES=true` to keep the message beside it, sanitized and truncated. Messages carry user data; names aggregate.

## Cards

### Queues

The queues card reads current depths for `PULSE_QUEUES` through the framework queue manager at dashboard time, including the oldest pending job's dispatch time and whether the counts are estimates (as on SQS). A driver that cannot count reports unknown depths rather than invented zeros; the `sync` and `discard` connections report real zeros, as the framework does.

### Servers

The servers card is a live snapshot of this host: load averages, memory, uptime, and CPU count, read from `/proc` on Linux. Nothing is stored and no heartbeat daemon runs. Fields the platform does not expose report as unknown. For a fleet view, run pulse on each host or export to your metrics system.

## Queue Operations

The `queues` feature (on by default) is the former rupirate-horizon, under the same provider, config, and dashboard. Reach each concept from `Pulse`: `job_metrics()`, `queues()`, `failed_jobs()`, and `supervisors()`.

### Job Metrics

Every job attempt the framework reports through `JobProcessed` aggregates into `pulse_job_metrics`, one row per minute, connection, queue, job, and outcome — storage bounded by queues times jobs times minutes kept, never by jobs run. There is no Redis assumption: metrics live in the application database and depths come from whichever driver each connection uses.

```rust
let queues = pulse.job_metrics().summary(3600).await?;
println!("{} attempts, {:.1}% failed", queues.totals.attempts, queues.totals.failure_rate * 100.0);
```

The summary carries totals overall, per `connection:queue`, and per job, attempts-per-minute throughput points for charting, and each queue's last activity. Last activity is the honest worker signal the framework exposes: there is no worker registry to read, so recent activity is reported as activity, not dressed up as worker state. `PULSE_QUEUE_RECORDING_ENABLED=false` stops throughput recording while keeping depths and failed-job inspection; `PULSE_ENABLED=false` stops everything. A recording failure is logged and swallowed: monitoring must never fail the job it monitors.

### Failed Jobs

The framework keeps failed jobs in a database table but exposes no public reader. `pulse.failed_jobs()` reads the same table (`PULSE_FAILED_JOBS_TABLE`, identifier-checked) with redacted payloads: the job name and the shape of its data — keys and value types only, never values, because payloads routinely carry personal data and secrets. Error text is scrubbed of obvious secrets and truncated to `PULSE_ERROR_PREVIEW_CHARS`; the full payload and error stay in the table under your own access control.

Deletion is `forget(id)`. Retry is opt-in and narrow: set `PULSE_RETRY_CONNECTION` to a database queue connection and pulse reinserts the payload into `PULSE_JOBS_TABLE` unchanged with attempts reset, then deletes the failed row. The framework exposes no public requeue for other drivers, and pulse does not fake one — use `queue:retry` there. Unknown IDs and disallowed retries are `PulseError::FailedJobNotFound` and `PulseError::RetryNotAllowed`.

### Supervisor Pools

The framework has no supervisor process or worker registry to configure: workers are `queue:work` processes your process manager runs. A `SupervisorPool` therefore declares a connection, its queues in priority order, process count, and concurrency, validates the shape (plain identifiers only, so a rendered command never needs shell quoting and cannot smuggle flags), and renders the exact commands to run, one per process:

```rust
use rupirate::pulse::SupervisorPool;

let supervisors = pulse.supervisors()
    .with_pool(SupervisorPool::new("emails", "database").queues(&["high", "emails"]).processes(3))?;
for (name, commands) in supervisors.commands()? { /* hand to your process manager */ }
```

Pulse does not start, stop, or balance processes it cannot see; claiming otherwise would be a dashboard fiction.

## The Dashboard

The dashboard is off by default. Enable it and set a token:

```bash
curl -H "X-Pulse-Token: $PULSE_ACCESS_TOKEN" https://shop.example.com/pulse
```

`GET /pulse` renders the cards as HTML, including job throughput and the newest failed jobs; `GET /pulse/api/summary?window=3600` returns them as JSON with queue depths, the queue summary, the failed-job count, the server snapshot, and buffer counters. With the `queues` feature, `GET /pulse/api/failed?limit=50&offset=0` lists failed jobs (redacted), `POST /pulse/api/failed/{id}/retry` retries one, and `DELETE /pulse/api/failed/{id}` deletes one. The window clamps to 31 days.

Every route requires the token, compared in constant time. With no token set, the dashboard refuses everyone even when enabled. Recorded keys are escaped at render time as well as sanitized at record time, so a hostile path or job name cannot become markup.

For session-based authorization instead of a token, leave the dashboard disabled and mount your own handlers over `Pulse` behind your auth middleware.

## Storage, Buffering, and Sampling

Aggregates live in `pulse_aggregates`, one row per minute, signal kind, and key, and job metrics in `pulse_job_metrics`, one row per minute, connection, queue, job, and outcome. Storage is bounded by distinct keys times minutes kept, never by requests served or jobs run. `pulse:prune` deletes buckets in both tables older than `PULSE_RETENTION_DAYS`.

Recorders push into a capped in-memory buffer (`PULSE_BUFFER_CAPACITY`). A background loop the provider starts flushes every `PULSE_FLUSH_SECONDS` in every process that records, web or worker, so recording never writes on the request path. Dashboard reads and `pulse.flush()` also flush on demand. A full buffer drops entries and counts them in `pulse.dropped()` instead of blocking: a rising count means flushes cannot keep up, so raise the buffer or lower the sample rate.

`PULSE_SAMPLE_RATE` keeps a percent of requests for usage. Slow routes, slow queries, slow jobs, and exceptions always record.

> [!WARNING]
> Buffered entries are lost if the process exits before a flush. Pulse is operational signal, not an audit log; do not build billing or compliance on it.

## Commands

| Command | Does |
|---|---|
| `pulse:summary` | Print the window's requests, exceptions, slow routes, slow queries, and — with `queues` — job attempts, failures, and per-queue totals. `--window` sets seconds. |
| `pulse:prune` | Delete aggregate and job-metric buckets older than the retention. |

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `PULSE_ENABLED` | `true` | Whether recorders record at all |
| `PULSE_DASHBOARD_ENABLED` | `false` | Register the dashboard routes |
| `PULSE_DASHBOARD_PREFIX` | `pulse` | Path prefix the dashboard is served under |
| `PULSE_ACCESS_TOKEN` | _(empty)_ | Token for the `X-Pulse-Token` header; empty refuses everyone |
| `PULSE_RETENTION_DAYS` | `7` | Days of minute aggregates `pulse:prune` keeps |
| `PULSE_SLOW_ROUTE_MS` | `1000` | Request duration that also records as a slow route |
| `PULSE_SLOW_QUERY_MS` | `1000` | Query duration that records as a slow query |
| `PULSE_SLOW_JOB_MS` | `1000` | Job duration that records as a slow job |
| `PULSE_BUFFER_CAPACITY` | `1024` | Most entries buffered between flushes; past this they drop |
| `PULSE_FLUSH_SECONDS` | `5` | Shortest interval between background flushes |
| `PULSE_SAMPLE_RATE` | `100` | Percent of requests recorded for usage; slow and exceptions always record |
| `PULSE_QUEUES` | _(empty)_ | Watched queues as `connection:queue` pairs, comma separated |
| `PULSE_EXCLUDE_PATHS` | `pulse,health,up` | Path prefixes never recorded |
| `PULSE_STORE_EXCEPTION_MESSAGES` | `false` | Keep sanitized exception messages beside names |
| `PULSE_QUEUE_RECORDING_ENABLED` | `true` | Record job attempts into `pulse_job_metrics` |
| `PULSE_FAILED_JOBS_TABLE` | `failed_jobs` | Failed-jobs table to inspect; plain identifier |
| `PULSE_JOBS_TABLE` | `jobs` | Jobs table a retry inserts into; plain identifier |
| `PULSE_RETRY_CONNECTION` | _(empty)_ | The one connection whose failed jobs may retry; empty disables retry |
| `PULSE_ERROR_PREVIEW_CHARS` | `500` | Longest failed-job error text the dashboard shows |

A bad value fails the boot with a message naming the setting: a short dashboard token, a threshold outside its range, a sample rate outside 1 to 100, or a table name that is not a plain identifier (table names cannot be bound parameters, so the identifier check is the injection guard).

## Security Model

- The dashboard is off by default, token-gated in constant time, and refuses everyone with no token set.
- Recorded keys are sanitized before storage: normalized paths, fingerprinted SQL, truncated names, redacted exception text. Query strings, headers, bodies, and bindings are never read.
- Exception messages are off by default.
- Failed-job payloads show name and data shape only, never values; error previews are scrubbed and truncated, and retry is disabled until one database connection is opted in.
- Dashboard rendering escapes every recorded key.
- Recording is bounded and fail-open: capped buffer, drop counter, sampling, and flush failures logged and swallowed. Instrumentation never breaks the application.

## Migrating from rupirate-horizon

Horizon merged into pulse in 0.2.0: one dashboard, token, config, and command pair instead of two. For a queue-only install use `default-features = false, features = ["queues"]`, which records no routes or queries.

| Horizon 0.1 | Pulse 0.2 |
|---|---|
| `Horizon` / `HorizonServiceProvider` | `Pulse` / `PulseServiceProvider` |
| `HorizonConfig`, `HORIZON_*` env | `PulseConfig`, `PULSE_*` env (`HORIZON_RECORDING_ENABLED` → `PULSE_QUEUE_RECORDING_ENABLED`; retention, dashboard, token, and queues keep their meaning under `PULSE_*`) |
| `HorizonError` | `PulseError` (same variants plus pulse's) |
| `horizon.metrics()` (`Metrics`/`Summary`/`Totals`/`MetricBucket`) | `pulse.job_metrics()` (`JobMetrics`/`QueueSummary`/`QueueTotals`/`JobMetricBucket`) |
| `horizon.queues().depths(&manager)` | `pulse.queues().depths()` (provider-resolved manager; `QueueDepth` also gains `oldest_pending_at`/`approximate`) |
| `horizon.failed_jobs()` / `horizon.supervisors()` | `pulse.failed_jobs()` / `pulse.supervisors()` |
| `/horizon`, `X-Horizon-Token`, `horizon:prune`, `horizon:summary` | `/pulse`, `X-Pulse-Token`, `pulse:prune`, `pulse:summary` (failed endpoints under `/pulse/api/failed`) |
| `horizon_metrics` table | `pulse_job_metrics` table; old data is not migrated and the old table can be dropped after upgrading |

Pulse 0.1 users: `QueueDepth` gains `oldest_pending_at` and `approximate`, `PulseError` gains the failed-job variants, and the default install now also records job throughput and serves the failed-job dashboard endpoints (retry still disabled until `PULSE_RETRY_CONNECTION` is set). Drop the `queues` feature or set `PULSE_QUEUE_RECORDING_ENABLED=false` to opt out of throughput recording.

## Limitations

- Request recording needs the middleware attached; the framework gives packages no global-middleware registration.
- There is no cache hit/miss card: the framework cache exposes no event hook a package can subscribe to. There is no per-user usage card: a package has no application user type to read. Both are absent rather than faked.
- Handled exceptions record explicitly; only 5xx responses are automatic.
- The server card is a live single-host snapshot, not stored fleet heartbeats.
- Buffered entries are lost on process exit before a flush.
- The dashboard authorizes by shared token, not by user session.
- No worker registry exists in the framework, so pulse reports recent queue activity and depths, never invented worker state. Supervisor pools render commands; your process manager runs them.
- Failed-job retry works only for a database queue connection you opt in, and the reinserted payload's dispatch timestamp and deduplication ID are not refreshed, because the payload format is the framework's private shape. Other drivers keep `queue:retry`.
- Job metrics start when the provider is registered in the worker process. Jobs run by a process without the provider are not recorded, and sync jobs dispatch no events.

## License

MIT
