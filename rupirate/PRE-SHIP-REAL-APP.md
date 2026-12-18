# Pre-ship real-app smoke test (checklist item 5, impersonate excluded)

Date: 2026-12-17. Nothing published, nothing pushed, nothing committed.

## Verdict

**PASS.** One small real Laravel Rust app consuming the facade the way a
user would boots, migrates on Postgres, and serves all four flows
end-to-end over HTTP against the booted server: fortify login/auth,
permission Roles/Permissions with allow and deny, tenancy domain
identification with per-tenant Postgres isolation, and passkeys
registration + passwordless login ceremonies (software authenticator;
browser/platform authenticator remains unproven, see below).

45/45 assertions passed, twice in a row from fresh databases
(`SMOKE OK`, exit 0 both runs).

One package bug was found and fixed at the root
(`rupirate-permission` `ModelId: From<u64>`, below). No other package
changes were needed. No blockers in areas owned by other tracks were
hit; permission migrations ran clean on Postgres in this app
(including `2026_12_05_000001_add_model_uuid`), corroborating the
Postgres track's work.

## App

- Location: `~/workspace/rupirate-pre-ship-app/`
- Why not the testbed: `~/workspace/rupirate-testbed/` is the old
  38-package QA app (SQLite default, Inertia frontend, 100k-post seed,
  path deps on individual crates). The brief asked for one small app
  consuming the facade as a user would, so it was scaffolded fresh
  with the official CLI and kept minimal.
- Scaffold: `laravel new rupirate-pre-ship-app --rust` (Laravel CLI
  0.4.0). The scaffold defaults to `laravel-rust 0.4` +
  `database-postgres`; the app pins `laravel-rust = { version = "0.3",
  features = ["database-postgres"] }` because every rupirate package
  targets 0.3 — leaving 0.4 would load a second, incompatible copy of
  the framework next to the packages' 0.3. (Pre-ship note: a user
  scaffolding today gets 0.4 by default and must pin 0.3 to use
  rupirate; that is a framework-version fact, not a package bug.)
- Facade consumption (pre-publish path dependency, as the brief
  allows; after publishing this becomes
  `rupirate = { version = "0.4", features = [...] }`):

  ```toml
  rupirate = { path = "../rupirate/rupirate", features = ["fortify", "permission", "tenancy", "passkeys"] }
  ```

- Providers registered in `src/app.rs` exactly as each README shows:
  `FortifyServiceProvider`, `PermissionServiceProvider`,
  `TenancyServiceProvider`, `PasskeysServiceProvider`, plus the
  scaffold session guard `auth.session::<model::Users<User>>()`.
- App-owned pieces, per the packages' headless design: JSON handlers
  in `src/http/handlers/smoke.rs`, routes in `src/routes/web.rs`
  (web group: real sessions + CSRF), a `passkey_user_handle` column
  and a `passkey_credentials` table (unique `credential_id`,
  `StoredCredential` JSON) in
  `database/migrations/2026_12_17_000000_..._table.rs`.
- Repeatable run: `smoke/run.sh` (Postgres + fresh DBs + `.env` +
  build + migrate + boot + assertions + teardown) driving
  `smoke/smoke.mjs` (Node, cookie jar, CSRF `X-XSRF-TOKEN` header,
  per-request `Host` for tenant domains). Every step prints
  `PASS <step> -> <status>` and asserts body fields; exit is non-zero
  on any failure.

## Postgres setup

PostgreSQL 16.16, throwaway and local only, reusing the
`.liveproof` method (apt postgresql-16) adapted to this VM: no system
install exists and apt lists are empty, so the cached
`postgresql-16_16.16` / `postgresql-client-16` / `libpq5` .debs were
extracted (`dpkg-deb -x`) to `~/workspace/.pg16` and copied to
`/var/tmp/pg16` (the server runs as `nobody` when invoked as root,
and `nobody` cannot traverse the workspace mount; the workspace mount
also refuses `chown`, so the data dir is
`/var/tmp/rupirate-preship-pgdata`).

`smoke/run.sh` per run: `initdb` if needed, start on
`127.0.0.1:15433`, drop/recreate `preship_central`, `preship_acme`,
`preship_beta` owned by a `preship_app` role with a per-run random
password, write `.env` (gitignored; credentials exist only there and
in the PG data dir — none in committed files or this report), build,
migrate, boot on `127.0.0.1:18099`, run assertions, stop server and
Postgres. Tenancy gets
`TENANCY_DATABASE_URL_TEMPLATE=postgres://.../preship_{tenant}` so
tenant rows store only the tenant id, never credentials.
`PASSKEYS_RP_ID=localhost`, `PASSKEYS_ORIGINS=http://localhost:18099`.

Boot/migrate commands (what the script runs):

