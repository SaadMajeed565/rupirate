# rupirate-health

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [The Endpoint](#the-endpoint)
- [Built-in Checks](#built-in-checks)
  - [Database](#database)
  - [Cache](#cache)
  - [Queue](#queue)
  - [Disk](#disk)
  - [Environment](#environment)
  - [HTTP](#http)
  - [Heartbeat](#heartbeat)
- [Custom Checks](#custom-checks)
- [Running Checks in Code](#running-checks-in-code)
- [Stored History](#stored-history)
- [Alerting](#alerting)
- [Commands](#commands)
- [Configuration](#configuration)
- [Security Model](#security-model)
- [Limitations](#limitations)
- [License](#license)

## Introduction

The framework liveness route (`/up`) proves your application boots. It deliberately does not check your database, cache, queue, or anything else you depend on, so a dead dependency still looks up.

This package is that dependency layer, in the shape of spatie/laravel-health rebuilt natively in Rust. You get pluggable checks, an endpoint for load balancers and uptime monitors, stored history, and failure alerting.

The running example is a shop application that depends on its database, its cache, and a payments API. Its checks are `database`, `cache`, and an HTTP probe of the payments API.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["health"] }
```

```bash
# Or with cargo:
cargo add rupirate --features health
```

Examples use the facade paths (`rupirate::health::`). If you installed the crate directly, use `rupirate_health::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-health = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-health = { path = "../rupirate-health" }
```

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::health::HealthServiceProvider);
})
```

Run `migrate` once. It creates the `health_check_results` table for stored history.

## Getting Started

Set the checks and a token in your environment:

```bash
HEALTH_CHECKS=database,cache,http
HEALTH_HTTP_URLS=https://payments.example.com/health
HEALTH_HTTP_ALLOWED_HOSTS=payments.example.com
HEALTH_ACCESS_TOKEN=a-long-random-token-value
```

Poll the endpoint:

```bash
curl https://shop.example.com/health
```

You get statuses only:

```json
{"status":"ok","checks":[{"name":"database","status":"ok"},{"name":"cache","status":"ok"},{"name":"http","status":"ok"}]}
```

Schedule the check command every minute so history accumulates and alerts fire, and prune daily:

```bash
cargo run -- health:check
cargo run -- health:prune
```

## The Endpoint

`GET /health` runs the checks (or reuses a report up to `HEALTH_CACHE_SECONDS` old) and answers 200 when the report is ok or warning, 503 when it failed. Set `HEALTH_FAIL_ON_WARNING=true` to answer warnings with 503 as well.

The public answer carries no messages, metadata, durations, versions, or paths. Send the access token for the detailed view:

```bash
curl -H "X-Health-Token: $HEALTH_ACCESS_TOKEN" https://shop.example.com/health
```

```json
{"status":"failed","checked_at":1767225600,"checks":[{"name":"database","status":"ok","message":"database query succeeded","meta":{},"duration_ms":3}]}
```

With no token configured, the detailed view is never served. A wrong token gets the public view, not an error, so probing cannot tell a wrong token from no token.

> [!NOTE]
> The endpoint takes no input that influences checks. Query parameters cannot select checks or URLs, so there is no probing or SSRF surface on the route itself.

Move or disable the endpoint with `HEALTH_ENDPOINT_PATH` and `HEALTH_ENDPOINT_ENABLED`. For session-based authorization instead of a token, disable it and mount your own handler over `Health` behind your auth middleware.

## Built-in Checks

Name the checks in `HEALTH_CHECKS`. Each check is also a type you can register in code. Every built-in reports fixed generic messages; the underlying driver error goes to your logs, never into a report.

### Database

`database` runs `SELECT 1` on the default connection. This is the check `/up` deliberately does not do.

### Cache

`cache` writes a unique probe key to the default store, reads it back, and deletes it. A store that returns the wrong value fails, because that cache would serve wrong data. In code, `CacheCheck::store("redis")` probes a named store.

### Queue

`queue` reads the depth of `HEALTH_QUEUE` (as `connection:queue`) through the framework queue manager and warns when pending jobs pass `HEALTH_QUEUE_MAX_PENDING` or the oldest pending job is older than `HEALTH_QUEUE_MAX_AGE_SECONDS`. A driver that cannot count warns instead of reporting an invented zero.

### Disk

`disk` writes and removes a unique probe file in `HEALTH_DISK_PATH` (the working directory by default). The path is never reported. Free space is not reported; see Limitations.

### Environment

`environment` requires every variable in `HEALTH_ENV_VARS` to be set and non-empty in the process environment, which `Application::run` populates from `.env`. Only missing names are reported, never values. With no variables configured it warns rather than passing vacuously.

### HTTP

`http` probes each URL in `HEALTH_HTTP_URLS` and expects a 2xx status. Every host must appear in `HEALTH_HTTP_ALLOWED_HOSTS`; a URL that is not allowlisted fails without any request being made.

Redirects are not followed, URL userinfo is refused, and private, loopback, and link-local IP literal hosts are refused unless `HEALTH_HTTP_ALLOW_PRIVATE=true`. Only the status code and the allowlisted host reach the report; the response body is never stored or shown.

> [!WARNING]
> An allowlisted hostname that resolves to a private address is not detected, because the framework HTTP client exposes no resolver hook to pin the resolved address. Allowlist only hosts you trust.

Several URLs register as `http`, `http-2`, and so on, so each target reports alone. In code, `HttpCheck::new(url, allowed_hosts, allow_private, timeout)` builds one probe, and `.named("payments")` names it.

### Heartbeat

`HeartbeatCheck` is code-only: it fails when a file is missing or stale. Touch the file from a scheduled job and the check catches the job silently stopping.

```rust
use rupirate::health::HeartbeatCheck;

let check = HeartbeatCheck::new("nightly-import", "/var/run/shop/import.heartbeat", 3600);
```

## Custom Checks

Use a closure for a one-off check:

```rust
use rupirate::health::{CheckOutcome, CustomCheck, Health};

fn register(health: &Health) {
    health
        .register(CustomCheck::new("search-index", |_context| async {
            CheckOutcome::ok_with("index is current").meta("documents", 12034)
        }))
        .unwrap();
}
```

Register in a `booted` callback so the provider has already wired the built-ins. Names must be plain identifiers and unique; the registry holds at most 64 checks.

For a reusable check, implement the `Check` trait. The runner bounds every check with `HEALTH_CHECK_TIMEOUT_MS` and sanitizes its outcome: control characters are stripped, credential-shaped fragments are redacted, messages truncate at 500 characters, and secret-shaped metadata keys lose their values.

> [!WARNING]
> Sanitizing is a backstop, not a license. Return a generic message instead of formatting a raw error, which can carry a DSN or a token.

A check that times out or panics counts as failed with a generic message. One sick check never hides the others.

## Running Checks in Code

Resolve `Health` from the container and take the concept you need:

```rust
use laravel::container::Inject;
use rupirate::health::Health;

async fn status(health: Inject<Health>) -> laravel::Result<()> {
    let report = health.report().await;
    println!("overall: {}", report.status);
    for result in &report.results {
        println!("{}: {} ({} ms)", result.name, result.status, result.duration_ms);
    }
    Ok(())
}
```

`report()` reuses a fresh report for the cache window and concurrent callers share one run, so a polling burst costs one set of checks. `run()` always runs every check now. An empty registry reports `warning`, never `ok`: nothing was verified.

## Stored History

`health:check` stores one row per check in `health_check_results` when `HEALTH_STORE_RESULTS` is on. Read it back through `Results`:

```rust
let latest = health.results().latest().await?;
let history = health.results().history("database", 100).await?;
let failures = health.results().failure_count("database", since).await?;
```

Messages are stored already sanitized; metadata is not stored at all. `health:prune` deletes rows older than `HEALTH_RETENTION_DAYS`.

## Alerting

Alerts fire when a report becomes failed (or warning, with `HEALTH_ALERT_ON_WARNING=true`), again only after a one-hour cooldown while it stays bad, and again after recovery and a new failure. A check that stays failed does not page on every run.

The default notifier logs. Register your channel with a closure or the `Notifier` trait:

```rust
use rupirate::health::FnNotifier;

health.alerts().set_notifier(FnNotifier::new(|report| async move {
    // Send mail, Slack, or a webhook here. The report is sanitized.
    let _ = report;
    Ok(())
}));
```

Notifier failures are logged and swallowed. Alerting never fails the check run.

## Commands

| Command | Does |
|---|---|
| `health:check` | Run every check, print verdicts, store the report, offer it to alerts. Exits non-zero when the report failed. |
| `health:prune` | Delete stored results older than the retention. |

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `HEALTH_ENDPOINT_ENABLED` | `true` | Register the endpoint route |
| `HEALTH_ENDPOINT_PATH` | `health` | Path the endpoint is served at |
| `HEALTH_ACCESS_TOKEN` | _(empty)_ | Token for the detailed view; empty never serves it |
| `HEALTH_CACHE_SECONDS` | `10` | Seconds a report is reused before checks rerun |
| `HEALTH_CHECK_TIMEOUT_MS` | `5000` | Longest one check may run |
| `HEALTH_CHECKS` | `database,cache` | Built-in checks to register, comma separated |
| `HEALTH_STORE_RESULTS` | `true` | Store `health:check` reports for history |
| `HEALTH_RETENTION_DAYS` | `30` | Days of results `health:prune` keeps |
| `HEALTH_FAIL_ON_WARNING` | `false` | Answer warnings with 503 instead of 200 |
| `HEALTH_ALERT_ON_WARNING` | `false` | Alert on warnings as well as failures |
| `HEALTH_DISK_PATH` | _(empty)_ | Directory the disk check probes; empty is the working directory |
| `HEALTH_ENV_VARS` | _(empty)_ | Variable names the environment check requires |
| `HEALTH_QUEUE` | `default` | Queue the queue check watches, as `connection:queue` |
| `HEALTH_QUEUE_MAX_PENDING` | `10000` | Pending depth that makes the queue check warn |
| `HEALTH_QUEUE_MAX_AGE_SECONDS` | `900` | Oldest pending age that makes the queue check warn |
| `HEALTH_HTTP_URLS` | _(empty)_ | URLs the HTTP check probes, comma separated |
| `HEALTH_HTTP_ALLOWED_HOSTS` | _(empty)_ | Hosts the HTTP check may contact |
| `HEALTH_HTTP_ALLOW_PRIVATE` | `false` | Allow private IP literal hosts for HTTP probes |

A bad value fails the boot with a message naming the setting: a short token, an unknown check name, a timeout outside 100 to 60000 milliseconds, or a path that is not plain.

## Security Model

- The public endpoint answer is statuses and check names only. Details need a constant-time-compared token, and no token means no details for anyone.
- Built-in checks never format raw errors into reports. Custom output is sanitized, redacted, and truncated before storage or display.
- HTTP probes are operator-configured and host-allowlisted, with no redirects, no userinfo, and no private IP literals by default. The endpoint accepts no check or URL input.
- Every check is timeout-bounded, the registry is capped, and report caching is single-flight, so the endpoint cannot be used to hammer dependencies.
- Environment values, filesystem paths, and response bodies never reach a report.

## Limitations

- The disk check proves writability, not free space; the standard library has no portable free-space call, so no number is invented.
- An allowlisted hostname that resolves to a private address is not detected, because the framework HTTP client exposes no resolver hook. The allowlist is the control.
- Alerting ships a log notifier and a `Notifier` seam, not mail or Slack channels.
- The detailed view authorizes by shared token, not by user session. Mount your own handler over `Health` for session authorization.
- History is only as complete as your `health:check` schedule; the endpoint does not store results.
- The disk and heartbeat checks use synchronous filesystem calls. On a hung network filesystem they can block past the check timeout, so point them at local paths.

## License

MIT
