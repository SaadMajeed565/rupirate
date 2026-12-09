# Tenancy audit — Step A (audit) + Step A2 (red-team)

- **Crate:** `~/workspace/rupirate/rupirate-tenancy/` (`rupirate-tenancy` 0.1.0, multi-tenancy for Laravel Rust in the spirit of stancl/tenancy for Laravel PHP: tenant identification, per-tenant database connections, cache/storage/queue scoping)
- **Auditor:** Panda, re-read from scratch. The whole crate was read line by line — every `src/` file (1,149 lines), the migration (12 lines), `tests/package.rs` (305 lines), README, CHANGELOG, Cargo.toml (1,466 lines total) — plus the framework layers the crate's claims rest on (`laravel-rust-database-0.1.4`: `default_connection_name()` / `using_connection` / task-local transaction joining / `outside_transaction()`; `laravel-rust-core-0.1.4`: task-local context; `laravel-rust-http-0.1.4`: `request.host()` and trusted proxies; the `refresh_database()` test harness). Every finding below was verified against the code I read myself; every red-team finding was proven live by a test in `tests/redteam.rs` (kept as regression tests — see Step A2).
- **Date:** 2026-12-05
- **Commit audited:** `d73a552` ("Drop the planned brand-rename warning, rupirate is final") — the last commit that touched this crate; the working tree is clean apart from this audit's own files. No source code was changed by this audit. (Local HEAD at audit time was `823f3cc`, a docs-patch release commit that does not touch this crate.)
- **Verification runs (mine, not inherited):** `cargo test -p rupirate-tenancy` — 3 lib unit tests pass; 7 integration tests: **6 passed, 1 FAILED** (`storage_paths_are_scoped_per_tenant` — see A-M8); 13 red-team tests, all passing (they assert the vulnerable behaviour — see Step A2). `cargo clippy -p rupirate-tenancy --all-targets` — clean, no warnings. `cargo fmt -p rupirate-tenancy --check` — **fails** (diffs in `src/commands.rs`, see A-L8). `cargo audit` ran fresh: 3 vulnerabilities workspace-wide (calamine 0.38 RUSTSEC-2026-0628, lopdf 0.35 RUSTSEC-2026-0187, rsa 0.9.10 RUSTSEC-2023-0071) — **none is in this crate's tree** (`cargo tree -p rupirate-tenancy --depth 1`: laravel-rust 0.1.4, serde 1.0.229, tokio 1.54.1, tracing 0.1.44). No `unsafe` blocks, no `todo!`/`unimplemented!`. The only `unwrap`/`expect` in production code is `exe_path()`'s `.expect()` (`src/commands.rs:269`, see A-L3).
- **Background read (context only):** `~/workspace/rupirate/PERMISSION-AUDIT.md`, `SOCIALITE-AUDIT.md`, `CASHIER-AUDIT.md`, `SANCTUM-AUDIT.md` (format and severity scale), `~/workspace/rupirate/QA-REPORT.md` and `FIX-REPORT.md`, `~/workspace/rupirate/HARDENING-LOG.md`.
- **Conventions:** every finding cites `file:line`. Anything not verified by reading code or running a test is marked **unverified**. Severity is impact × likelihood in this crate as written, not in a hypothetical hardened deployment. Findings in the framework's database layer are marked **[framework]** — the crate inherits them and cannot fix them in-crate, but they bound what this crate can claim.

## Summary — finding counts

| Section | Critical | High | Medium | Low | Total |
|---|---|---|---|---|---|
| Step A — audit (production readiness, quality, tests, docs) | 0 | 3 | 8 | 8 | 19 |
| Step A2 — red-team (attack traces) | 0 | 3 | 7 | 2 | 12 |
| **Total** | **0** | **6** | **15** | **10** | **31** |

Headline: the core idea is sound — per-tenant runtime connections, context-carried tenant id, prefixed cache/storage/queue names — but the crate's central invariant is broken in the one place it matters most. The "central" lookups (`find` / `find_by_domain` / `all` / `current`) resolve "central" through `db::manager().default_connection_name()`, which inside `run_as` returns the *tenant* connection, so the README's headline claim — "Central lookups always query the default connection explicitly, so they work even inside `run_as`" — is false, proven live in both directions (lookups fail on a tenant DB with no `tenants` table, and return a record from the tenant DB when one exists). `Tenancy::create` has the same shape: no validation at all, and a bare `create!` that writes to whatever connection is currently default, so creating a tenant inside `run_as` silently lands the row in the tenant's database. The tenant's `database` URL is used verbatim with no ownership check, so a tenant can be pointed at another tenant's file and read it — proven live. Around that core: storage paths escape through a `..` tenant id, cache keys collide on `:`, the configured cache prefix is dead, subdomain identification accepts any host, domain matching fails open to central on case/trailing-dot mismatches, `tenants:create` prints the database password, and queue scoping is a name with no worker-side switch. The baseline test suite is red (the crate's own tests contradict each other on `..` semantics). No Critical was found — every High needs either tenant-context execution or tenant-creation privilege, not an unauthenticated remote exploit — but the three Highs are all in the isolation core, and this crate is not production-ready until they are fixed.

## Framework facts verified (read the framework source, not assumed)

