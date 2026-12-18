# rupirate-health Completion Report

Date: 2026-12-15. Status: built, not shipped. Nothing published, pushed, or committed. Facade not edited; wiring spec below for coordinator integration. A runtime restart killed the previous builder mid-package; this finisher audited every file line by line, verified before trusting, fixed what the audit found, and re-verified.

## Verdict

Necessity PASS, built. Version 0.1.0. The partial work was substantially complete and compiling; the finisher pass hardened it rather than rewriting it.

## Necessity evidence (installed laravel-rust 0.3.0 source)

Re-verified by this finisher in `~/.cargo/registry/src/index.crates.io-*/laravel-rust-0.3.0/src/foundation/kernel.rs`: the framework health route (`health()` at line 756) is liveness-only. It answers whether the application boots and checks no dependency. That is why health re-passed necessity after its earlier removal: pluggable dependency checks, stored history, and alerting are a distinct layer the framework deliberately does not provide, and this package builds on framework primitives (queue and cache managers, the HTTP client, the database connection) instead of duplicating the liveness route, which stays untouched.

## API shape

Entry point `Health` (provider `HealthServiceProvider`, `HEALTH_*` env config validated fail-closed at boot, one migration for `health_check_results`). One concept per type:

- `Health` (`health.rs`): registry and runner. Checks run concurrently inside the calling task (a spawn would lose framework context), each timeout-bounded and panic-caught; `report()` is single-flight with a cache window so polling cannot stampede dependencies; registry capped at 64.
- `Check` / `CustomCheck` / `CheckContext` (`check.rs`): the check contract.
- Built-in checks, one type each (`checks/`): `DatabaseCheck` (real `SELECT 1`), `CacheCheck` (unique-key round-trip), `QueueCheck` (depth and oldest-pending age via `QueueManager::sizes`, uncountable drivers warn), `DiskCheck` (writability probe, no invented free space), `EnvironmentCheck` (names only, never values), `HttpCheck` (allowlisted probes), `HeartbeatCheck` (stale-file detection, code-registered).
- `HealthReport` / `CheckResult` / `CheckOutcome` / `Status` (`report.rs`): public JSON is statuses and names only; detailed JSON adds sanitized messages, metadata, durations.
- `Results` (`results.rs`): stored history, latest per check, per-check history, failure counts, retention prune.
- `Alerts` / `Notifier` / `FnNotifier` / `LogNotifier` (`alerts.rs`): transition-based alerting with a one-hour cooldown; log by default, channel by registration. No mail or Slack channel is faked.
- `EndpointAuth` (`endpoint.rs`): constant-time token gate for the detailed view; empty token refuses everyone; wrong token gets the public view, not an error.
- Commands: `health:check` (run, store, alert, non-zero exit on failure), `health:prune`.

## Hostile coverage

- Endpoint leakage: public answer carries no messages, metadata, durations, versions, or paths; `cache-control: no-store` and `nosniff`; endpoint takes no input that influences checks, so no probing or SSRF surface on the route.
- SSRF: HTTP probe URLs are operator-configured, host-allowlisted, userinfo refused, redirects never followed, private/loopback/link-local/shared/documentation IP literals refused by default even when allowlisted (cloud metadata address included), numeric host forms (`0x7f000001`, `2130706433`, leading-zero octets) refused, response body never stored or shown, only status and allowlisted host reported. Residual, documented: an allowlisted hostname resolving to a private address (DNS rebinding) is not detected because the framework client exposes no resolver hook.
- Stampede and hangs: per-check timeout (clamped 100 ms to 60 s even for hand-built config), single-flight report cache, capped registry and URL list. A hung or panicking check fails with a generic message and never hides the others; panic payloads never reach a report.
- Sanitized failures: built-ins report fixed generic messages (raw driver errors go to logs only); custom output is control-stripped, credential-redacted (assignments, URL userinfo, bearer tokens), and truncated; secret-shaped metadata keys lose their values; storage re-sanitizes so a hand-built report cannot smuggle raw text into history.
- Finisher fixes with tests: a multibyte-whitespace panic in the redactor (a non-breaking space after `password=` sliced mid-character and would have crashed the endpoint), `api-key`/`access_key`/`session` redaction keys, URL userinfo without a password, alert delivery failure no longer consuming the cooldown, boot refusal when the `http` check is enabled without URLs or an allowlist, and a README example that re-registered a check per request and would have panicked on the second call.

## Verification

Run 2026-12-15 in an isolated two-crate workspace (`~/workspace/.tmpdir/health-pulse-iso2/`) because the shared workspace target lock and disk quota are contended by parallel builders (several attempts died on `Disk quota exceeded` before completing; the numbers below are from completed runs); both crates are already workspace members. Offline, `-j 2`, SQLite in-memory test application:

- `cargo test`: 31 passed (22 unit, 4 integration, 5 red-team), 0 failed. One pre-existing red-team failure was found and fixed in this pass: DSN redaction kept the internal host, so the whole URL authority is now dropped when userinfo is present.
- `cargo clippy --all-targets -- -D warnings`: clean. `cargo fmt --check`: clean.
- `cargo package --list`: complete (src, migration, build.rs, README, DOCUMENTATION, CHANGELOG, LICENSE).

## Facade wiring spec (coordinator)

In `rupirate/Cargo.toml` dependencies (alphabetically after `rupirate-feed`, before `rupirate-holidays`):

```toml
rupirate-health = { version = "0.1", path = "../rupirate-health", optional = true }
```

In `rupirate/Cargo.toml` features (same position):

```toml
health = ["dep:rupirate-health"]
```

In `rupirate/src/lib.rs` (same position):

```rust
#[cfg(feature = "health")]
pub use rupirate_health as health;
```

User install: `rupirate = { version = "0.3", features = ["health"] }`. Provider path: `rupirate::health::HealthServiceProvider`.

## Caveats

- Own audit, not independent. No real-app run. Database proofs are SQLite only; no live Redis, queue driver, or external HTTP target was tested.
- The disk check proves writability, not free space; no portable statvfs in std, so no number is invented. Disk and heartbeat checks use synchronous filesystem calls and can block past the timeout on a hung network filesystem; point them at local paths.
- Alerting ships a log notifier and a `Notifier` seam, not mail or Slack channels. The detailed view authorizes by shared token, not session; mount your own handler over `Health` for session authorization.
- History is only as complete as the `health:check` schedule; the endpoint does not store results. The environment check reads the process environment, which `Application::run` populates from `.env`.
- Design defaults chosen by the builders: endpoint on with statuses only, 10-second report cache, 5-second check timeout, database and cache checks by default, 30-day retention, one-hour alert cooldown.

## Needs from user

- Approve ship (publish 0.1.0, facade wiring, push) when ready. Nothing shipped yet.
- Confirm the public statuses-only endpoint default and the notifier seam instead of built-in mail/Slack.