```bash
export PATH="$HOME/.cargo/bin:$HOME/.laravel/bin:$PATH"
export TMPDIR=/home/hatch/workspace/.tmpdir
cd ~/workspace/rupirate-pre-ship-app
CARGO_PROFILE_DEV_DEBUG=0 cargo build -j 2 --offline
./target/debug/rupirate-pre-ship-app migrate --force   # 10 migrations
./target/debug/rupirate-pre-ship-app                   # serves :18099
node smoke/smoke.mjs
```

Migrations that ran on Postgres, in order: scaffold users/sessions/
cache/jobs, tenancy `create_tenants_table`, permission
`create_permission_tables`, permission `add_model_uuid`, permission
`add_team_id`, tenancy `create_tenant_domains_table`, app passkeys
migration. (One boot warning before first migrate — tenancy cannot
pre-register tenant connections because `tenants` does not exist yet;
it says tenants register lazily, and they do. Expected, documented
behavior.)

## Flow evidence (captured statuses, both runs identical)

### Login/auth (rupirate-fortify + framework session guard)

- `GET /up -> 200`, `GET / -> 200`, `GET /me` as guest `-> 401`
- `POST /register` weak password `-> 422`; register Ada `-> 200`
  (session logged in, `GET /me -> 200`); duplicate email `-> 422`
  (generic refusal, does not confirm the email is taken)
- `POST /logout -> 200`; `GET /me -> 401`
- `POST /login` wrong password `-> 422`; unknown user `-> 422`
  (same generic refusal); correct password `-> 200`; `GET /me -> 200`

Registration/login go through fortify's `registration().register()`
and `authentication().attempt()` (throttle + generic refusal +
events), storage closure creating the scaffold `User` model.

### Permissions (rupirate-permission, Roles + Permissions classes)

- `POST /permissions {name: "edit posts"} -> 200`
  (`Permissions::create`)
- `POST /roles {name: "editor"} -> 200` (`Roles::create`)
- `POST /roles/editor/permissions -> 200`
  (`Roles::assign_permission`)
- `GET /editor-only` before the role is given `-> 403`
  (`RequirePermission::<User>` middleware, deny)
- `POST /me/roles {name: "editor"} -> 200` (`Roles::give`)
- `GET /me/can/edit%20posts -> 200 {can: true, roles: ["editor"]}`
  (`Permissions::can` + `Roles::of_model`)
- `GET /me/can/publish%20posts -> 200 {can: false}` (deny check)
- `GET /editor-only -> 200` (middleware allow);
  `GET /publisher-only -> 403` (`RequireRole::<User>` deny)

### Tenancy (rupirate-tenancy, domain identification)

`TENANCY_IDENTIFICATION=domain`; tenant routes are in
`tenant_group` (IdentifyTenant + RequireTenant, fail closed).
Header identification was deliberately not used: the package docs
warn it is unauthenticated.

- `POST /tenants {acme, acme.smoke.local} -> 200`;
  `{beta, beta.smoke.local} -> 200` (`Tenants::create`, stored
  database value = tenant id, URL from the env template)
- `POST /tenant/note` Host `acme.smoke.local` `-> 200`
  (note written via `TenantStore` into `preship_acme`)
- `GET /tenant/note` as acme `-> 200 "acme-secret"`;
  as beta `-> 200 {tenant: "beta", note: null}` (isolation)
- `POST /tenant/note` as beta `-> 200`; acme still reads
  `"acme-secret"` (isolation both ways, separate Postgres databases)
- `GET /tenant/note` Host `unknown.smoke.local -> 404` and central
  host `-> 404` (fail closed, never runs as central)

### Passkeys (rupirate-passkeys)

Registration while signed in, then passwordless login, over HTTP
with real session-bound single-use challenges:

- `POST /passkeys/register/options -> 200` (challenge, `rp.id =
  localhost`, `attestation = "none"`)
- `POST /passkeys/register -> 200` (credential stored in
  `passkey_credentials`, unique credential id)
- logout, `GET /me -> 401`
- `POST /passkeys/login/options -> 200`;
  `POST /passkeys/login -> 200` (discoverable credential, user handle
  identifies Ada, counter persisted before `auth.login`);
  `GET /me -> 200`
- Replay of the same login response against a fresh challenge
  `-> 422` (challenge mismatch; server log carries the reason code,
  the response carries only the public message)
- Fresh challenge with a non-advanced signature counter `-> 403`
  (clone detection)
- Genuine next login `-> 200`, `GET /me -> 200`

The client is a software authenticator in `smoke/smoke.mjs`: a real
ES256 (P-256) keypair from Node crypto, a real CBOR attestation
object with `fmt: "none"` (the only attestation this package
accepts — nothing was faked or attested beyond that), and real DER
ECDSA signatures over `authenticatorData || SHA-256(clientDataJSON)`.
That honestly drives the full server ceremony: challenge, origin,
RP ID hash, user presence/verification flags, COSE key parsing,
signature verification, counter/clone rules, session login.

## Package bugs found and fixed

### 1. rupirate-permission: scaffold `User` (u64 id) cannot use the middleware — FIXED

