# rupirate-pulse

Application performance and queue-operations dashboard for Laravel Rust: slow routes, queries, and jobs, exceptions, usage, queue throughput and depths, failed-job inspection, supervisor pools, and a server snapshot, aggregated in bounded storage behind one token gate.

The framework exports OpenTelemetry traces and structured logs, runs the queues, dispatches a job event for every attempt, counts queue depths, and stores failed jobs, but it has no in-app aggregated metrics store or dashboard. This package is that layer — laravel/pulse and laravel/horizon rebuilt natively in Rust as one package (rupirate-horizon merged into pulse in 0.2.0), built only on framework surfaces: the middleware seam, the database query listener, job events, and queue counts, with no Redis assumption. It is not affiliated with Laravel.

## Features

- Slow routes, slow queries, and slow jobs with configurable thresholds, plus request usage and 5xx exceptions.
- Queue operations: throughput, outcomes, failure rate, and runtimes per minute; queue depths and oldest-pending age; failed-job inspection with redacted payloads (job name and data shape only, never payload values), deletion, and opt-in retry for a database queue connection; supervisor pools rendered as the `queue:work` commands your process manager runs.
- One recorder type per signal, and cards for queue depths and a live server snapshot.
- Recorder families are features, all on by default: `requests`, `queries`, `queues`. A queue-only install is `default-features = false, features = ["queues"]` and records no routes or queries.
- Minute-aggregate storage with pruning: storage is bounded by distinct keys times minutes kept, never by requests served.
- Bounded, fail-open recording: a capped in-memory buffer, background flushes, sampling for usage, and a dropped-entry counter. Instrumentation never blocks or breaks the application.
- Sanitized keys: paths collapse identifiers to `{id}`, SQL is fingerprinted so literals vanish, query bindings are never read, exception messages are off by default.
- A dashboard that is off by default and refuses everyone until an access token is set.
- Console commands for a summary and for pruning old aggregates.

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

Register the provider, then run `migrate` once for the `pulse_aggregates` and `pulse_job_metrics` tables:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::pulse::PulseServiceProvider);
})
```

## Quick Start

Attach the middleware to the routes you want measured, usually your `web` and `api` groups:

```rust
use rupirate::pulse::record_pulse;

route.get("/dashboard", dashboard).middleware(record_pulse);
```

Slow queries, slow jobs, and job throughput record themselves through the framework query listener and job events; no wiring is needed. Read the summaries in code:

```rust
use laravel::container::Inject;
use rupirate::pulse::Pulse;

async fn report(pulse: Inject<Pulse>) -> laravel::Result<()> {
    let summary = pulse.summary(3600).await?;
    println!("{} requests, {} exceptions", summary.total_requests, summary.total_exceptions);
    let queues = pulse.job_metrics().summary(3600).await?;
    println!("{} job attempts, {} failed", queues.totals.attempts, queues.totals.failed);
    let depths = pulse.queues().depths().await;
    let failed = pulse.failed_jobs().list(25, 0).await?;
    Ok(())
}
```

To enable the dashboard, set `PULSE_DASHBOARD_ENABLED=true` and a long `PULSE_ACCESS_TOKEN`, then call `/pulse` with the token in the `X-Pulse-Token` header. Schedule `pulse:prune` daily.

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
| `PULSE_FAILED_JOBS_TABLE` | `failed_jobs` | Failed-jobs table to inspect |
| `PULSE_JOBS_TABLE` | `jobs` | Jobs table a retry inserts into |
| `PULSE_RETRY_CONNECTION` | _(empty)_ | The one connection whose failed jobs may retry; empty disables retry |
| `PULSE_ERROR_PREVIEW_CHARS` | `500` | Longest failed-job error text the dashboard shows |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-pulse/DOCUMENTATION.md) for the full guide: every recorder and card, queue operations, the dashboard, storage and sampling, migrating from rupirate-horizon, and what the framework surface does and does not expose.

## Migrating from rupirate-horizon

Horizon merged into pulse in 0.2.0; there is one dashboard, token, and config now. For a queue-only install use `default-features = false, features = ["queues"]`.

| Horizon 0.1 | Pulse 0.2 |
|---|---|
| `Horizon` / `HorizonServiceProvider` | `Pulse` / `PulseServiceProvider` |
| `HorizonConfig`, `HORIZON_*` env | `PulseConfig`, `PULSE_*` env (see Configuration; `HORIZON_RECORDING_ENABLED` → `PULSE_QUEUE_RECORDING_ENABLED`) |
| `HorizonError` | `PulseError` (same variants plus pulse's) |
| `horizon.metrics()` (`Metrics`/`Summary`/`Totals`) | `pulse.job_metrics()` (`JobMetrics`/`QueueSummary`/`QueueTotals`) |
| `horizon.queues().depths(&manager)` | `pulse.queues().depths()` (provider-resolved manager; `QueueDepth` also gains `oldest_pending_at`/`approximate`) |
| `horizon.failed_jobs()` / `horizon.supervisors()` | `pulse.failed_jobs()` / `pulse.supervisors()` |
| `/horizon`, `X-Horizon-Token`, `horizon:prune`, `horizon:summary` | `/pulse`, `X-Pulse-Token`, `pulse:prune`, `pulse:summary` (failed endpoints under `/pulse/api/failed`) |
| `horizon_metrics` table | `pulse_job_metrics` table; old data is not migrated and the old table can be dropped after upgrading |

## Limitations

- Request recording needs the middleware attached; the framework gives packages no global-middleware registration, so an unwrapped route is not measured.
- There is no cache hit/miss card and no per-user usage card: the framework exposes no cache event hook and no application user type for a package to read. Both are documented rather than faked.
- Handled exceptions record explicitly through `pulse.exceptions().record(...)`; the framework has no global exception-report hook. 5xx responses record automatically through the middleware.
- The server card is a live snapshot of this host, not stored fleet heartbeats.
- The dashboard authorizes by shared token, not by user session. Mount your own handlers over the same concepts for session authorization.
- No worker registry exists in the framework, so pulse reports recent queue activity and depths, never invented worker state. Supervisor pools render commands; your process manager runs them.
- Failed-job retry works only for a database queue connection you opt in. Other drivers keep `queue:retry`, because the framework exposes no public requeue.
- Job metrics start when the provider is registered in the worker process. Jobs run by a process without the provider are not recorded, and sync jobs dispatch no events.

## License

MIT
