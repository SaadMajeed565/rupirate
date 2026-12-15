# Laravel Rust 0.3.0 move scope

Checked the evening of 2026-12-08, against crates.io, the framework's own
bundled upgrade guide (`docs/upgrade.md` inside the published 0.3.0 crate),
the v0.2.0...v0.3.0 diff on GitHub, and the rupirate workspace.

## The release

- `laravel-rust` **0.3.0** published 2026-12-08 19:44:10 UTC (2:44 PM EST).
  `laravel-rust-core` 0.3.0 at 19:40 UTC the same day.
- 37 commits after v0.2.0. Headline: **sqlx is gone** — replaced with the
  framework's own driver layer over `tokio-postgres`, `mysql_async`, and
  `rusqlite` (#956).
- Timing: it landed about 1 hour 40 minutes after the 37-crate publish round
  on 0.2.0 finished (13:05 EST). The daily release watch runs at 08:27 EST,
  so it would not have reported this until tomorrow morning.

## Breaking API changes (2, per the framework's own upgrade guide)

1. **CSRF token mismatches now return 403, not 419.** `PreventRequestForgery`
   rejects with `403 Forbidden`, the `laravel::http::middleware::TokenMismatch`
   error, and an `X-CSRF-Error: token-mismatch` header. The `419 Page Expired`
   override is removed.
2. **Unified database API; `laravel::db::sqlx` and `laravel::db::Backend`
   removed.** The `Any*` types collapse to concrete types:
   `AnyConnection` → `Connection`, `AnyTransaction` → `Transaction`,
   `AnyQuery` → `Query`, `AnyRow` → `Row`, `AnyQueryResult` → `QueryResult`,
   `AnyResultSet` → `ResultSet`, `connection_for::<DB>` → `connection()`,
   `default_connection_for::<DB>()` → `default_connection()`,
   `db::sqlx::AssertSqlSafe` → `db::AssertSqlSafe`,
   `db::sqlx::Error` → `db::DatabaseError`, sqlx connect options →
   `laravel::config::database::{PostgresOptions, MySqlOptions, SqliteOptions}`.
   Migration signatures change from `&mut AnyTransaction<'_>` to
   `&mut Transaction<'_>`. URL-based configuration did not change.

## Behavioral changes worth knowing (from the same guide)

- PostgreSQL type-aware statement caching; raw SQL with untyped parameters
  (e.g. `concat('%', $1, '%')`) now needs an explicit cast like `$1::text`.
- Fallbacks handle only `GET` and `HEAD`; unknown API URIs get a JSON 404;
  wrong method on an API route gets a JSON 405.
- Idle connections close after 75 seconds (`SERVER_IDLE_TIMEOUT`).

## Workspace impact (verified by grep, `target/` excluded)

- **24 crates pin `laravel-rust` 0.2** (47 pin lines across them), plus the
  testbed. The facade crate does not pin laravel-rust directly.
- **Removed names actually used: only two.**
  - `AnyTransaction`: 63 occurrences, in 32 files.
  - `AnyConnection`: 1 occurrence (`rupirate-tenancy/src/store.rs:66`).
  - Files per crate: passport 19, tenancy 3, permission 3, settings 2,
    sanctum 2, medialibrary 2, suspicious-login 1, activitylog 1 — 33 files
    across 8 crates.
- **Not used anywhere:** `AnyQuery`, `AnyRow`, `AnyQueryResult`,
  `AnyResultSet`, `connection_for`, `default_connection_for`, `db::sqlx`,
  `sqlx::`, `PgConnectOptions`, `MySqlConnectOptions`, `SqliteConnectOptions`.
  No crate depends on `sqlx` directly. CORRECTION (found during the move):
  the testbed DID use `AnyTransaction` — 18 occurrences in 9 files under
  `database/migrations/`, all renamed mechanically per the upgrade guide.
  No other removed name appears in the testbed.
- **Sanctum note (decision, not a break):** `rupirate-sanctum/src/guard.rs`
  deliberately returns `419` itself (`laravel::abort(419)`, 3 spots) and its
  SPA tests assert 419. That still compiles, but it is now inconsistent with
  the framework's own 403 + `X-CSRF-Error` convention. Whether sanctum should
  follow the framework is a call to make during the move.

## Cost shape

- Code change: a mechanical rename in 8 crates (64 spots). Smaller than the
  0.2.0 move, which needed the `migrations!` macro move in 7 crates.
- Version cost: the same as 0.2.0 — every crate that bumps 0.2 → 0.3 needs a
  new published version, so a full republish round follows, plus the facade
  and a GitHub push.
- Open entanglement: facade 0.2.1 (with socialite as the 38th module) is still
  built locally and unpublished. If the workspace moves to 0.3, the facade
  ships on 0.3 crates instead; if it holds on 0.2, facade 0.2.1 ships as-is.