Reproduction: in a fresh `laravel new --rust` app the scaffold `User`
model has `pub id: u64`. Attaching the documented middleware failed
to compile:

```
error[E0277]: the trait bound `ModelId: From<u64>` is not satisfied
  --> src/routes/web.rs:34:21
   | .middleware(RequirePermission::<User>::new(["edit posts"]))
   = note: required for `RequirePermission<User>` to implement `Middleware`
```

`ModelId` implemented `From` for `i64/i32/u32/String/&str/&String`
but not `u64` (or `usize`), so every fresh-app user following the
permission docs hit a compile error, and `Roles::give("user",
user.id, ...)` likewise. The package's own tests use `i64` users, so
nothing caught it — exactly the class of bug a real-app test exists
to find.

Fix at the root, `rupirate-permission/src/model_id.rs`:
`From<u64>` (values that fit become `ModelId::Int`; a database
bigint key never exceeds `i64::MAX`, and a larger hand-made value
keeps its exact digits as `ModelId::Text` instead of wrapping into
another model's id) and `From<usize>`, plus three unit tests in the
same file. App code was not worked around: handlers and middleware
pass `user.id` (u64) directly. Verified:
`cargo test -p rupirate-permission --lib model_id` — 3 passed;
`rustfmt --check` clean; the full smoke run above exercises the fix
over HTTP (middleware allow/deny with the u64 scaffold user).

Owed to the semver/docs track: a CHANGELOG line for this fix (not
edited here per track ownership; the permission CHANGELOG is also
being edited by the Postgres track concurrently).

### App-side corrections (not package bugs)

- Scaffold `laravel-rust 0.4` pinned to `0.3` (see App above).
- Fortify `authentication().attempt()` takes `&laravel::hash::Password`,
  so the login form field is `Password`, not `String` — consistent
  with framework auth docs; the fortify docs' login example passes
  `&form.password` without showing the form type. Minor docs nit for
  the docs track, not a code bug.
- `Tenancy::current_id()` is deprecated in favor of
  `TenantContext::current_id()`; app uses the latter. (The tenancy
  README quick-start still shows `run_as`/`forget` on `context()`,
  which is current; no stale call found in the paths used.)

## What remains unproven

- **Browser + platform authenticator for passkeys.** A real
  `navigator.credentials.create()/get()` run in a browser with a
  platform passkey (Touch ID / Windows Hello / Android) or a hardware
  security key, over HTTPS on a real domain, is still required. The
  software authenticator proves the server verification against
  genuine cryptographic material; it cannot prove browser JSON
  conversion, authenticator UX/UV behavior, synced-passkey backup
  flags/counter-zero behavior, or cross-device (hybrid) flows. This
  matches the open passkeys verifier/device-smoke decision.
- **Ed25519 passkeys** (only ES256 was driven; EdDSA is covered by
  the package test suite, not here).
- **Fortify beyond login/register/logout:** TOTP two-factor,
  password reset, email verification, password confirmation, and
  login throttling lockout were not driven in this app (the
  two-factor closure returns `None`; no enrollment exists).
- **Permission beyond the core:** teams, wildcard permissions,
  direct-permission grants, revokes, and shared-cache behavior were
  not driven here (package suites + live Redis proof cover them).
- **Tenancy beyond domain identification + TenantStore:** subdomain/
  path/header identification, tenant migrations/seeding, queue/cache/
  storage/session scoping, and `tenants:*` CLI commands were not
  driven here.
- **Production shape:** debug build, `BCRYPT_ROUNDS=4`, plain HTTP on
  localhost, single instance, database session/cache stores. No TLS,
  no load, no multi-instance behavior was tested.
- Impersonate was excluded by design (separate track).

## Changed files

Outside the app directory (uncommitted, for the parent to integrate):

- `~/workspace/rupirate/rupirate-permission/src/model_id.rs` — the
  `From<u64>`/`From<usize>` fix + unit tests (only package change).
- `~/workspace/rupirate/PRE-SHIP-REAL-APP.md` — this report.

Inside `~/workspace/rupirate-pre-ship-app/` (new app; scaffold files
plus): `Cargo.toml`, `src/app.rs`, `src/routes/web.rs`,
`src/http/handlers/smoke.rs`, `src/http/handlers/mod.rs`,
`src/models/user.rs` (passkey handle field), `src/models/mod.rs`,
`src/models/passkey_credential.rs`,
`database/migrations/2026_12_17_000000_add_passkeys_to_users_and_create_passkey_credentials_table.rs`,
`smoke/run.sh`, `smoke/smoke.mjs`, `.gitignore` (smoke state),
`.env` (generated per run, gitignored, contains local credentials —
do not commit), `Cargo.lock` (scaffold-generated, updated by build).

Throwaway state outside the app: `/var/tmp/pg16` (extracted Postgres
binaries), `/var/tmp/rupirate-preship-pgdata` (data dir, server
stopped after each run), `~/workspace/.pg16` (extraction source).
