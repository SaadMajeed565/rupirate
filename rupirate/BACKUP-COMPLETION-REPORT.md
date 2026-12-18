# rupirate-backup — completion report

Loop worker report, 2026-12-08. Package #23 in the publish program. No
publish to crates.io and no GitHub push were done in this loop, per the
task; the coordinator handles publishing after this clean verdict.

## Verdict

- **Rich featured: YES.** No gaps remain against Spatie laravel-backup v10
  except the documented blocked items below (remote disks, multi-connection
  dumps, multi-config files, Discord, `--timeout`/`--tries`).
- **Production ready: YES.** 54 unit + 14 integration tests pass, 0 failed;
  clippy 0 warnings; `cargo fmt --check` clean; `cargo publish --dry-run`
  passes; testbed builds with `cargo check`.
- **Clean docs: YES.** README 98 lines (80-150), DOCUMENTATION.md 490
  lines, both to the two-file spec, 0 em-dashes, 0 testbed mentions,
  install snippets say 0.1.0 in both files, TOC slugs verified against
  headings, every code example checked against the real API.

## Test counts

- Before: 8 unit + 3 integration = 11 tests.
- After: 54 unit + 14 integration = 68 tests, 0 failed, 1 doctest ignored
  (provider example, pre-existing).

## What was built

See BACKUP-FEATURES-REPORT.md for the full list. In short: MySQL,
PostgreSQL, and MongoDB dumps via `rupirate-db-dumper` (new dependency);
Spatie's full default cleanup strategy with a pluggable `CleanupStrategy`
trait; `backup:monitor` with four per-destination health checks; all seven
upstream events; mail + Slack notifications; `backup:run` flags
(`--only-db`, `--only-files`, `--filename`, `--filename-suffix`,
`--exclude`, `--destination-path`, `--disable-notifications`); multiple
local destinations; AES archive encryption; post-write verification;
`BACKUP_EXCLUDE`, compression level, temp dir, unreadable skipping,
`BACKUP_NAME`; README + DOCUMENTATION.md rewritten to the two-file spec.

## Security findings proven live (all fixed, with tests)

R1 same-second runs overwrote each other; R2 cleanup thinned
multi-destination copies against each other; R3 monitor double-counted
multi-destination copies; R4 verify failed on encrypted archives; R5 chrono
overflow on huge retention values; R6 malformed `DATABASE_URL` echoed a
password into the error; R7 a missing SQLite file silently skipped the
database; R8 `--destination-path` inside a source backed the archive into
itself; R9 `Notifier` Debug printed the Slack webhook URL; R10 temporary
dump files were world-readable. Details and test names in
BACKUP-FEATURES-REPORT.md. One hypothesis was disproven: huge
`BACKUP_KEEP_DAYS` does not panic `SystemTime` subtraction on Linux.

## Genuinely blocked / deliberately not built

Remote disks (S3 etc.), multiple database connections per run, multiple
backup configurations (`--config`), Discord notifications, `--timeout` /
`--tries`. PostgreSQL excludes listed tables entirely (dumper limitation);
MongoDB passes its password as `--password` argv (tool limitation). All
documented in code, README, and DOCUMENTATION.md.

## New dependencies (justified)

- `rupirate-db-dumper 0.1` (path + crates.io version, 0.1.0 live): native
  MySQL/PostgreSQL/MongoDB dumps; same pattern as pdf -> browsershot.
- `reqwest 0.12` (`default-features = false`, `rustls-tls` only): Slack
  webhook posts; same client family the crawler crate uses.
- `log 0.4`: warn on notification/event-listener failures (same as
  medialibrary).

## Docs line counts and version

- README.md: 98 lines. DOCUMENTATION.md: 490 lines. CHANGELOG.md: 0.1.0
  entry, 2026-12-08.
- Install snippets say `rupirate-backup = "0.1.0"` in both files. Version
  NOT bumped: the coordinator publishes at 0.1.0.

## Verification performed

- `cargo test -p rupirate-backup`: 54 unit + 14 integration passed.
- `cargo clippy -p rupirate-backup --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-backup --check`: clean.
- `cargo publish -p rupirate-backup --dry-run --allow-dirty`: passes
  (resolves `rupirate-db-dumper 0.1.0` from crates.io).
- Testbed `cargo check`: builds.
- `cargo audit` (workspace): 12 findings, none in this crate's new
  surface except serde_json 1.0.154 (3 advisories, fixed by updating the
  workspace lock to 1.0.157; backup only constructs JSON, exposure nil).
  Remaining findings are pre-existing in other crates (calamine, lopdf,
  rsa 0.9, zip 2.6.1); backup uses zip 9.9.0.

## Honest caveats

- The crate has never run in a real app.
- This audit was mine, not independent.
- Design defaults are mine, not the user's (listed in
  BACKUP-FEATURES-REPORT.md, notably the notify-on-success default and
  the `BACKUP_KEEP_DAYS` semantics change).
- Database proofs are SQLite only: PostgreSQL and MySQL dumps were tested
  for command building and fail-closed behavior, not against a live
  server (none runs on this VM). `mongodump` is not installed here, so
  the MongoDB path was tested for fail-closed behavior only.
- Redis was never involved; nothing in this crate uses it.

## Local commit

`bc98400` (code) — covers the backup crate only (plus these two reports).
Cargo.lock left uncommitted per the skill (it carries pre-existing
workspace-wide dirty state plus the serde_json 1.0.157 bump).

## Phase A finisher pass, 0.2.2 (2026-12-15, local only)

Partial work re-audited and finished: `BackupArchive` concept class
(deprecated `zip_entry_*` aliases), `check_health()` /
`cleanup_strategy()`, fail-closed encryption config, empty-archive
failure, duplicate-entry and depth caps, symlink-safe atomic copies,
`clean_with` restricted to listed archives, Slack webhook secret
redaction, safe database labels, owner-only dump temp files. Finisher
fixes: database-name sanitizer trim, clippy `inspect_err`. Tests:
64 unit + 14 package, green in an isolated copy; facade feature
compiles. Not published, not pushed, no commit.
