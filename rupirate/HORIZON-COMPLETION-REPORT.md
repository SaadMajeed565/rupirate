# rupirate-horizon Completion Report

Date: 2026-12-15. Status: built, not shipped. Nothing published, pushed, or committed. Facade not edited; wiring spec below for coordinator integration.

## Verdict

Necessity PASS, built as the maximum honest subset the framework surface supports. Version 0.1.0.

## Necessity evidence (installed laravel-rust 0.3.0 source)

Checked in `~/.cargo/registry/src/index.crates.io-*/laravel-rust-*-0.3.0/src/` (grep `horizon`: one minified JS asset substring, no Horizon feature):

- Framework provides, and horizon builds on:
  - `JobProcessed`/`JobFailed` events with `JobInfo` (id, name, connection, queue, attempt), outcome, and duration (`laravel-rust-queue/src/queue/events.rs`). Sync jobs dispatch no events.
  - `QueueManager::sizes(connection, queue)` public queue counts (`pending`, `delayed`, `reserved`, `oldest_pending`, `approximate`), `default_connection()`, `connection_names()`.
  - Failed jobs stored in a database table (`job_id`, `connection`, `queue`, `payload`, `error`, `failed_at`); database/Redis/SQS/cloud/custom drivers.
  - `queue:work` worker command and console `queue:failed`/`queue:retry`/`queue:forget`.
- Framework does not provide:
  - Metrics recording, aggregation, or dashboard of any kind.
  - A public failed-jobs reader (`Failed::all/find/forget` are `pub(crate)`), or public raw requeue (payload fields are `pub(crate)`).
  - A supervisor process or worker registry; no wait-time field in job events.
- Horizon therefore: records metrics from events, reads depths through `sizes`, reads the failed-jobs table directly with payload redaction, offers opt-in retry only for a database connection, and renders supervisor pools as `queue:work` commands. It never invents worker state.

## API shape

Entry point `Horizon` (provider `HorizonServiceProvider`, `HORIZON_*` env config, validated fail-closed at boot; one migration for `horizon_metrics`). Concept classes, one per file:

- `Metrics` (`metrics.rs`): per-minute aggregate buckets keyed connection/queue/job/outcome; summary with totals, per-queue and per-job totals, throughput series, last activity; prune by retention.
- `Queues` (`queues.rs`): watched-queue depths from the framework; uncountable drivers report `None`, never invented zeros.
- `FailedJobs` (`failed_jobs.rs`): list/count/find/forget, opt-in database retry; payloads redacted to name plus data shape (keys and types only), error preview truncated.
- `Supervisors`/`SupervisorPool` (`supervisors.rs`): pool declaration and `queue:work` command rendering with identifier validation against flag smuggling.
- `DashboardAuth` + routes (`dashboard.rs`): off by default, `X-Horizon-Token` header, constant-time compare, HTML page with escaping, JSON API, retry/delete endpoints.
- Commands (`commands.rs`): `horizon:summary`, `horizon:prune`.

## Hostile coverage

- Dashboard authorization: routes not registered unless enabled; empty token refuses everyone; minimum token length enforced when set; disabled and wrong-token refusals identical; token only via custom header (never query string), routes outside the web group so CSRF middleware does not block header clients and no session is involved.
- Payload PII/secrets: payload values never leave the table; only job name and data key/type shape, capped at 64 keys; context/hidden context excluded; unparsable payload yields nothing, never raw text; error preview truncated (may still contain sensitive text, documented; dashboard stays token-gated).
- Retry/delete authorization: same token gate; retry additionally disabled unless `HORIZON_RETRY_CONNECTION` names the failed job's exact connection; retry insert/delete failure logs duplicate risk.
- Unbounded storage: write-time minute aggregation bounds rows by queues x jobs x minutes; retention prune; watched queues capped at 64; summary window clamped; failed list limit/offset clamped; recorded names truncated.
- XSS: all interpolated dashboard strings escaped (`&<>"'`); JSON via serde.
- SQL injection: table names from config must be plain identifiers, validated at boot, since table names cannot be bound parameters.
- Monitoring must not break jobs: recording errors logged and swallowed; recording can be disabled.

## Verification

Run 2026-12-15 in an isolated copy (`~/workspace/.tmpdir/fortify-horizon-iso`, fortify+horizon only) because the shared workspace build lock was held by parallel builders; the real workspace `cargo metadata` resolves with both crates as members. Offline, `-j 2`, SQLite in-memory test application:

- `cargo test`: 19 passed (7 unit, 6 integration, 6 red-team), 0 failed. Doc tests: 2 ignored.
- `cargo clippy --all-targets -- -D warnings`: clean.
- `cargo fmt --check`: clean.
- `cargo package --list`: complete (src, migration, build.rs, README, DOCUMENTATION, CHANGELOG, LICENSE). `cargo publish --dry-run` was attempted and timed out compiling under machine contention; not completed, nothing published.

## Facade wiring spec (coordinator)

In `rupirate/Cargo.toml` dependencies:

```toml
rupirate-horizon = { version = "0.1", path = "../rupirate-horizon", optional = true }
```

In `rupirate/Cargo.toml` features (alphabetically after `holidays`, before `honeypot`):

```toml
horizon = ["dep:rupirate-horizon"]
```

In `rupirate/src/lib.rs` (same position):

```rust
#[cfg(feature = "horizon")]
pub use rupirate_horizon as horizon;
```

User install: `rupirate = { version = "0.3", features = ["horizon"] }`. Provider path: `rupirate::horizon::HorizonServiceProvider`.

## Caveats

- Own audit, not independent. No real-app run. No live Redis/SQS/cloud queue tested; database proofs are SQLite only.
- Metrics depend on `JobProcessed`; sync jobs and processes without the provider are not recorded. Recording adds one database write per attempt (disable switch provided).
- No worker registry exists in the framework: last activity is a proxy signal, stated as such. Supervisor pools render commands; the process manager runs them.
- Failed-job inspection reads the framework table directly because no public reader exists; needs the database failed-jobs store.
- Retry only for an opted-in database connection, payload reinserted unchanged (dispatch timestamp/deduplication ID not refreshed, unlike `queue:retry`); other drivers use `queue:retry`.
- Dashboard authorizes by shared token only; session authorization means mounting own handlers over the concepts.
- Queue depths may be `None` or approximate depending on driver.
- Design defaults chosen by builder: dashboard off by default, minute buckets, 7-day retention, retry disabled unless configured, 500-char error preview.

## Needs from user

- Approve ship (publish 0.1.0, facade wiring, push) when ready. Nothing shipped yet.
- Confirm token-header dashboard auth and opt-in-only retry as the right defaults.