- **`default_connection_name()` returns the task-local `using_connection` override when one is set.** `laravel-rust-database-0.1.4/src/db.rs:575-585`; the doc example literally asserts this. So inside `run_as`, `Tenancy::find` / `find_by_domain` / `all` — which resolve "central" via `default_connection_name()` (`src/tenancy.rs:100-128`) — query the TENANT database, not central. This is the mechanism behind R-H1.
- **`using_connection` applies inside the future, including framework `task::spawn`; raw `tokio::spawn` tasks and new application scopes do NOT inherit it** (`db.rs:623-636`). Context is `tokio::task_local!` (`laravel-rust-core-0.1.4/src/context/mod.rs:31`) — per-task, does not leak across requests; raw `tokio::spawn` does not inherit it. This is the mechanism behind R-L2.
- **`On::Default` resolves via `db::default_connection()` → the task-local override.** So a bare `create!(Tenant {...})` inside `run_as` inserts into the tenant DB (`src/tenancy.rs:130-141` uses exactly this form). Model writes use the connection the model was read from (the `__Connection` hidden field). This is the mechanism behind R-H2.
- **`add_connection` replaces an existing entry** (old handles keep old pools; pools close once unused). `remove_connection` unregisters; existing handles/transactions keep working. The `registered` check-then-add in `register_connection` (`src/tenancy.rs:153-172`) is therefore benign — see A-L2.
- **`request.host()` is the host without port, from X-Forwarded-Host (first value, if valid) else Host header else URI authority; NOT lowercased, trailing dot NOT stripped** (`host_of`, `laravel-rust-http-0.1.4/src/http/middleware/hosts.rs:105`). The framework has trusted-proxy handling (`proxies.rs`) — the kernel trusts X-Forwarded-* only from configured proxies and strips them from other requests, applied before middleware runs — so a spoofed X-Forwarded-Host from an untrusted client does not reach the middleware. This bounds A-M3/A-M4 to the Host header itself.
- **`request.header()` is a case-insensitive name lookup, first value, None when the value is not visible ASCII.** The header strategy therefore takes whatever the client sends, verbatim (A-M5).
- **Queue dispatch captures `context.values()` into the Payload** (`dispatch.rs:129`, `payload.rs:96-97,179`) and the job runs `in_context` — so the tenant id DOES propagate into jobs. But nothing switches the DB connection for the job; model queries in a job run on the worker's default (central) unless the job calls `run_as` itself. This is the mechanism behind A-M7.
- **`refresh_database()` wraps every connection in a never-committed transaction.** The framework docs (`laravel-rust-0.1.4/src/foundation/mod.rs:790-797`): "Each connection runs the test on one physical connection, inside a transaction that's never committed." That is why the URL attack at first *looked* like it failed: the acme writes were uncommitted on the tenant connection, invisible to a second connection to the same file, and the file stayed 0 bytes with a `-journal` file present. The attack was proven by re-running it under an app factory without `refresh_database()` (see R-H3). It is a test-harness artifact, not crate safety — and it means the crate's own `run_as_isolates_tenant_databases` test can never observe cross-connection behaviour either.

## Dependency audit

- `cargo tree -p rupirate-tenancy --depth 1`: direct deps are `laravel-rust` 0.1.4, `serde` 1.0.229, `tokio` 1.54.1, `tracing` 0.1.44. No advisory hits any of them. A fresh `cargo audit` ran against the workspace: 3 vulnerabilities (calamine 0.38 RUSTSEC-2026-0628, lopdf 0.35 RUSTSEC-2026-0187, rsa 0.9.10 RUSTSEC-2023-0071) — **none is in this crate's tree** (checked with `cargo tree -p rupirate-tenancy --all-features`). The yank-check errors in its output are registry timeouts, not findings.

---

## Step A — Audit findings

### High

**A-H1 — "Central" lookups resolve through `default_connection_name()`, which is the tenant connection inside `run_as`.**
`src/tenancy.rs:100-128` (`find`, `find_by_domain`, `all`) all do `let central = db::manager().default_connection_name();` and then `.connection(central)`. The doc comments say "on the central connection" — but `default_connection_name()` returns the task-local `using_connection` override when one is set (verified in the framework source, see above), and `run_as` (`src/tenancy.rs:184-194`) wraps the future in exactly that override. So inside `run_as`, every "central" lookup queries the tenant's database. Two failure modes, both proven live (R-H1): if the tenant DB has no `tenants` table the lookup errors ("no such table: tenants"); if it does — and it will, because `tenants:migrate` runs the app's migrations, including the `tenants`-table migration, on tenant databases (`src/commands.rs:192-201`) — `current()` returns a record from the tenant DB, i.e. a tenant-controlled row presented as the central record. The README's claim ("Central lookups always query the default connection explicitly, so they work even inside `run_as`", `README.md:106-108`) is false. The fix is to resolve the real central connection name once — at provider boot, before any `using_connection` — and store it, instead of asking the manager per call. Rated High: it is the crate's core invariant (central vs tenant) inverted in the one context where it matters, and the confusion variant returns attacker-influenced data as a trusted central record.

**A-H2 — `Tenancy::create` validates nothing and writes on the ambient default connection.**
`src/tenancy.rs:130-141`: a bare `create!(Tenant { id, domain, database })` with no `.connection(central)` and no validation of any argument. Proven live (R-H2, R-M4): inside `run_as` the row lands in the tenant's database (central `find("beta")` is then `None`); outside `run_as`, id `..`, empty id, id `a/b`, and database `"not-a-url"` are all stored without complaint. The unvalidated id is what makes the storage escape (A-M1) reachable, and the unvalidated database value is what makes the URL attack (A-H3) reachable. The CLI's `validate_database_url` (`src/commands.rs:67-...`) validates shape only (a scheme and something after it) and is not called by the service method at all, so any other caller bypasses even that. Rated High: silent misplacement of the central registry's rows plus zero input validation on the three fields that define isolation.

**A-H3 — A tenant's `database` URL is used verbatim, with no check that it names that tenant's own database.**
`src/tenancy.rs:71-83` (`database_url`): if the stored value contains `://` it is returned as-is; `register_connection` (`src/tenancy.rs:153-172`) hands it straight to `ConnectionConfig::new(url)`. There is no allow-list of schemes, no confinement to a tenant-data directory, no check against other tenants' URLs, and no derivation of the database name from the tenant id. Upstream stancl/tenancy derives the database name (`prefix + uuid + suffix`) from the tenant; this crate takes an arbitrary URL from whoever creates the tenant. Proven live (R-H3): a tenant whose `database` is another tenant's SQLite file reads that tenant's rows through `run_as`. Rated High: full cross-tenant read/write through a one-line tenant record, with no guardrail anywhere in the path. (Blast radius is bounded by who can create tenants — an admin operation, not a tenant self-service — which is why this is High and not Critical.)

