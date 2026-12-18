# Pre-ship checklist item 2: rupirate-permission on live Postgres

Date: 2026-12-17. Verdict: **PASS**. The permission migrations and the
full permission test suite are green with PostgreSQL 16.16 actually
backing the database tests, fresh install and upgrade from the
pre-uuid schema included. Nothing published, nothing pushed, no
version number changed (`rupirate-permission` stays 0.5.0), changes
left uncommitted.

## Root cause of the 2026-12-15 failure

Migration `2026_12_05_000001_add_model_uuid` originally combined
`drop_primary` with making `model_id` nullable in one schema-builder
alter. The builder emits the column changes before `drop_primary`
within that alter, so Postgres received the equivalent of:

```sql
alter table "model_has_roles" alter column "model_id" type bigint,
  alter column "model_id" drop not null, ...;
```

while `model_id` was still in the composite primary key, and rejected
it: `column "model_id" is in a primary key`. SQLite's table rebuild
accepts the combined alter, which is why the SQLite suite never caught
it.

Reproduced this session in a scratch Postgres database (created,
proven, dropped): a table with
`primary key (role_id, model_type, model_id)` plus the combined alter
above fails with exactly `ERROR: column "model_id" is in a primary
key` (psql exit 1).

## The fix (already in tree, now proven live)

The migration file was changed later on 2026-12-15 to drop the two
pivot primary keys in their own alters first, then add `model_uuid`,
make `model_id` nullable, and add the index. No migration change was
needed in this session; the missing piece was a recorded live pass,
plus a way to run the whole suite (not just the one gated test)
against Postgres. That is what this session added:

