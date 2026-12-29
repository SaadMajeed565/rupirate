# Changelog

## 0.5.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.4.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- Added restore: `backup:restore` verifies the archive entry by entry before writing, refuses to overwrite existing files without `--force`, and supports `--list`, `--dry-run`, and `--target`. Files and the SQLite database restore in place or to the target; MySQL, PostgreSQL, and MongoDB dumps are extracted for their own tools to apply.
- The `rupirate-db-dumper` requirement moves to the 0.3 line.

## 0.3.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-backup` will be documented in this file.

## 0.3.0 — 2026-12-15

- Breaking (pre-ship semver pass, hence 0.3.0 not 0.2.2): `normalize_path` and `destination_display` are now `#[doc(hidden)]` (still callable, no longer public API), the `zip_entry_*` free functions are deprecated, and the `rupirate-db-dumper` requirement moves from the 0.1 line to 0.2.
- Added `BackupArchive` (entry names, capped in-memory reads, decrypted reads) and `Backup::check_health()` / `cleanup_strategy()`; the `zip_entry_*` free functions are deprecated aliases.
- Hardening: `clean_with` only deletes archives a destination listed; contradictory encryption config fails instead of writing plaintext; an empty archive fails the run; duplicate entry names and nesting over 128 directories are refused; archive creation and destination copies never follow a planted symlink; the monitor reports unhealthy when no destination is configured; Slack errors no longer embed the webhook URL and redirects are not followed; database names from URLs are reduced to a safe label; dump temp files are created owner-only up front and deleted on failure; the doubled `rupirate/` segment in the documentation URLs is fixed; destination copies are atomic (temp file plus rename, so a failed copy keeps the previous archive); a bare `.zip` filename is refused; `sqlite3:` URLs and upper-case schemes parse; invalid MySQL/PostgreSQL URLs no longer leave the dump temp file behind; entry names are built from path components so a backslash in a Unix filename cannot become a traversal entry.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs, so they work from crates.io. No code changes.

## 0.2.0 — 2026-12-09

- Moved to laravel-rust 0.3 (sqlx removed, unified database API).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::backup::`); direct-install import paths are noted after Installation.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions.

## 0.1.0 — 2026-12-08

- Initial release: zip backups of files plus SQLite, MySQL, PostgreSQL, and MongoDB dumps; multiple local destinations; Spatie default cleanup strategy; `backup:monitor` health checks; AES archive encryption and verification; backup, cleanup, and monitor events; mail and Slack notifications.