### Medium

**A-M1 — Storage paths escape through a `..` tenant id.**
`src/storage.rs:79-93` (`scoped_path`): the tenant id is sanitized only by replacing `/` and `\` with `_` (`storage.rs:81`). The id `..` contains neither, so `scoped_path("tenants", "..", "x.pdf")` is `"tenants/../x.pdf"` — outside the tenant's directory. The doc comment on `scoped_path` (`storage.rs:75-78`) claims "a crafted path or id can never escape to another tenant's directory (or the central one)" — false for the id. The path half is sound (`..` components are dropped, only `Component::Normal` segments are kept). `delete_tenant_directory` (`storage.rs:64-72`) uses the same sanitization, so `delete_tenant_directory("..")` would delete `tenants/..` — the disk root (code-read, not destructively proven; see R-M1). Proven live (R-M1). Rated Medium: it needs a tenant id of `..`, which needs tenant-creation privilege (A-H2 lets any id through), but the escape is then total for that disk.

**A-M2 — Cache keys collide on `:`, and central code can read any tenant's cached values by crafting a key.**
`src/cache.rs:30-35` (`TenantCache::key`): `format!("tenant:{id}:{key}")` with no escaping of `:` in either the id or the key. Tenant `a:b` with key `c` and tenant `a` with key `b:c` both store under `tenant:a:b:c` — proven live (R-M2). Worse, central code (no tenant current) uses the key unchanged (`cache.rs:33`), so any central caller can read a tenant's value with the crafted key `tenant:<id>:<key>` — proven live (R-M3). The module doc (`src/cache.rs:1-9`) claims "Two tenants can therefore share one cache store without ever reading each other's values" — false on both counts. Rated Medium: it needs crafted tenant ids or keys (tenant-creation privilege for the ids), but the central read needs no privilege at all beyond calling the cache with a chosen key.

**A-M3 — Subdomain identification takes the first label of ANY host, never checks the rest.**
`src/middleware.rs:59-65`: `host.split('.').next()` is the tenant id, with no check of the remaining labels and no base-domain setting. Proven live (R-M5): `acme.evil.com` and `acme.localhost` both identify as tenant `acme`. Upstream stancl/tenancy has `central_domains` / `exempt_domains` for exactly this; this crate's config (`src/config.rs`) has no base-domain setting at all. Rated Medium: an attacker needs a host that resolves to the app (a subdomain of the app's domain, or any host if the app serves arbitrary hosts), but once they have it, any tenant is claimable from any domain.

**A-M4 — Domain matching is case-sensitive and trailing-dot-sensitive, and a miss fails open to central.**
`src/middleware.rs:66` (`find_by_domain(&request.host())`) does an exact-match query against the stored domain, and `request.host()` is not lowercased and the trailing dot is not stripped (verified in the framework source). Proven live (R-M6): `ACME.EXAMPLE.COM` and `acme.example.com.` both miss and run as central requests. The middleware's no-match arm (`src/middleware.rs:44`) runs the request on as central with no warning, so a tenant request that merely differs in case silently gets central treatment — and central routes may serve data the tenant request should never have reached. Rated Medium: the fail-open shape is the risk; the trigger is a case or trailing-dot difference, which clients and DNS produce routinely.

**A-M5 — Header identification is unauthenticated by design, and nothing says so.**
`src/middleware.rs:50-57`: the configured header (default `X-Tenant`, `src/config.rs:15-17`) holds the tenant id, looked up with no authentication, no signature, no allow-list. Anyone who can set a header can claim any tenant; the crate's own test (`tests/package.rs:middleware_identifies_tenant_by_header`) proves it. The middleware docs (`src/middleware.rs:9-21`) and README describe the strategy without ever saying identification is not authentication, or that the header strategy must sit behind an authenticating proxy. (The header strategy is the only one that 404s on an unknown tenant; domain/subdomain fail open to central — see A-M4.) Rated Medium: it is the documented strategy, and enabling it is an explicit choice — but the choice is presented as equivalent to domain identification, and nothing warns that it trusts the client completely.

**A-M6 — `tenants:create` prints the unredacted database URL, including an embedded password.**
`src/commands.rs:142-145`: the success message is `format!("Tenant `{}` created ({} → {}).", tenant.id, tenant.domain, tenant.database)` — the raw stored URL. `tenants:list` redacts the same value (`src/commands.rs:21`, `redact_database_url` at `:33-...`), so the crate already knows the URL is sensitive — `create` just does not use it. Proven live (R-M7): the password (`hunter2` in the test) is printed to stderr, where it lands in terminal scrollback, CI logs, and any log aggregator. Rated Medium: it needs a password-bearing URL and someone creating tenants, but the leak goes to the least-controlled channel (logs) and the fix is one function call.

**A-M7 — Queue scoping is a name only; nothing switches the database for the job.**
`src/tenancy.rs:85-88` (`queue_name`) prefixes the queue name (`tenant-acme`), and the README ("How it works") says "queue scoping is by queue name, and the framework already propagates context values into dispatched jobs". The context propagation half is true (verified in the framework source: dispatch captures `context.values()` into the Payload and the job runs `in_context`). The missing half is that nothing switches the DB connection for the job: a job dispatched as tenant acme that queries models runs on the worker's default connection (central), unless the job itself calls `run_as`. So a tenant's background job reads/writes central data by default, and a job that does call `run_as` must re-resolve the tenant from the propagated id — the crate provides no helper for that. Rated Medium: every queued job is affected, and the README's wording implies the scoping is complete.

**A-M8 — The baseline is RED: the crate's own tests contradict each other on `..` semantics.**
`cargo test -p rupirate-tenancy`: 6 passed, 1 failed — `storage_paths_are_scoped_per_tenant` (`tests/package.rs:255-280`) expects CLAMPED-RESOLVE semantics (`"../../outside.txt"` → `"tenants/acme/outside.txt"`, `"invoices/../../../outside.txt"` → `"tenants/acme/outside.txt"`). The unit tests in `src/storage.rs:98-118` assert DROP semantics (`"a/../../b.pdf"` → `"tenants/acme/a/b.pdf"`), and the code (`src/storage.rs:79-93`) implements DROP — it keeps only `Component::Normal` segments. Both cannot be right; the doc comment (`storage.rs:75-78`) says "`..` components in the path are dropped", siding with the unit tests. The `..` semantics of the storage layer are therefore undefined in the crate, and the shipped suite fails. Rated Medium: a red baseline means the crate cannot be verified as-is, and the semantic question (drop vs clamp) is a security decision — DROP keeps `invoices/outside.txt` under the tenant, CLAMPED-RESOLVE collapses to the tenant root — that the user has to make.

### Low

**A-L1 — `TENANCY_CACHE_PREFIX` is dead config.**
`src/config.rs:33-34` declares it (`#[env("TENANCY_CACHE_PREFIX", default = "tenant")]`), the README documents it in the config table, and nothing reads it: `TenantCache::key` hardcodes `"tenant:"` (`src/cache.rs:31`), and `Tenancy::cache()` (`src/tenancy.rs:90-92`) returns `TenantCache::new()` without passing the configured prefix. Proven live (R-L1): setting the env var changes nothing. Low (misleading config, not a vulnerability — but it is the reason the cache prefix cannot be changed to de-collide keys, which is the cheap mitigation for A-M2).

