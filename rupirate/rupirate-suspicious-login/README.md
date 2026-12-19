# rupirate-suspicious-login

[![crates.io](https://img.shields.io/crates/v/rupirate-suspicious-login.svg)](https://crates.io/crates/rupirate-suspicious-login)
[![downloads](https://img.shields.io/crates/d/rupirate-suspicious-login.svg)](https://crates.io/crates/rupirate-suspicious-login)
[![license](https://img.shields.io/crates/l/rupirate-suspicious-login.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-suspicious-login/LICENSE)
[![docs.rs](https://docs.rs/rupirate-suspicious-login/badge.svg)](https://docs.rs/rupirate-suspicious-login)

Detect logins from new devices or locations for Laravel Rust. This package records every login attempt, scores successful logins against a risk policy, and notifies or blocks by risk level, so a stolen password used from a new device or country is caught at the door.

## Features

- Risk scoring per successful login, capped at 100, with medium (40) and high (70) thresholds.
- Database attempt history with a migration, plus an in-memory store
  for tests and apps without a database.
- Failed-login recording that feeds the failed-attempts and
  credential-stuffing checks.
- Geolocation and IP reputation as traits, so you wire your own
  backend or use the static table for tests.
- A device cookie that marks a browser as known even when the user
  agent changes, with an HMAC-signed form for routes without cookie
  encryption.
- Login helpers that check credentials through the guard, record the
  attempt, and log a blocked login out with a 403.
- Events for recorded, detected, and blocked logins, and a queued
  warning mail on medium and high risk.
- Commands to list, forget, and prune recorded attempts.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["suspicious_login"] }
```

```bash
# Or with cargo:
cargo add rupirate --features suspicious_login
```

Examples use the facade paths (`rupirate::suspicious_login::`). If you installed the crate directly, use `rupirate_suspicious_login::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-suspicious-login = "0.3.1"
```

Register the provider:

```rust
use laravel::Application;
use rupirate::suspicious_login::SuspiciousLoginServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(SuspiciousLoginServiceProvider);
});
```

Run the migration for the `suspicious_login_attempts` table:

```bash
laravel migrate
```

## Quick Start

Score a login in your login handler, after the credentials check out:

```rust
use laravel::http::Request;
use rupirate::suspicious_login::{
    Assessment, LoginContext, LoginOptions, SuspiciousLoginMonitor,
};

async fn after_login(
    monitor: &SuspiciousLoginMonitor,
    request: &Request,
) -> laravel::Result<Assessment> {
    let assessment = monitor
        .record_success(
            "user-42",
            &LoginContext::from_request(request),
            LoginOptions::new().email("user@example.com"),
        )
        .await?;
    if assessment.blocked {
        // End the session: this login was blocked.
    }
    Ok(assessment)
}
```

The first login is the baseline and scores 0. A later login from a new device, IP, and country scores 65, medium risk, and queues a warning mail. Or let the `attempt` helper do the credential check, the recording, and the logout-on-block for you.

## Configuration

| Setting | Env | Default |
|---|---|---|
| `notify_on_suspicious` | `SUSPICIOUS_LOGIN_NOTIFY` | `true` |
| `max_known_per_user` | `SUSPICIOUS_LOGIN_MAX_KNOWN` | `10` |
| `medium_threshold` | `SUSPICIOUS_LOGIN_MEDIUM_THRESHOLD` | `40` |
| `high_threshold` | `SUSPICIOUS_LOGIN_HIGH_THRESHOLD` | `70` |
| `preset` | `SUSPICIOUS_LOGIN_PRESET` | `"default"` |
| `prune_after_days` | `SUSPICIOUS_LOGIN_PRUNE_AFTER_DAYS` | `365` |
| `failed_attempt_threshold` | `SUSPICIOUS_LOGIN_FAILED_ATTEMPT_THRESHOLD` | `5` |
| `failed_attempt_window_minutes` | `SUSPICIOUS_LOGIN_FAILED_ATTEMPT_WINDOW_MINUTES` | `15` |
| `credential_stuffing_threshold` | `SUSPICIOUS_LOGIN_CREDENTIAL_STUFFING_THRESHOLD` | `5` |
| `credential_stuffing_window_minutes` | `SUSPICIOUS_LOGIN_CREDENTIAL_STUFFING_WINDOW_MINUTES` | `60` |
| `impossible_travel_max_speed_kmh` | `SUSPICIOUS_LOGIN_IMPOSSIBLE_TRAVEL_MAX_SPEED_KMH` | `900` |
| `impossible_travel_min_distance_km` | `SUSPICIOUS_LOGIN_IMPOSSIBLE_TRAVEL_MIN_DISTANCE_KM` | `300` |
| `unusual_time_utc_offset_hours` | `SUSPICIOUS_LOGIN_UNUSUAL_TIME_UTC_OFFSET_HOURS` | `0` |
| `notify_cooldown_minutes` | `SUSPICIOUS_LOGIN_NOTIFY_COOLDOWN_MINUTES` | `60` |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-suspicious-login/DOCUMENTATION.md) for the full guide: risk scoring and policies, attempt history, failed logins, geolocation and reputation, the device cookie, actions, events, login helpers, and commands.

## Limitations

- No geolocation or reputation backend ships in the crate. With the
  null defaults, country and travel checks never fire.
- The unsigned device cookie only works on routes behind the web
  group's `EncryptCookies`. Outside it, use the signed form.
- A blocked login through the helpers returns 403 with a plain
  message, so your login form handles it as a refusal, not a
  validation error.
- The lightweight sync service keeps known logins in memory, so a
  restart resets its baseline.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-suspicious-login/LICENSE).
