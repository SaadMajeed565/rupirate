# Changelog

## 0.4.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- `workflow:recover` now waits until a run is 15 minutes overdue (Laravel Rust 0.7); schedule monitors should not expect immediate recovery.

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- Added scheduled-task monitoring (the `schedule` feature, on by default; facade forwarding feature `pulse_schedule`): last run, duration, and outcome per task from the framework scheduler events, with missed and late detection. Register each task explicitly so a task that never fires reports as missed.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.2.0

- rupirate-horizon merged into pulse: one performance and queue-operations dashboard, one provider, config (`PULSE_*`), token, and command pair. Queue operations arrive whole behind the new `queues` feature (on by default): job throughput/outcome/runtime metrics in `pulse_job_metrics` (`JobMetrics`, `QueueSummary`, `QueueTotals`), queue depths with oldest-pending age and approximate flag, failed-job inspection with redacted payloads plus deletion and opt-in database retry, supervisor pools, and the `/pulse/api/failed` dashboard endpoints. Recorder families are features — `requests`, `queries`, `queues`, all default — so a queue-only install (`default-features = false, features = ["queues"]`, the horizon replacement) records no routes or queries, and every combination carries the same dependency tree.
- Migration: `Horizon`/`HorizonServiceProvider`/`HorizonConfig`/`HorizonError` become the pulse names; `HORIZON_*` env becomes `PULSE_*` (`HORIZON_RECORDING_ENABLED` → `PULSE_QUEUE_RECORDING_ENABLED`); `horizon.metrics()` becomes `pulse.job_metrics()`; `depths(&manager)` becomes `depths()`; `/horizon` + `X-Horizon-Token` + `horizon:*` commands become `/pulse` + `X-Pulse-Token` + `pulse:*`. The `horizon_metrics` table is not migrated; `pulse_job_metrics` starts empty and the old table can be dropped.
- Pulse changes: `QueueDepth` gains `oldest_pending_at` and `approximate`; `PulseError` gains `FailedJobNotFound` and `RetryNotAllowed`; the default install records job throughput (one aggregated upsert per attempt; opt out with `PULSE_QUEUE_RECORDING_ENABLED=false` or by dropping `queues`) and `pulse:prune`/`pulse:summary` cover both tables.

## 0.1.0

- First release. Production performance recording on framework surfaces: request usage and slow routes through middleware, slow queries through the database listener (fingerprinted, bindings never read), slow jobs through job events, 5xx and explicit exceptions, queue depths, and a live server snapshot. Minute-aggregate storage with pruning, bounded fail-open buffering, sampling, and a token-gated dashboard that is off by default.