**A-L2 — `register_connection` is check-then-add under separate locks (TOCTOU).**
`src/tenancy.rs:153-172`: the `registered` read lock is released before `add_connection`, and the write lock is taken after. Two concurrent first-uses of the same tenant both pass the check and both call `add_connection`. Benign — `add_connection` replaces the entry, so the worst case is a duplicate registration and a discarded pool — but the `registered` set and the manager can disagree, and the comment ("a tenant's connection is registered exactly once per process") is not quite what the code guarantees. Low.

**A-L3 — The only `unwrap`/`expect` in production code is `exe_path()`'s `.expect()`.**
`src/commands.rs:269`: `std::env::current_exe().expect("the application binary has a path")`, called by `tenants:migrate` (`src/commands.rs:244`) to re-invoke the app binary. If the binary has no path (an unusual but possible execution environment), the migrate command panics instead of erroring. Low (one panic site, in a CLI command, not a request path).

**A-L4 — Raw `tokio::spawn` inside `run_as` loses the whole app context and panics.**
Context is task-local (verified in the framework source), so a raw `tokio::spawn` inside `run_as` runs without it — `db::manager()` panics there. Proven live (R-L2); the control (`laravel::task::spawn`) inherits correctly. This is framework behaviour, not a crate bug, but the crate never says so: nothing in the docs or in `run_as`'s doc comment warns that spawned work must use the framework's spawner. Low (docs gap; the failure mode is a loud panic, not silent misrouting).

**A-L5 — No audit logging for tenant lifecycle changes.**
Grep for `log::` / `tracing::` / `println!` / `eprintln!` across `src/` returns only two `tracing::warn!` calls at boot (`src/provider.rs:52,59`, for unresolvable `Tenancy` / skipped tenants). `create`, `delete`, `forget`, and every tenant switch are invisible. A tenant created, deleted, or pointed at a new database leaves no trace. Low (tenant lifecycle changes are infrequent admin actions, and there are no tenant-scoped secrets to leak in logs — but the same class as sanctum A-M1 / permission A-M3, and the fix is the same `log` facade).

**A-L6 — README staleness and false claims.**
`README.md:15-22`: the install block uses `{ path = "../rupirate/rupirate-tenancy" }` — the `/rupirate/` segment the user has twice corrected out of other crates' docs (the form is `../rupirate-tenancy`) — says "Not on crates.io yet", and mentions the testbed ("the testbed, a sibling of the `rupirate/` checkout, uses exactly this form"), which the user has said to remove from crate docs. Beyond staleness, two claims are false (see A-H1, A-M2): "Central lookups always query the default connection explicitly, so they work even inside `run_as`" (`README.md:106-108`) and "Cache keys, storage paths, and queue names scope to the tenant, so tenants never read each other's data" (`README.md:9-12`). Low (docs — but the false claims are the ones an adopter would rely on).

**A-L7 — Not standalone-publishable: version, edition, and license are workspace-inherited.**
`Cargo.toml`: `version.workspace = true`, `edition.workspace = true`, `license.workspace = true`, no `include` list. The crate cannot be published as-is; it needs the same explicit version/edition/license + include-list fix passport, sanctum, cashier, socialite, and permission got. Version is 0.1.0. Low (packaging).

**A-L8 — `cargo fmt --check` fails (formatting drift).**
`cargo fmt -p rupirate-tenancy --check` reports diffs in `src/commands.rs` (e.g. the `authority_end` chain at `:36-...`, which the formatter would collapse to one line). The crate was presumably formatted under a different rustfmt version or edited after formatting. Low (cosmetic, but the other five hardened crates are fmt-clean, and a dirty `fmt --check` hides real diffs).

### Step A — verified good (not findings)

