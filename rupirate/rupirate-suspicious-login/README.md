# rupirate-suspicious-login

Detect logins from new devices or locations for Laravel Rust, Spatie
`spatie/laravel-suspicious-login` v1 style.

This crate records every login attempt, scores successful logins
against a risk policy, and notifies or blocks by risk level. It ports
the upstream package's behavior to Laravel Rust. It is not affiliated
with Spatie.

## Features

- Risk scoring per successful login, capped at 100, with medium (40)
  and high (70) thresholds matching upstream defaults.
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

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["suspicious_login"] }
```

```bash
# Or with cargo:
cargo add rupirate --features suspicious_login
```

Examples use the facade paths (`rupirate::suspicious_login::`). If you installed the crate directly, use `rupirate_suspicious_login::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-suspicious-login = "0.3.0"
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::suspicious_login::SuspiciousLoginServiceProvider);
})
```

Run the migration for the `suspicious_login_attempts` table:

```bash
laravel migrate
```

## Quick Start
The examples below use the rupirate facade, the recommended way to use this package.

Score a login in your login handler, after the credentials check
out:

```rust
use rupirate::suspicious_login::{
    LoginContext, LoginOptions, SuspiciousLoginMonitor,
};

let assessment = monitor
    .record_success(
        "user-42",
        &LoginContext::from_request(&request),
        LoginOptions::new().email("user@example.com"),
    )
    .await?;
if assessment.blocked {
    // End the session: this login was blocked.
}
```

Or let the `attempt` helper do the credential check, the recording,
and the logout-on-block for you. See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-suspicious-login/DOCUMENTATION.md) for the full guide.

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

## Limitations

- No geolocation or reputation backend ships in the crate. With the
  null defaults, country and travel checks never fire.
- The unsigned device cookie only works on routes behind the web
  group's `EncryptCookies`. Outside it, use the signed form.
- A blocked login through the helpers returns 403, not the 422
  validation error upstream PHP returns.
- The lightweight sync service keeps known logins in memory, so a
  restart resets its baseline.

## License

MIT
