# rupirate-pulse Completion Report

Date: 2026-12-15. Status: built, not shipped. Nothing published, pushed, or committed. Facade not edited; wiring spec below for coordinator integration. A runtime restart killed the previous builder mid-package; this finisher audited every file line by line, verified before trusting, fixed what the audit found, and re-verified.

## Verdict

Necessity PASS, built as the maximum honest subset the framework surface supports. Version 0.1.0. Boundaries held against siblings: queue throughput, failed jobs, and supervisors belong to rupirate-horizon (pulse keeps only a live queue-depth card and slow-job tail); dependency health belongs to rupirate-health.

## Necessity evidence (installed laravel-rust 0.3.0 source)

Re-verified by this finisher: grep `pulse` over all 22 framework crates finds no Pulse feature. The framework provides OpenTelemetry export and tracing, but no in-app aggregated metrics store or dashboard. It does provide the instrumentation surfaces pulse builds on, each verified in source:

- The database query listener (`db::listen`, `QueryInfo` in `laravel-rust-database-0.3.0/src/db/diagnostics.rs`): SQL with placeholders, elapsed time, and bindings whose values are hidden unless a query opts into `bind_visible`. Pulse never reads bindings at all.
- `JobProcessed` events with duration, and `QueueManager::sizes` for depths.
- `laravel::task::background` for shutdown-aware background work sharing the application context; provider boot runs inside that context.
- The framework does not provide: a global-middleware registration for packages, a cache hit/miss event hook, a global exception-report hook, an application user type a package can read, or a matched-route pattern on the request. So request recording needs explicit middleware attachment, there is no cache or per-user card, handled exceptions record explicitly, and paths are normalized instead of using route patterns. Each gap is documented, none is faked.

## API shape

Entry point `Pulse` (provider `PulseServiceProvider`, `PULSE_*` env config validated fail-closed at boot, one migration for `pulse_aggregates`). One concept per type:

- `Pulse` (`pulse.rs`): bounded recording buffer with a dropped-entry counter and usage sampling. Recording is fail-open: recorders sanitize and buffer, never write on the request path, never fail the work they observe.
- Recorders (`recorders/`): `Usage` and `SlowRoutes` (middleware-fed, normalized paths), `SlowQueries` (query listener, SQL fingerprints), `SlowJobs` (`JobProcessed`), `Exceptions` (5xx by route plus explicit handled-exception recording, messages off by default).
- Cards: `Queues` (live depths, `None` for uncountable drivers, never invented zeros), `Servers` (live `/proc` snapshot, `None` for unexposed fields, no stored fleet heartbeats).
- `Aggregates` (`aggregates.rs`): minute buckets keyed kind and sanitized key, upserted at flush; summary cards ranked per signal; retention prune.
- `DashboardAuth` + `require_pulse_token` + routes (`dashboard.rs`): off by default, constant-time `X-Pulse-Token` header, empty token refuses everyone, HTML page with escaping plus `no-store`, `nosniff`, and a `default-src 'none'` CSP, JSON summary API.
- `record_pulse` middleware (`middleware.rs`), commands `pulse:summary` and `pulse:prune`.
- Flush loop: the provider starts a `laravel::task::background` loop flushing every `PULSE_FLUSH_SECONDS` in every recording process, so a worker's slow-job buffer persists without writing on the request path. Dashboard reads and `pulse.flush()` also flush on demand.

## Hostile coverage