- The tenant id travels in the request context, never in a singleton field (`src/tenancy.rs:1-13` says so explicitly, and `Tenancy` holds only config + the `registered` set). Context is task-local, so it does not leak across requests (verified in the framework source).
- `initialize` registers the connection once per process and pools connect lazily (`src/tenancy.rs:143-172`); `forget` removes the connection and clears the context (`src/tenancy.rs:196-206`).
- Storage *paths* are sound against `..`: `scoped_path` drops every non-`Normal` component, so `../../outside.txt` cannot escape through the path itself — only the tenant *id* escapes (A-M1). The leading-slash case is handled (`"/leading/slash.txt"` → `"tenants/acme/leading/slash.txt"`), covered by the integration test.
- The domain and subdomain strategies fail closed for unknown tenants in one respect: the `header` strategy 404s on an unknown tenant (`src/middleware.rs:50-57`), and an unknown subdomain/domain simply does not initialize a tenant — the failure is the fail-open to central (A-M4), not a misidentification.
- `tenants:delete` confirms before deleting and leaves the database alone (documented, `src/commands.rs:154-190`); `tenants:migrate` supports `--tenant` and `--dry-run` (`src/commands.rs:202-...`).
- `tenants:list` redacts database URLs (`src/commands.rs:21,33-...`); `validate_database_url` rejects a bare `sqlite:` and requires `?mode=rwc` (or a pre-existing file) for file URLs (`src/commands.rs:67-...`, unit tests at `:282-...`).
- The migration creates exactly the table the code relies on (`database/migrations/2026_12_02_000000_create_tenants_table.rs`: `id` string PK, `domain` unique, `database` string, timestamps).
- No `unsafe` blocks. No `unwrap()`/`expect()` in production code except `exe_path()` (A-L3). No `TODO`/`FIXME`/`todo!`/`unimplemented!`. Clippy clean; the red-team suite is green (see Step A2).

---

## Step A2 — Red-team pass

### Threat model

**Assets:** every tenant's database (the whole point of the crate); the central `tenants` table (who exists, where their data lives); the cache (what checks return right now); storage files; queued jobs.

**Entry points:** the `Tenancy` service methods (called from app handlers, CLI commands, and jobs); the `IdentifyTenant` middleware (domain / subdomain / header); the `tenants` table rows themselves (out-of-band writes, another instance, raw SQL); the environment (`TENANCY_IDENTIFICATION`, `TENANCY_HEADER`, `TENANCY_CACHE_PREFIX`, `TENANCY_DATABASE_URL_TEMPLATE`).

