# rupirate-health

Health checks for Laravel Rust: pluggable database, cache, queue, disk, environment, HTTP, and heartbeat checks with stored results, alerting, and a redacted-by-default endpoint.

The framework liveness route (`/up`) proves the application boots and deliberately checks nothing else. This package is the dependency layer on top, in the shape of spatie/laravel-health rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Built-in checks, one type each: database query, cache round-trip, queue depth and age, writable directory, required environment variables, allowlisted HTTP probes, and heartbeat file freshness.
- Custom checks as a trait or a closure, registered by name.
- Concurrent runs with a per-check timeout; a hung or panicking check fails with a generic message and never hides the others.
- An endpoint that answers statuses to everyone and messages, metadata, and durations only to a request carrying the access token.
- Single-flight report caching, so polling cannot stampede the dependencies being checked.
- Stored result history with latest, per-check history, failure counts, and pruning.
- Transition-based alerting with a cooldown: log by default, your mail or Slack channel by registration.
- Sanitized output everywhere: built-ins report fixed generic messages, custom output is redacted and truncated, environment values are never shown.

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

Register the provider, then run `migrate` once for the `health_check_results` table:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::health::HealthServiceProvider);
})
```

## Quick Start

The configured checks (database and cache by default) run at `GET /health`. Poll it from your load balancer or uptime monitor; it answers 200 when healthy and 503 when a check failed, with statuses only. For details, send the token:

```bash
curl -H "X-Health-Token: $HEALTH_ACCESS_TOKEN" https://example.com/health
```

Add a custom check once, in a `booted` callback:

```rust
use rupirate::health::{CheckOutcome, CustomCheck, Health};

Application::configure()
    .with_providers(|providers| {
        providers.add(rupirate::health::HealthServiceProvider);
    })
    .booted(|app| async move {
        let health = app.resolve::<Health>().await?;
        health
            .register(CustomCheck::new("search-index", |_context| async {
                CheckOutcome::ok()
            }))
            .map_err(|error| error.into_laravel_error())?;
        Ok(())
    })
```

Schedule `health:check` every minute to store history and fire alerts, and `health:prune` daily.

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

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-health/DOCUMENTATION.md) for the full guide: every check, custom checks, the endpoint contract, stored history, alerting, and the security model.

## Limitations

- The disk check proves writability, not free space; the standard library has no portable free-space call, so no number is invented.
- An allowlisted hostname that resolves to a private address is not detected, because the framework HTTP client exposes no resolver hook. The allowlist is the control: list only hosts you trust.
- Alerting ships a log notifier and a `Notifier` seam, not mail or Slack channels. Register your channel in a `booted` callback.
- The endpoint authorizes details by shared token, not by user session. Disable it and mount your own handler over `Health` for session authorization.

## License

MIT