- Every permission test file now resolves its database through a
  `database_url()` helper: in-memory SQLite by default, or
  `PERMISSION_TEST_DATABASE_URL` when set (same pattern as
  rupirate-passport's `PASSPORT_TEST_DATABASE_URL`). Before this,
  setting the variable only affected `tests/live_postgres.rs`; the
  other 82 database tests silently stayed on SQLite.
- `tests/live_postgres.rs` gained
  `upgrade_from_pre_uuid_schema_on_live_postgres`: it rolls the test
  database back to the post-first-migration shape (composite primary
  keys, no `model_uuid`/`team_id`), inserts live rows (integer model
  42 holding a role and a direct permission), runs the pending
  migrations through the framework's `migrate --force` command, and
  asserts migration order, row preservation with `model_uuid` and
  `team_id` NULL, and integer plus string model ids working after the
  upgrade.
- README.md, DOCUMENTATION.md and CHANGELOG.md limitation/verification
  claims updated from the unproven 2026-12-15 wording to the proven
  2026-12-17 result (full suite on Postgres 16.16, fresh install and
  upgrade included; MySQL still not run live).

## Postgres setup used

No Postgres was installed or running when this session started (the
2026-12-15 apt install did not survive; the OS-intent replay was still
holding the apt lock). The cached Ubuntu packages were used instead,
without touching apt:

- Extracted `postgresql-16`, `postgresql-client-16` and `libpq5`
  (all 16.16-0ubuntu0.24.04.1) from `/var/cache/apt/archives/` with
  `dpkg-deb -x` into a throwaway root under
  `/var/lib/postgresql/preship-permission/` (workspace files are not
  executable/traversable by the `nobody` user Postgres must run as,
  and chown is not permitted on the workspace mount; `/var` works,
  same as the earlier live-proof cluster location).
- `initdb` as `nobody`, trust auth, UTF8/C locale, server on
  127.0.0.1:15432 only, socket in the same throwaway directory.
  Throwaway superuser/database both named `permission_test`; no
  password exists to leak (trust auth, localhost only).
- `select version()`:
  `PostgreSQL 16.16 (Ubuntu 16.16-0ubuntu0.24.04.1) on
  x86_64-pc-linux-gnu, compiled by gcc (Ubuntu 13.3.0-6ubuntu2~24.04.1)
  13.3.0, 64-bit`.
- The server was left running on 127.0.0.1:15432 for other pre-ship
  tracks; stop it with `pg_ctl -D
  /var/lib/postgresql/preship-permission/data stop` (as `nobody`, with
  `LD_LIBRARY_PATH` pointing at the extracted `usr/lib/x86_64-linux-gnu`).

## Evidence

All cargo commands ran with
`export PATH="$HOME/.cargo/bin:$HOME/.laravel/bin:$PATH"`,
`export TMPDIR=/home/hatch/workspace/.tmpdir`,
`CARGO_PROFILE_DEV_DEBUG=0`, `-j 2`. A separate
`CARGO_TARGET_DIR=/home/hatch/workspace/.tmpdir/permission-pg-target`
was used for the full-suite runs because the shared workspace target
lock was queued behind other pre-ship tracks; the first
`live_postgres` run used the shared target.

1. Fresh install, gated test only (shared target):

   ```
   PERMISSION_TEST_DATABASE_URL='postgres://permission_test@127.0.0.1:15432/permission_test' \
     cargo test -j 2 -p rupirate-permission --test live_postgres -- --nocapture
   ```
   1 passed. The framework's refresh step borrows numbered copies of
   the named database; `permission_test_1` then held tables
   `migrations, model_has_permissions, model_has_roles, permissions,
   refreshed_database, role_has_permissions, roles`, migration rows
   in order `2026_12_02_000001_create_permission_tables`,
   `2026_12_05_000001_add_model_uuid`,
   `2026_12_05_000002_add_team_id`, `model_has_roles.model_id`
   nullable bigint with `model_uuid`/`team_id` present and no primary
   key, `roles` unique on `(team_id, name, guard_name)`. The base
   `permission_test` database stays empty by design (numbered copies
   carry the schema), which is the proof the tests are not silently
   on SQLite.

2. Full suite on Postgres (numbered copies dropped first, so every
   copy migrated fresh; run twice, before and after adding the
   upgrade test):

   ```
   PERMISSION_TEST_DATABASE_URL='postgres://permission_test@127.0.0.1:15432/permission_test' \
     cargo test -j 2 -p rupirate-permission
   ```
   Final run: **102 passed, 0 failed** = 12 unit + 84 integration
   (concept_classes 9, live_postgres 2, middleware 13, package 27,
   redteam 4, shared_cache 3, teams 12, uuid 5, wildcard 9) + 6
   doc-tests. After the run, databases `permission_test_1` through
   `permission_test_4` existed with the three migrations recorded in
   order, confirming parallel tests really ran on Postgres copies.
   (The earlier identical run without the upgrade test was 101
   passed.)

3. Upgrade path: `upgrade_from_pre_uuid_schema_on_live_postgres`
   passes on Postgres (part of the 102 above; also run standalone:
   2 passed in `live_postgres`). First attempt failed in test setup
   only: rows inserted without timestamps hit
   `decoding column created_at: unexpected null` in `src/core.rs`,
   because the model decodes `created_at` as non-null while the
   column is nullable. Service-created rows always carry timestamps,
   so the test now inserts them; no package code change. Worth
   knowing: a hand-inserted role/permission row with NULL timestamps
   breaks reads, on any database.

4. Default suite unchanged (SQLite, variable unset):
   `cargo test -j 2 -p rupirate-permission` = **102 passed, 0
   failed**. Note the 2 `live_postgres` tests return immediately
   without the variable, so on SQLite they prove nothing about
   Postgres; the Postgres claim rests on run 2.

5. `cargo fmt -p rupirate-permission -- --check` clean;
   `cargo clippy -j 2 -p rupirate-permission --all-targets --
   -D warnings` clean (exit 0).

## Changed files (this track, uncommitted)

- `rupirate-permission/tests/concept_classes.rs`
- `rupirate-permission/tests/live_postgres.rs` (header doc + upgrade test)
- `rupirate-permission/tests/middleware.rs`
- `rupirate-permission/tests/package.rs`
- `rupirate-permission/tests/redteam.rs`
- `rupirate-permission/tests/shared_cache.rs`
- `rupirate-permission/tests/teams.rs`
- `rupirate-permission/tests/uuid.rs`
- `rupirate-permission/tests/wildcard.rs`
- `rupirate-permission/README.md`
- `rupirate-permission/DOCUMENTATION.md`
- `rupirate-permission/CHANGELOG.md`
- `PRE-SHIP-PERMISSION-POSTGRES.md` (this report)

Not this track: `rupirate-permission/Cargo.toml` (DOCUMENTATION.md
added to the include list) and `rupirate-permission/src/model_id.rs`
(`From<u64>`) were modified concurrently by another track during
this session; version is still 0.5.0. No migration or package source
change was needed for Postgres.

## Caveats

- Postgres 16.16 only; MySQL still never run live (docs say so).
- The audit is Panda's own; the package has not run in a real app.
  The upgrade test simulates the pre-uuid state inside the test
  transaction rather than upgrading a long-lived production database,
  but it runs the real pending migration files through the real
  `migrate` command against populated tables with the old primary
  keys in place.
- Throwaway cluster left running on 127.0.0.1:15432 (trust auth,
  localhost only) for sibling tracks; data under
  `/var/lib/postgresql/preship-permission/`, extracted binaries under
  `~/workspace/.liveproof/pgroot` and the same `/var` directory.