**Trust boundaries:** (1) central code ↔ tenant code (the central registry is trusted; tenant databases are not); (2) one tenant ↔ another tenant (no tenant may read another's data); (3) the app's tenant-creation privilege ↔ everyone else (whoever can create a tenant chooses its id, domain, and database URL); (4) the client ↔ the middleware (the client supplies the host and headers the middleware trusts); (5) the request task ↔ spawned tasks (context does not cross a raw `tokio::spawn`).

**Likeliest attack paths, ranked:**
1. Central lookups resolving to the tenant DB inside `run_as` — R-H1.
2. A tenant's database URL pointed at another tenant's file — R-H3.
3. Tenant creation inside `run_as` landing in the tenant DB — R-H2.
4. Storage escape through a `..` tenant id — R-M1.
5. Cache collision / crafted-key reads — R-M2, R-M3.
6. Identification confusion (subdomain any-host, domain fail-open, header spoof) — R-M5, R-M6, A-M5.
7. Credential leak in CLI output — R-M7.

All attacks ran only against local code and local test data (SQLite in-memory or temp files under `$TMPDIR`). The tests are kept in `tests/redteam.rs` as regression tests: each asserts the VULNERABLE behaviour (the attack succeeds), so they must be inverted when the fixes land. The file header says so.

### High

**R-H1 — Central lookups fail, or return tenant-DB rows, inside `run_as`.**
- *Where:* `src/tenancy.rs:100-128` (`find`, `find_by_domain`, `all`, and `current` which calls `find`).
- *What I did:* two tests. `r_central_lookups_fail_inside_run_as` creates tenant acme (file DB), enters `run_as(acme)`, and calls `tenancy.find("acme")` — it errors with "no such table: tenants" on the tenant connection. `r_current_inside_run_as_reads_tenant_db_table` pre-creates a `tenants` table in acme's DB holding a row whose `database` is `sqlite:///attacker.db?mode=rwc` — a URL central never wrote — and `tenancy.current()` inside `run_as` returns that row. The central lookup returned attacker-controlled data as the current tenant.
- *Why High, not Critical:* it needs code already running inside `run_as` (an app handler, job, or command working as a tenant) — it is not reachable by an unauthenticated remote request on its own. But it inverts the crate's core invariant, and the confusion variant hands an attacker-controlled row to any code that trusts `current()`.

**R-H2 — `Tenancy::create` inside `run_as` inserts into the tenant DB.**
- *Where:* `src/tenancy.rs:130-141` (bare `create!(Tenant {...})`).
- *What I did:* `r_create_inside_run_as_writes_to_tenant_db` creates acme, enters `run_as(acme)`, and calls `tenancy.create("beta", ...)`. The first attempt errored with "no such table: tenants (Connection: tenant_acme...)" — itself proof it targeted the tenant connection. With the table pre-created in the tenant DB, the row lands there and central `find("beta")` is `None`. A tenant created inside a tenant context silently vanishes from the central registry.
- *Why High:* the central registry is the source of truth for every tenant; a row that lands in a tenant DB is invisible to `all()` / `find()` / `register_all()` and can only be found by opening that tenant's database directly.

**R-H3 — A tenant's database URL pointed at another tenant's file reads that tenant's data.**
- *Where:* `src/tenancy.rs:71-83` (`database_url` returns the stored URL verbatim) + `register_connection` (`src/tenancy.rs:153-172`).
- *What I did:* `r_tenant_database_url_can_point_at_another_tenants_db` creates acme with its own file, writes a note ("acme secret") as acme, then creates "evil" whose `database` is acme's file URL, and reads as evil: it returns `["acme secret"]`. The evil tenant's connection is acme's database.
- *The debugging note (worth recording):* this test at first FAILED with "no such table: notes (Connection: tenant_evil-url)", and the acme file stayed 0 bytes with a `-journal` file present. That was not the crate holding — it was the test harness: `refresh_database()` wraps *every* connection in a never-committed transaction (framework docs, see "Framework facts verified"), so the acme writes were uncommitted and invisible to the second connection. Re-running the same test under an app factory without `refresh_database()` (a `create_committed` factory in `tests/redteam.rs`, with the central `tenants` table created by hand) commits the writes to the file (12,288 bytes) and the attack succeeds. The harness also means the crate's own `run_as_isolates_tenant_databases` test can never observe cross-connection behaviour.
- *Why High:* full cross-tenant read/write through a one-line tenant record, with no validation anywhere in the path. Bounded by tenant-creation privilege (an admin operation), which is why it is High and not Critical.

### Medium

**R-M1 — A `..` tenant id escapes storage out of the tenant's directory.**
- *Where:* `src/storage.rs:79-93` (`scoped_path`).
- *What I did:* `r_dotdot_tenant_id_escapes_storage` — `scoped_path("tenants", "..", "x.pdf")` produces `"tenants/../x.pdf"`. The path half is sound (`..` components in the *path* are dropped); only the *id* escapes. `delete_tenant_directory("..")` (`storage.rs:64-72`) uses the same sanitization and would delete `tenants/..` — code-read, not destructively proven.

**R-M2 — Cache keys collide on `:`.**
- *Where:* `src/cache.rs:30-35`.
- *What I did:* `r_cache_colon_collision_across_tenants` — tenant `a:b` storing key `c` and tenant `a` storing key `b:c` both land under the stored key `tenant:a:b:c`; reading as either tenant returns the other's value.

**R-M3 — Central code reads a tenant's cached values with a crafted key.**
- *Where:* `src/cache.rs:30-35` (central requests use the key unchanged).
- *What I did:* `r_central_crafted_key_reads_tenant_cache` — a value stored as tenant acme under `dashboard` (stored key `tenant:acme:dashboard`) is readable from central code by requesting the key `tenant:acme:dashboard` directly.

**R-M4 — `Tenancy::create` accepts any id, domain, and database.**
- *Where:* `src/tenancy.rs:130-141`.
- *What I did:* `r_create_accepts_any_id_domain_and_database` — id `..`, empty id, id `a/b`, and database `"not-a-url"` are all stored without error. This is the root cause that makes R-M1 and R-H3 reachable; the CLI's `validate_database_url` is not called by the service method.

**R-M5 — Subdomain identification accepts any host.**
- *Where:* `src/middleware.rs:59-65`.
- *What I did:* `r_subdomain_matches_any_host` — requests with Host `acme.evil.com` and `acme.localhost` both identify as tenant acme. The first label is the tenant id; the rest of the host is never checked, and there is no base-domain setting.

**R-M6 — Domain matching fails open to central on case and trailing-dot differences.**
- *Where:* `src/middleware.rs:66` + `src/tenancy.rs:110-118`.
- *What I did:* `r_domain_case_and_trailing_dot_fall_through_to_central` — Host `ACME.EXAMPLE.COM` and `acme.example.com.` both miss the stored domain `acme.example.com` and run as central requests. The middleware's no-match arm runs the request on as central with no warning.

**R-M7 — `tenants:create` prints the database password.**
- *Where:* `src/commands.rs:142-145`.
- *What I did:* `r_create_command_prints_database_password` — creating a tenant with a password-bearing URL prints the unredacted URL (including the password) in the success message, to stderr. The test password used was the fake `hunter2`. `tenants:list` redacts the same value; `create` does not.

### Low

**R-L1 — The `TENANCY_CACHE_PREFIX` config is ignored.**
- *Where:* `src/config.rs:33-34`, `src/cache.rs:31`, `src/tenancy.rs:90-92`.
- *What I did:* `r_cache_prefix_config_is_ignored` — setting `TENANCY_CACHE_PREFIX` to a different value changes nothing; stored keys stay `tenant:<id>:<key>`. The configured prefix never reaches `TenantCache::key`.

**R-L2 — Raw `tokio::spawn` inside `run_as` loses the tenant connection and panics.**
- *Where:* framework task-local context (see "Framework facts verified"); the crate never warns about it.
- *What I did:* `r_raw_tokio_spawn_loses_tenant_connection` — a raw `tokio::spawn` inside `run_as` panics on `db::manager()` (no context in the spawned task). The control using `laravel::task::spawn` inherits the context and works. This is framework behaviour, not a crate bug — the finding is that the crate does not document it.

### Step A2 — checked and not vulnerable (no finding)

- **Cross-tenant reads through `run_as` itself:** the connection switching works — a second tenant's `run_as` on its *own* file sees only its own rows (the crate's own `run_as_isolates_tenant_databases` test, passing). The holes are in what the URL and the central lookups point at, not in the switching.
- **Storage path traversal:** `..` components in the *path* are dropped (`src/storage.rs:79-93` keeps only `Component::Normal` segments); only the tenant *id* escapes (R-M1). Leading slashes are handled.
- **X-Forwarded-Host spoofing:** the framework's trusted-proxy handling strips X-Forwarded-* from untrusted clients before middleware runs (verified in the framework source), so a spoofed forwarded host does not reach `IdentifyTenant`. The Host header itself is still trusted (A-M3/A-M4).
- **Header spoofing of an *unknown* tenant:** the header strategy 404s on an unknown tenant (`src/middleware.rs:50-57`) — the spoof only works for a tenant id that exists (A-M5).
- **SQL injection through tenant ids/domains:** tenant lookups go through the query builder's bound parameters (`Tenant::query().filter(Tenant::id.eq(...))`); no string interpolation into SQL was found in the crate.
- **Connection-pool exhaustion:** `register_connection` is once-per-tenant per process (`src/tenancy.rs:153-172`), pools connect lazily, and `add_connection` replaces rather than duplicates. No exhaustion path was found; the `registered` set is the only per-tenant state, and it is bounded by the tenant count.
- **Context leaking across requests:** context is `tokio::task_local!` (verified in the framework source) — per-task, not shared. No leak was found; the risk is the opposite (context *lost* across a raw spawn, R-L2).
- **Privilege escalation by calling `give_role`-style methods:** there is no authorization on the service itself — any code that can resolve `Tenancy` can create tenants, delete tenants, or call `run_as` for any tenant. That is the crate's design (it is a library, not a gate); the app must restrict which handlers and commands call it. Not a crate vulnerability, but worth stating: the crate cannot stop a handler that calls `tenancy.create("evil", ..., "sqlite:///other-tenant.db")`.