- Dashboard exposure: routes register only when `PULSE_DASHBOARD_ENABLED=true`, every route still requires the token, short tokens fail the boot, and disabled versus wrong-token refusals are the same 403. Token travels only in a custom header, never a query string.
- PII and secret capture: query strings, headers, bodies, and query bindings are never read; paths collapse identifier segments (numbers, UUIDs, emails, percent-encoded, token-shaped) to `{id}`; SQL fingerprints drop string literals in every shape tested (single, double, dollar-quoted, backslash-escaped), numbers including hex and exponents, and comments; exception messages are off by default and sanitized when on; job names and free text are credential-redacted and truncated.
- XSS: recorded keys are sanitized at record time and escaped again at render time; a `<script>` job name renders as text, covered by a red-team test.
- Bounded storage: capped buffer with drop counter, minute aggregation, per-flush distinct-key cap (1024) so hostile unique paths cannot mint unbounded rows in one flush, key length capped at the column width, durations clamped so aggregate sums cannot overflow, summary reads capped newest-first, retention prune.
- Fail-open: recording never blocks or panics in observed work; flush failures log and swallow. Finisher fixes with tests: a multibyte-whitespace panic in the exception-text redactor, SQL literal shapes that leaked (double-quoted, dollar-quoted, backslash-escaped, hex, exponent), token-shaped path segments under 24 characters, an upsert fallback that reported success when the insert had failed for a real reason, summary truncation keeping the oldest buckets instead of the newest, and the middleware flushing to the database before returning the response (now the background loop owns flushing, which also fixes worker processes never persisting their buffer).

## Verification

Run 2026-12-15 in an isolated two-crate workspace (`~/workspace/.tmpdir/health-pulse-iso2/`) because the shared workspace target lock and disk quota are contended by parallel builders (several attempts died on `Disk quota exceeded` before completing; the numbers below are from completed runs); both crates are already workspace members. Offline, `-j 2`, SQLite in-memory test application:

- `cargo test`: 27 passed (18 unit, 5 integration, 4 red-team), 0 failed. Three pre-existing failures were found and fixed in this pass: path normalization produced a double leading slash, the dashboard refusal returned 500 instead of 403, and sub-millisecond requests truncated to 0 ms and hid from a 1 ms slow threshold (durations now round up). Includes a real slow recursive-CTE query recorded by fingerprint with its literal absent from storage.
- `cargo clippy --all-targets -- -D warnings`: clean. `cargo fmt --check`: clean.
- `cargo package --list`: complete (src, migration, build.rs, README, DOCUMENTATION, CHANGELOG, LICENSE).

## Facade wiring spec (coordinator)

In `rupirate/Cargo.toml` dependencies (alphabetically after `rupirate-permission`, before `rupirate-response-cache`):

```toml
rupirate-pulse = { version = "0.1", path = "../rupirate-pulse", optional = true }
```

In `rupirate/Cargo.toml` features (same position):

```toml
pulse = ["dep:rupirate-pulse"]
```

In `rupirate/src/lib.rs` (same position):

```rust
#[cfg(feature = "pulse")]
pub use rupirate_pulse as pulse;
```

User install: `rupirate = { version = "0.3", features = ["pulse"] }`. Provider path: `rupirate::pulse::PulseServiceProvider`.

## Caveats

- Own audit, not independent. No real-app run. Database proofs are SQLite only; no live Redis or queue driver tested, and the server card is Linux `/proc` only.
- Buffered entries are lost if a process exits before a flush; pulse is operational signal, not an audit log. Sampling is deterministic (first N of each 100), so usage counts are a share, not a random sample.
- Path normalization cannot collapse every identifier: a username slug in a path can still be stored, because the framework exposes no matched-route pattern. Query bindings are never read, but raw SQL with inlined literals relies on fingerprinting.
- No cache hit/miss card, no per-user usage card, no stored server heartbeats, no global exception hook: the framework surfaces for them do not exist, documented rather than faked.
- The dashboard authorizes by shared token, not session; mount your own handlers over the concepts for session authorization.
- Design defaults chosen by the builders: dashboard off, 7-day retention, 1000 ms slow thresholds, 1024-entry buffer, 5-second flush, exception messages off.

## Needs from user

- Approve ship (publish 0.1.0, facade wiring, push) when ready. Nothing shipped yet.
- Confirm the token-header dashboard and explicit middleware attachment as the right defaults.
