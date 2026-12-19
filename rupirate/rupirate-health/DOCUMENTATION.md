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
- [API Reference](#api-reference)
  - [Health](#health)
  - [Reports and Outcomes](#reports-and-outcomes)
  - [Checks and Notifiers](#checks-and-notifiers)
- [Limitations](#limitations)
- [License](#license)

## Introduction

The framework liveness route (`/up`) proves your application boots. It deliberately does not check your database, cache, queue, or anything else you depend on, so a dead dependency still looks up. `rupirate-health` is that dependency layer: pluggable checks, an endpoint for load balancers and uptime monitors, stored history, and failure alerting.

The pieces are separate types, one per concept. `Health` in `src/health.rs` is the registry and runner. `Check` and `CustomCheck` in `src/check.rs` are the check contract. The built-in checks live in `src/checks/`, one type each. `HealthReport`, `CheckResult`, and `Status` in `src/report.rs` are the outcomes, with a public view (statuses only) and a detailed view. `Results` in `src/results.rs` is the stored history, `Alerts` and `Notifier` in `src/alerts.rs` are the alerting, and `EndpointAuth` in `src/endpoint.rs` is the detailed-view token gate.

This guide uses one example throughout: a shop application that depends on its database, its cache, and a payments API. Its checks are `database`, `cache`, and an HTTP probe of the payments API, plus a custom `search-index` check. Its load balancer polls `GET /health`, and a scheduled `health:check` stores history and fires alerts.

Examples use the facade paths (`rupirate::health::`). If you installed the crate directly, swap the prefix for `rupirate_health::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["health"] }
```

```bash
# Or with cargo:
cargo add rupirate --features health
```

Or install the crate directly:

```toml
[dependencies]
rupirate-health = "0.1.1"
```

Register the provider. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::health::HealthServiceProvider;

fn register() {
    Application::configure().with_providers(|providers| {
        providers.add(HealthServiceProvider);
    });
}
```

Run `migrate` once. It creates the `health_check_results` table for stored history:

```bash
cargo run -- migrate
```

The provider discovers the `HEALTH_*` configuration, registers one `Health` with the configured built-in checks, registers the results migration and the `health:check` and `health:prune` commands, and serves the endpoint at the configured path. At boot it hands the checks the framework queue and cache managers. A manager that cannot resolve is logged, and checks needing it warn instead of passing silently. A bad setting fails the boot with a message naming it.

## Getting Started

Set the shop's checks and a token in your environment:

```bash
HEALTH_CHECKS=database,cache,http
HEALTH_HTTP_URLS=https://payments.example.com/health
HEALTH_HTTP_ALLOWED_HOSTS=payments.example.com
HEALTH_ACCESS_TOKEN=your-long-access-token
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

`health:check` prints one verdict per check and an overall line, stores the report, offers it to alerts, and exits non-zero when the report failed, so a scheduler or CI step can gate on it.

## The Endpoint

`GET /health` runs the checks, or reuses a report up to `HEALTH_CACHE_SECONDS` old, and answers 200 when the report is ok or warning and 503 when it failed. Set `HEALTH_FAIL_ON_WARNING=true` to answer warnings with 503 as well. Concurrent pollers share one run, so a polling burst costs one set of checks.

The public answer carries no messages, metadata, durations, versions, or paths. Send the access token for the detailed view:

```bash
curl -H "X-Health-Token: your-long-access-token" https://shop.example.com/health
```

```json
{"status":"failed","checked_at":1767225600,"checks":[{"name":"database","status":"ok","message":"database query succeeded","meta":{},"duration_ms":3}]}
```

With no token configured, the detailed view is never served. A wrong token gets the public view, not an error, so probing cannot tell a wrong token from no token. The token is compared in constant time, and a configured token must be at least 16 characters or the boot fails.

**Note:** The endpoint takes no input that influences checks. Query parameters cannot select checks or URLs, so there is no probing or SSRF surface on the route itself.

Move or disable the endpoint with `HEALTH_ENDPOINT_PATH` and `HEALTH_ENDPOINT_ENABLED`. For session-based authorization instead of a token, disable it and mount your own handler over `Health` behind your auth middleware. `health.endpoint_auth().authorized(presented)` is the same token check the endpoint runs, for a handler of your own.

## Built-in Checks

Name the checks in `HEALTH_CHECKS`: `database`, `cache`, `queue`, `disk`, `environment`, and `http`. Each check is also a type you can register in code. Every built-in reports fixed generic messages; the underlying driver error goes to your logs, never into a report. Checks run concurrently, each bounded by `HEALTH_CHECK_TIMEOUT_MS`. A check that times out or panics counts as failed with a generic message, and one sick check never hides the others.

### Database

`database` runs `SELECT 1` on the default connection. This is the check `/up` deliberately does not do. In code it is `DatabaseCheck::new()`.

### Cache

`cache` writes a unique probe key to the default store, reads it back, and deletes it. A store that returns the wrong value fails, because that cache would serve wrong data. In code, `CacheCheck::new()` probes the default store and `CacheCheck::store("redis")` probes a named store.

### Queue

`queue` reads the depth of `HEALTH_QUEUE` (as `connection:queue`) through the framework queue manager and warns when pending jobs pass `HEALTH_QUEUE_MAX_PENDING` or the oldest pending job is older than `HEALTH_QUEUE_MAX_AGE_SECONDS`. A driver that cannot count warns instead of reporting an invented zero. In code it is `QueueCheck::new(connection, queue, max_pending, max_age_seconds)`.

### Disk

`disk` writes and removes a unique probe file in `HEALTH_DISK_PATH`, the working directory by default. The path is never reported. Free space is not reported; see Limitations. In code it is `DiskCheck::new(path)`, and an empty path means the working directory.

### Environment

`environment` requires every variable in `HEALTH_ENV_VARS` to be set and non-empty in the process environment, which `Application::run` populates from `.env`. Only missing names are reported, never values. With no variables configured it warns rather than passing vacuously. In code it is `EnvironmentCheck::new(vars)`.

### HTTP

`http` probes each URL in `HEALTH_HTTP_URLS` and expects a 2xx status. Every host must appear in `HEALTH_HTTP_ALLOWED_HOSTS`; a URL that is not allowlisted fails without any request being made. The `http` check needs both settings, and the boot fails when either is missing. At most 16 URLs may be named.

Redirects are not followed, URL userinfo is refused, and private, loopback, and link-local IP literal hosts are refused unless `HEALTH_HTTP_ALLOW_PRIVATE=true`. Only the status code and the allowlisted host reach the report; the response body is never stored or shown.

**Warning:** An allowlisted hostname that resolves to a private address is not detected, because the framework HTTP client exposes no resolver hook to pin the resolved address. Allowlist only hosts you trust.

Several URLs register as `http`, `http-2`, and so on, so each target reports alone. In code, build one probe directly and name it for the shop's payments API:

```rust
use rupirate::health::{Health, HealthError, HttpCheck};
use std::time::Duration;

fn register_payments_probe(health: &Health) -> Result<(), HealthError> {
    health.register(
        HttpCheck::new(
            "https://payments.example.com/health",
            vec!["payments.example.com".to_string()],
            false,
            Duration::from_secs(5),
        )
        .named("payments"),
    )
}
```

`validate_http_url(url, allowed_hosts, allow_private)` is the same allowlist check, public for code that validates a probe URL before registering it.

### Heartbeat

`HeartbeatCheck` is code-only, so it is not named in `HEALTH_CHECKS`. It fails when a file is missing or stale. Touch the file from a scheduled job and the check catches the job silently stopping:

```rust
use rupirate::health::{Health, HealthError, HeartbeatCheck};

fn register_heartbeat(health: &Health) -> Result<(), HealthError> {
    health.register(HeartbeatCheck::new(
        "nightly-import",
        "/var/run/shop/import.heartbeat",
        3600,
    ))
}
```

The last argument is the greatest age in seconds the file may reach before the check fails.

## Custom Checks

Use a closure for a one-off check. Register in a `booted` callback so the provider has already wired the built-ins:

```rust
use laravel::Application;
use rupirate::health::{CheckOutcome, CustomCheck, Health, HealthServiceProvider};

fn register() {
    Application::configure()
        .with_providers(|providers| {
            providers.add(HealthServiceProvider);
        })
        .booted(|app| async move {
            let health = app.resolve::<Health>().await?;
            health
                .register(CustomCheck::new("search-index", |_context| async {
                    CheckOutcome::ok_with("index is current").meta("documents", 12034)
                }))
                .map_err(|error| error.into_laravel_error())?;
            Ok(())
        });
}
```

Names must be plain identifiers (letters, digits, `-`, `_`, `.`, at most 64 characters) and unique; the registry holds at most 64 checks. `CheckOutcome::ok()`, `ok_with(message)`, `warning(message)`, and `failed(message)` build the verdict, and `.meta(key, value)` attaches display metadata for the detailed view.

For a reusable check, implement the `Check` trait: `name()` returns the registered name, and `run(context)` returns a boxed future of a `CheckOutcome`. The `CheckContext` carries the framework queue and cache managers the provider resolved at boot, through `context.queue()` and `context.cache()`. A check whose service is missing should warn that it could not run, never pass silently.

The runner bounds every check with `HEALTH_CHECK_TIMEOUT_MS` and sanitizes its outcome: control characters are stripped, credential-shaped fragments are redacted, messages truncate at 500 characters, and secret-shaped metadata keys lose their values.

**Warning:** Sanitizing is a backstop, not a license. Return a generic message instead of formatting a raw error, which can carry a DSN or a token.

## Running Checks in Code

Inject `Health` and read a report:

```rust
use laravel::container::Inject;
use rupirate::health::{Health, Status};

async fn status(health: Inject<Health>) -> Status {
    let report = health.report().await;
    println!("overall: {}", report.status);
    for result in &report.results {
        println!("{}: {} ({} ms)", result.name, result.status, result.duration_ms);
    }
    if let Some(database) = report.result("database") {
        println!("database: {}", database.status);
    }
    report.status
}
```

`report()` reuses a fresh report for the cache window and concurrent callers share one run, so a polling burst costs one set of checks. `run()` always runs every check now. An empty registry reports `warning`, never `ok`: nothing was verified. `health.check_names()` lists the registered checks in registration order, and `health.config()` reads the configuration back. The config holds the access token; never serialize or log it.

A `HealthReport` carries `status` (the worst of its checks), `checked_at` in Unix seconds, and `results` in registration order. `public_json()` and `detailed_json()` are the two endpoint views, and `http_status(fail_on_warning)` is the endpoint's status rule. `Status` is `Ok`, `Warning`, or `Failed`, with `as_str()`, `parse(value)`, and `is_alerting(alert_on_warning)`. An unknown stored status parses as `Failed`: a corrupt row must not present as healthy.

`Health::new(config)` builds the service directly in tests, registering the built-in checks the configuration names.

## Stored History

`health:check` stores one row per check in `health_check_results` when `HEALTH_STORE_RESULTS` is on. Read it back through `Results`:

```rust
use laravel::container::Inject;
use rupirate::health::{Health, Status};

async fn history(health: Inject<Health>, since: i64) -> laravel::Result<(usize, usize, i64)> {
    let latest = health.results().latest().await?;
    let runs = health.results().history("database", 100).await?;
    let failures = health.results().failure_count("database", since).await?;
    if let Some(database) = latest.get("database") {
        assert!(matches!(
            database.status(),
            Status::Ok | Status::Warning | Status::Failed
        ));
    }
    Ok((latest.len(), runs.len(), failures))
}
```

`latest()` returns the most recent stored result per check name. `history(name, limit)` returns recent runs for one check, newest first, with the limit clamped to 1000. `failure_count(name, since_unix_seconds)` counts failed runs in a window, the input to an uptime ratio. A `StoredResult` carries `checked_at`, `name`, the stored `status` string, the sanitized `message`, and `duration_ms`, with `status()` parsing the string back to a `Status`.

Messages are stored already sanitized; metadata is not stored at all. `health:prune` deletes rows older than `HEALTH_RETENTION_DAYS`, and `results().prune()` is the same call in code, returning rows removed. `results().record(&report)` stores a report you ran yourself; it is a no-op when result storage is disabled. History is only as complete as your `health:check` schedule; the endpoint does not store results.

## Alerting

Alerts fire when a report becomes failed, or warning with `HEALTH_ALERT_ON_WARNING=true`, again only after a one-hour cooldown while it stays bad, and again after recovery and a new failure. A check that stays failed does not page on every run.

The default notifier logs one line per alert, statuses and check names only. Register your channel with a closure or the `Notifier` trait, once at boot:

```rust
use rupirate::health::{FnNotifier, Health};

fn register_notifier(health: &Health) {
    health.alerts().set_notifier(FnNotifier::new(|report| async move {
        // Send mail, Slack, or a webhook here. The report is
        // already sanitized.
        let _ = report.status;
        Ok(())
    }));
}
```

`alerts().set_cooldown(duration)` changes the repeat-alert cooldown. `alerts().offer(&report)` offers a report to the policy and returns whether an alert was sent; `health:check` already does this on every run. Notifier failures are logged and swallowed. Alerting never fails the check run. `LogNotifier` is the default notifier type when you want it explicitly.

## Commands

| Command | What it does |
|---|---|
| `health:check` | Run every check, print verdicts, store the report, offer it to alerts. Exits non-zero when the report failed |
| `health:prune` | Delete stored results older than the retention |

## Configuration

Configuration lives in `src/config.rs` as `HealthConfig`. The provider discovers it from the environment; applications override it in `src/config/` like any other section. There is no config file to publish.

| Env var | Default | Description |
|---|---|---|
| `HEALTH_ENDPOINT_ENABLED` | `true` | Register the endpoint route |
| `HEALTH_ENDPOINT_PATH` | `health` | Path the endpoint is served at. A plain path, at most 128 characters |
| `HEALTH_ACCESS_TOKEN` | _(empty)_ | Token for the detailed view; empty never serves it. At least 16 characters when set |
| `HEALTH_CACHE_SECONDS` | `10` | Seconds a report is reused before checks rerun, at most 3600 |
| `HEALTH_CHECK_TIMEOUT_MS` | `5000` | Longest one check may run, in milliseconds (100 to 60000) |
| `HEALTH_CHECKS` | `database,cache` | Built-in checks to register, comma separated |
| `HEALTH_STORE_RESULTS` | `true` | Store `health:check` reports for history |
| `HEALTH_RETENTION_DAYS` | `30` | Days of results `health:prune` keeps (1 to 365) |
| `HEALTH_FAIL_ON_WARNING` | `false` | Answer warnings with 503 instead of 200 |
| `HEALTH_ALERT_ON_WARNING` | `false` | Alert on warnings as well as failures |
| `HEALTH_DISK_PATH` | _(empty)_ | Directory the disk check probes; empty is the working directory |
| `HEALTH_ENV_VARS` | _(empty)_ | Variable names the environment check requires, at most 64 |
| `HEALTH_QUEUE` | `default` | Queue the queue check watches, as `connection:queue` |
| `HEALTH_QUEUE_MAX_PENDING` | `10000` | Pending depth that makes the queue check warn |
| `HEALTH_QUEUE_MAX_AGE_SECONDS` | `900` | Oldest pending age that makes the queue check warn |
| `HEALTH_HTTP_URLS` | _(empty)_ | URLs the HTTP check probes, comma separated, at most 16 |
| `HEALTH_HTTP_ALLOWED_HOSTS` | _(empty)_ | Hosts the HTTP check may contact |
| `HEALTH_HTTP_ALLOW_PRIVATE` | `false` | Allow private IP literal hosts for HTTP probes |

A bad value fails the boot with a message naming the setting: a short token, an unknown check name, a timeout outside 100 to 60000 milliseconds, an `http` check without URLs or allowed hosts, or a path that is not plain. `HealthConfig::validate()` is that boot check. The parsed views are public too: `path()`, `check_names()`, `required_env_vars()`, `http_url_list()`, `http_allowed_host_list()`, and `watched_queue()`.

## Security Model

- The public endpoint answer is statuses and check names only. Details need a constant-time-compared token, and no token means no details for anyone.
- Built-in checks never format raw errors into reports. Custom output is sanitized, redacted, and truncated before storage or display.
- HTTP probes are operator-configured and host-allowlisted, with no redirects, no userinfo, and no private IP literals by default. The endpoint accepts no check or URL input.
- Every check is timeout-bounded, the registry is capped, and report caching is single-flight, so the endpoint cannot be used to hammer dependencies.
- Environment values, filesystem paths, and response bodies never reach a report.

## API Reference

### Health

| Method | What it does |
|---|---|
| `Health::new(config)` | Build from configuration, registering the named built-ins |
| `config()` | The configuration every concept runs under |
| `register(check)` | Register a custom check by name |
| `check_names()` | Registered check names, in registration order |
| `set_context(context)` | Attach the framework services checks run with. The provider calls this at boot |
| `run()` | Run every check now, concurrently, each timeout-bounded |
| `report()` | A report, reusing a fresh one for the cache window |
| `results()` | The `Results` history store |
| `alerts()` | The `Alerts` dispatch policy |
| `endpoint_auth()` | The `EndpointAuth` token gate |

### Reports and Outcomes

| Type | What it carries |
|---|---|
| `Status` | `Ok`, `Warning`, `Failed`, with `as_str()`, `parse(value)`, `is_alerting(alert_on_warning)` |
| `CheckOutcome` | `status`, `message`, `meta`, built by `ok()`, `ok_with`, `warning`, `failed`, and `.meta(key, value)` |
| `CheckResult` | `name`, `status`, `message`, `meta`, `duration_ms` |
| `HealthReport` | `status`, `checked_at`, `results`, plus `result(name)`, `public_json()`, `detailed_json()`, `http_status(fail_on_warning)` |
| `StoredResult` | `checked_at`, `name`, `status`, `message`, `duration_ms`, plus `status()` |
| `Results` | `record`, `latest`, `history`, `failure_count`, `prune` |
| `HealthError` | Registration refusals, with `status()` and `into_laravel_error()` |

### Checks and Notifiers

| Type | What it does |
|---|---|
| `Check` | The check trait: `name()` and `run(context)` |
| `CustomCheck` | A check from a closure: `CustomCheck::new(name, run)` |
| `CheckContext` | Framework services for checks: `new()`, `with_queue`, `with_cache`, `queue()`, `cache()` |
| `DatabaseCheck` / `CacheCheck` | `new()`, and `CacheCheck::store(name)` for a named store |
| `QueueCheck` | `new(connection, queue, max_pending, max_age_seconds)` |
| `DiskCheck` / `EnvironmentCheck` | `new(path)` / `new(vars)` |
| `HttpCheck` | `new(url, allowed_hosts, allow_private, timeout)`, `.named(name)` |
| `HeartbeatCheck` | `new(name, path, max_age_seconds)`, code-only |
| `Notifier` / `FnNotifier` / `LogNotifier` | The alert channel trait, its closure form, and the logging default |
| `Alerts` | `set_notifier`, `set_cooldown`, `offer(report)` |
| `EndpointAuth` | `new(config)`, `authorized(presented)` |

## Limitations

- The disk check proves writability, not free space; the standard library has no portable free-space call, so no number is invented.
- An allowlisted hostname that resolves to a private address is not detected, because the framework HTTP client exposes no resolver hook. The allowlist is the control.
- Alerting ships a log notifier and a `Notifier` seam, not mail or Slack channels.
- The detailed view authorizes by shared token, not by user session. Mount your own handler over `Health` for session authorization.
- History is only as complete as your `health:check` schedule; the endpoint does not store results.
- The disk and heartbeat checks use synchronous filesystem calls. On a hung network filesystem they can block past the check timeout, so point them at local paths.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-health/LICENSE).