---

## Gaps vs upstream stancl/tenancy

Checked against stancl/tenancy (v4 / Tenancy for Laravel) feature set, from its docs and README. Do not fix — list only.

| Upstream feature | This crate | Gap? |
|---|---|---|
| Tenant identification by domain, subdomain, path, header | Domain, subdomain, header only | **Yes — no path identification** |
| `central_domains` / `exempt_domains` (hosts that never resolve to a tenant) | None — any host's first label is a tenant id under subdomain, and any miss runs as central | **Yes** (see A-M3, A-M4) |
| Multiple domains per tenant (separate `domains` table) | One `domain` column per tenant | **Yes** |
| Database name derived from the tenant (`prefix + uuid + suffix`) | Arbitrary URL stored verbatim | **Yes** (see A-H3) |
| Tenant creation creates the database and runs migrations | `tenants:create` only writes the row; `tenants:migrate` is a separate manual step | **Yes (partial)** |
| Per-tenant migrations, rollback, seeders (`tenants:migrate`, `tenants:rollback`, `tenants:seed`) | `tenants:migrate` only; no `tenants:rollback`, no `tenants:seed` | **Yes** |
| Tenant lifecycle events (created, deleted, migrated) | None | **Yes** |
| Tenant storage (per-tenant key-value store) | None — only cache/storage/queue scoping | **Yes** |
| Cache tagging per tenant (flush one tenant's keys) | Key prefix only; README admits "there is no single call that flushes one tenant's keys" | **Yes (documented)** |
| Redis connection prefixing per tenant | None | **Yes** |
| Session scoping per tenant | None | **Yes** |
| Filesystem suffixing per tenant | Directory prefixing only (equivalent for the local disk) | No (equivalent) |
| UUID id generator | No id generation at all — the caller supplies the id | **Yes** |
| Tenant-aware routes (`routes/tenant.php`, loaded only for tenant requests) | No routing support; the app attaches middleware itself | **Yes** |
| Exception when a tenant cannot be identified (fail closed) | Fail open to central for domain/subdomain (header 404s) | **Yes** (see A-M4) |
| Automatic tenancy bootstrapping (DB/cache/filesystem/queue switched without code changes) | `run_as` / middleware switch the DB; cache/storage/queue need explicit scoped wrappers | **Yes (partial)** |

---

## Proposed fixes (ranked by value vs effort)

Proposals only — none implemented.

| # | Fix | Value | Effort | Notes |
|---|---|---|---|---|
| 1 | Store the real central connection name at provider boot and use it in `find` / `find_by_domain` / `all` / `current` / `create` (A-H1, A-H2, R-H1, R-H2) | Highest — the core invariant is inverted | Low (capture `default_connection_name()` in the provider before any `using_connection`, pass it into `Tenancy`, or resolve central via a stored name) | Must also decide whether `create` should refuse to run inside `run_as` or just always target central. |
| 2 | Validate the tenant `database` URL: confine it to an allowed scheme + directory, or derive it from the tenant id (template) instead of accepting an arbitrary URL (A-H3, R-H3) | Highest — full cross-tenant read/write | Low–Medium (design decision: allow-list vs derivation; upstream derives) | Needs the user's word: keep free-form URLs for Postgres/MySQL (where a URL is the only form) with an allow-list, or derive from the id like upstream. |
| 3 | Validate tenant ids at creation: reject empty, `..`, `/`, `\`, `:`, and overlong ids (A-H2, A-M1, A-M2, R-M4) | High — closes the storage escape and the cache collision at the root | Trivial (one validation function, called by `create` and the CLI) | Also decide the allowed charset (upstream uses UUIDs; a slug rule is the minimal change). |
| 4 | Decide the `..` semantics for storage paths and make both test files agree (A-M8) | High — the baseline is red | Trivial (pick DROP or CLAMPED-RESOLVE, fix the test that disagrees) | DROP is what the code and the doc comment say; CLAMPED-RESOLVE is what the integration test expects. |
| 5 | Sanitize the tenant id in `scoped_path` / `delete_tenant_directory` even for already-stored ids: reject `..` (and `.`) as an id segment, not just `/` and `\` (A-M1, R-M1) | High — defence in depth for ids created before validation | Trivial (treat `..`/`.` as `_` or error) | Needed even after fix 3, for tenants created before the validation existed. |
| 6 | Escape `:` (or use a length-prefixed / hashed key) in `TenantCache::key`, and namespace central keys so a crafted key cannot read tenant values (A-M2, R-M2, R-M3) | High — cache isolation | Low (e.g. `tenant:{id}:{key}` with `:` rejected in ids — see fix 3 — plus a distinct central prefix) | Fix 3 alone closes the collision (no `:` in ids); the central crafted-key read needs its own fix. |
| 7 | Wire `TENANCY_CACHE_PREFIX` through `Tenancy::cache()` into `TenantCache::key` (A-L1, R-L1) | Low–Medium | Trivial (pass the configured prefix) | |
| 8 | Subdomain: require the host to end with a configured base domain; domain: lowercase + strip trailing dot before matching; consider a `central_domains` setting (A-M3, A-M4, R-M5, R-M6) | Medium — identification correctness | Low (normalization + one config value) | Needs the user's word on whether unidentified requests should fail closed (upstream throws) or stay central. |
| 9 | Document that header identification is unauthenticated and must sit behind an authenticating proxy (A-M5) | Medium | Trivial (docs) | Or add an optional shared-secret check on the header. |
| 10 | Redact the database URL in `tenants:create`'s success message (A-M6, R-M7) | Medium — credential in logs | Trivial (use `redact_database_url`, as `tenants:list` already does) | |
| 11 | Queue: provide a job wrapper / helper that re-enters the tenant (`run_as`) from the propagated context id, and document that jobs do not switch databases by themselves (A-M7) | Medium | Low–Medium | The framework propagates the id; the crate needs the re-entry helper. |
| 12 | Audit logging for tenant create/delete/switch (A-L5) | Low | Low (`log` facade, like the other crates) | Never log the database URL unredacted. |
| 13 | Fix the README (A-L6): crates.io install first, path without `/rupirate/`, remove the testbed mention, correct the false central-lookup and "never read each other's data" claims | Low–Medium | Low | Same pattern as the other crates. |
| 14 | Standalone publishing (A-L7): explicit version/edition/license + include list, bump to 0.2.0 | Low–Medium — the crate cannot be published as-is | Low | Same fix as passport/sanctum/cashier/socialite/permission. |
| 15 | `cargo fmt` the crate (A-L8) | Low | Trivial (`cargo fmt`) | |
| 16 | Decide the `exe_path().expect()` panic (A-L3) and the `register_connection` TOCTOU (A-L2) | Low | Trivial | Return an error instead of panicking; hold the write lock across check-and-add. |
| 17 | Document the raw-spawn context loss (A-L4, R-L2) | Low | Trivial (docs) | Point at `laravel::task::spawn` in `run_as`'s docs. |

---

## Open questions

1. **Central connection (A-H1 / R-H1):** capture the central connection name at provider boot, or resolve it some other way (e.g. a dedicated `central_connection` config value)? And should `create` refuse to run inside `run_as`, or silently always target central?
2. **Database URL (A-H3 / R-H3):** keep free-form URLs (needed for Postgres/MySQL, where a URL is the only form) with an allow-list + directory confinement, or derive the database from the tenant id like upstream (prefix + id + suffix)? If free-form stays, who is allowed to set it — and should `tenants:create` require a flag for a URL outside the tenant-data directory?
3. **Tenant id charset (A-H2 / A-M1 / A-M2):** what is the allowed id format — UUIDs like upstream, slugs, or anything except empty / `..` / `/` / `\` / `:`? This also decides the cache-key and storage-path sanitization.
4. **`..` semantics (A-M8):** DROP (what the code and the doc comment say) or CLAMPED-RESOLVE (what the integration test expects)? The fix is one line in one test either way, but it is a security semantic — pick it deliberately.
5. **Identification fail-open vs fail-closed (A-M4):** should an unidentified request on a tenant route fail closed (upstream throws an exception), or keep running as central? The current behaviour serves central routes through the same middleware; a fail-closed option would need a separate central route set.
6. **Subdomain base domain (A-M3):** add a `TENANCY_BASE_DOMAIN` / `central_domains` setting, or keep first-label matching? If added, what happens to hosts that do not end with it — central, or 404?
7. **Queue re-entry (A-M7):** should the crate provide a job wrapper that calls `run_as` from the propagated tenant id, or is that the app's job? If the crate provides it, what does it do when the tenant no longer exists?
8. **Publishing (A-L7):** publish 0.2.0 on crates.io after the fix (which needs the standalone Cargo.toml fix first), or keep it unpublished for now? The README currently says "Not on crates.io yet" with the `/rupirate/` path — both need updating either way.
9. **Testbed verification:** should Step C exercise tenancy through the testbed? It currently only registers the provider — no routes or endpoints use it — so there is no end-to-end proof beyond the crate's own tests.

---

## Blocked / not run

- **No live Postgres or MySQL test was run.** All database proofs ran on SQLite (file and `:memory:`). Postgres is gone from this VM (no binary, no service, nothing on 5432); MySQL status unknown. The `default_connection_name()` mechanism is backend-agnostic (verified in the framework source), so R-H1/R-H2 should hold on Postgres/MySQL too — but the connection-pool behaviour (one physical connection per connection in the test harness) was not exercised there. Marked **unverified** for non-SQLite backends.
- **No live Redis test was run** (no Redis on this VM). The cache findings (R-M2, R-M3) were proven against the framework's default cache store in tests; a Redis-backed store uses the same key strings, so the collision should hold — **unverified** on Redis itself.
- **No live multi-instance run was run.** Cross-process staleness does not apply here the way it did for permission (there is no shared cache to go stale), but `register_all` at boot and the `registered` set are per-process, so two instances each register their own connections — no finding was drawn from that, and none was tested.
- **`delete_tenant_directory("..")` was not destructively proven** (A-M1 / R-M1): the `..` escape in `scoped_path` was proven live, and `delete_tenant_directory` uses the identical `safe_id` sanitization (`src/storage.rs:67` vs `:81`), but actually deleting a directory outside the prefix was not run — it would delete real files. Marked **unverified** as a destructive proof; the code-read is unambiguous.
- **The upstream stancl/tenancy comparison was made from its docs/README, not from a line-by-line read of the upstream source.** The gap table is therefore a feature comparison, not a verified behavioural one; the one upstream behaviour cited precisely (database naming as prefix + uuid + suffix, `central_domains`, `tenants:rollback`/`tenants:seed`, the identification exception) comes from the upstream README/docs.
- **One live proof ran as a temporary file and was deleted afterwards:** the debug tests in `tests/debug_url.rs` (proving the `refresh_database()` transaction was hiding the URL attack, and that raw sqlx sees no tables in the file while the framework connection sees the row). The file was deleted; the final proof lives in `tests/redteam.rs` (`r_tenant_database_url_can_point_at_another_tenants_db`, using the `create_committed` factory).
- **The red-team tests are KEPT, not deleted:** `tests/redteam.rs` (13 tests, all passing) asserts the vulnerable behaviour, so each test is a regression test that will fail loudly when the behaviour changes. When the fixes land, they must be inverted (assert the attack now fails) or deleted. See the file header.
- Nothing else blocked the audit: all crate files, the framework's database/context/HTTP layers, and the testbed's tenancy wiring (provider registered, nothing else — no routes or endpoints exercise tenancy) were read; the full test suite plus clippy and fmt were run (see header).
