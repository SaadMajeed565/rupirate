# Pre-ship: socialite removed from the rupirate facade

Date: 2026-12-17. Status: done locally, uncommitted, nothing published or pushed.

## Decision

The user ordered it directly: "then remove this from facade", after confirming
Laravel Rust ships social login built in (Google, GitHub, Microsoft, plus the
`Driver` trait for additions). The frozen crates.io-only `rupirate-socialite`
0.2.2 was never moved to the laravel-rust 0.3 line and its
`SocialiteServiceProvider` reportedly does not satisfy the current
`ServiceProvider` trait bound, so wiring it into facade 0.4.0 would ship a
broken module duplicating framework functionality.

`rupirate-socialite` 0.2.2 is **not yanked** and stays on crates.io: facade
0.3.1 users depend on it through the `socialite` feature and must not break.
`rupirate-socialite-providers` (new 0.1.0, extra drivers: Discord, GitLab,
LinkedIn, Spotify, Twitch, Bitbucket, Facebook) stays fully wired as
`rupirate::socialite_providers` behind `socialite_providers`, including the
per-provider `socialite_providers_*` forwarding features.

## Counts

| Count | Before | After |
|---|---|---|
| Packages wired into facade 0.4.0 | 69 | **68** |
| Registry rows (`src/registry.rs` `PACKAGES`) | 69 | **68** |
| Local workspace package crates | 68 | 68 (unchanged) |
| Workspace members (68 packages + facade) | 69 | 69 (unchanged) |
| Publishes in the ship plan | 68 | **68 (unchanged)**: 36 bumped existing + 31 new + facade. Socialite was never publishing (frozen 0.2.2) and og-image stays unchanged at 0.2.1, so the removal does not change the publish count. |

Facade version stays 0.4.0. No other version numbers were touched.

## Exact removals and edits

Facade crate (`rupirate/rupirate/`):

- `Cargo.toml`: removed optional dependency
  `rupirate-socialite = { version = "0.2.2", optional = true }` and feature
  `socialite = ["dep:rupirate-socialite"]`.
- `src/lib.rs`: removed the `socialite` module re-export and its doctest
  (`use rupirate::socialite::{Socialite, SocialiteConfig}`).
- `src/registry.rs`: removed the `socialite` row (69 -> 68 rows); header doc
  now reads "All 68 are wired into the facade, and all 68 live in the workspace
  checkout"; `Package::local` doc updated (the field and the docs.rs fallback
  in `docs_url` stay, for any future crates.io-only package; every wired
  package is now `local: true`).
- `tests/cli.rs`: list-output assertion updated to
  "68 wired into the facade, 0 pending"; added
  `socialite_is_removed_and_suggests_providers`, which locks the removal:
  `cargo rupirate add socialite` exits 1 with
  "unknown package `socialite`" and "did you mean `socialite-providers`?".
- `README.md`: feature bullet 69 -> 68 packages; the old limitation about the
  `socialite` feature resolving from crates.io replaced with a note that there
  is no `socialite` module, framework social login covers
  Google/GitHub/Microsoft, `socialite_providers` adds the extra drivers, and
  0.2.2 stays on crates.io for 0.3.1 users; version-list sentence no longer
  mentions socialite 0.2.2.
- `DOCUMENTATION.md`: module table row for `socialite` deleted; "the ecosystem
  is 69 packages" -> 68; versioning paragraph no longer lists socialite 0.2.2.
- `CHANGELOG.md`: new breaking-change bullet at the top of the 0.4.0 entry
  (see Migration note below); the 0.4.0 wiring bullet now reads "wires 68
  packages: 37 of the 38 from 0.3.1 (all but `socialite`, removed above) plus
  31 new ones" and drops "socialite unchanged at 0.2.2" from the re-pin list.

Root README (`~/workspace/README.md`):

- Headline "69 packages behind one dependency" -> 68.
- Package table row for `rupirate-socialite` deleted (68 rows remain).
- Closing paragraph rewritten: all 68 packages live in the repository and are
  wired into the facade; social login is built into Laravel Rust;
  `rupirate-socialite-providers` adds the extra drivers; the older
  `rupirate-socialite` 0.2.2 remains on crates.io for facade 0.3.1 users but
  the 0.4.0 facade does not wire it.

`Cargo.lock` (`~/workspace/rupirate/Cargo.lock`) changed as expected: the
`rupirate-socialite` 0.2.2 package entry and its entry in the facade's
dependency list are gone after the verification builds. Only
`rupirate-socialite-providers` remains.

## Verification

Framework version note: these runs were against the **laravel-rust 0.3.0**
line (the version in `Cargo.lock` at the time). The ship target has since
moved to Laravel Rust 0.4.0; the move track owns the laravel-rust pin lines,
and final integration must re-verify the facade on 0.4. No laravel-rust pins
were edited here.

All commands run from `~/workspace/rupirate` with
`export PATH="$HOME/.cargo/bin:$HOME/.laravel/bin:$PATH"`,
`export TMPDIR=/home/hatch/workspace/.tmpdir`, `-j 2`,
`CARGO_PROFILE_DEV_DEBUG=0`:

- `cargo fmt -p rupirate -- --check`: clean (after one `cargo fmt -p rupirate`
  pass that only rewrapped the edited 68-count assertion in `tests/cli.rs`).
- `cargo check -p rupirate --all-features -j 2`: **pass** (1m48s). Every
  remaining module, including `socialite_providers` and `cli`, compiles with
  socialite gone.
- `cargo test -p rupirate --features cli -j 2`: **pass**. CLI suite 21/21
  (including the new removal test and the 68-count list assertion),
  registry drift suite 5/5 at 68 rows (`documentation_table_matches_registry`,
  `every_wired_package_has_dep_feature_and_module`,
  `no_unregistered_package_features_or_modules`, `naming_rule_holds`,
  `facade_version_matches_cargo_toml`), doctests 0 run / 1 ignored under this
  feature set.
- `cargo clippy -p rupirate --all-targets --features cli -j 2 -- -D warnings`:
  **pass**, zero warnings.

Facade publish dry-run was not run: it will still fail on the unpublished
sibling crates until the staged ship reaches the facade, exactly as before
this change. The removal neither fixes nor worsens that.

## Workspace sweep

Grepped the whole workspace plus the root README (excluding `target/` and
mutant output) for `rupirate::socialite` (not `socialite_providers`),
`features = ["socialite"]`, and stale "69 packages/wired" counts in
user-facing docs. After the edits:

- No user-facing doc, package README, or DOCUMENTATION.md points users at the
  facade `socialite` feature or module. The only `rupirate::socialite`
  reference left anywhere is the historical 0.2.1 entry in the facade
  CHANGELOG (below).
- No "69 packages" count remains in the facade docs, root README, or any
  package README/DOCUMENTATION.md.

References intentionally left as historical record (not edited):

- Facade `CHANGELOG.md` 0.3.0 entry ("socialite unchanged at 0.2.2") and
  0.2.1 entry (socialite added as the 38th module): accurate history of
  shipped versions.
- `PROGRAM-FINAL-REPORT.md` (69 wired incl. frozen socialite; bump-table row
  `rupirate-socialite | 0.2.2 | 0.2.2`; "No publish for og-image or
  socialite"): the program report as written on 2026-12-15. Its counts are
  now superseded by this report; final integration should fold the 68 count
  in rather than this track rewriting another track's report.
- `PRE-SHIP-CHRONO-CASHIER-SHIPPLAN.md` mention of rupirate-socialite in the
  no-publish list: other track's ship plan, still true (it does not publish).
- `SOCIALITE-AUDIT.md`, `SOCIALITE-COMPLETION-REPORT.md`,
  `SOCIALITE-PROVIDERS-COMPLETION-REPORT.md`, `NEW-PACKAGES-LIST.md`,
  `BUILD-LOG.md`, `EVALUATION-REPORT.md`, `PHASE0-REPORT.md`,
  `HARDENING-LOG.md`, `qa-phase6-notes.md`: historical reports and logs.

Observed but not fixed (outside this track's scope): the
`rupirate-socialite-providers` README and DOCUMENTATION.md install snippets
still say `rupirate = { version = "0.3", features = ["socialite-providers"] }`
(hyphenated feature name and the old facade line; the real feature is
`socialite_providers` on facade 0.4). Flagged for whichever track owns that
crate's docs.

## Migration note (user-facing, as written in the facade CHANGELOG 0.4.0)

> Breaking: the `socialite` module and feature are removed. Laravel Rust
> ships social login itself (Google, GitHub, Microsoft), so the facade no
> longer re-exports `rupirate-socialite`; use the framework's social login,
> plus `rupirate::socialite_providers` (`rupirate-socialite-providers`) for
> the extra drivers (Discord, GitLab, LinkedIn, Spotify, Twitch, Bitbucket,
> Facebook). `rupirate-socialite` 0.2.2 remains on crates.io, unyanked, for
> facade 0.3.1 users who still depend on it.

Anyone on facade 0.3.1 using `features = ["socialite"]` who upgrades to 0.4.0
must drop the feature and move Google/GitHub/Microsoft login to the
framework's built-in social login; Facebook and the other extra providers
come from `socialite_providers`. Staying on 0.3.1 keeps working: 0.2.2 is not
yanked.

## Changed files

- `~/workspace/README.md`
- `~/workspace/rupirate/rupirate/Cargo.toml`
- `~/workspace/rupirate/rupirate/src/lib.rs`
- `~/workspace/rupirate/rupirate/src/registry.rs`
- `~/workspace/rupirate/rupirate/tests/cli.rs`
- `~/workspace/rupirate/rupirate/README.md`
- `~/workspace/rupirate/rupirate/DOCUMENTATION.md`
- `~/workspace/rupirate/rupirate/CHANGELOG.md`
- `~/workspace/rupirate/Cargo.lock` (socialite dependency removed, expected)
- `~/workspace/rupirate/PRE-SHIP-SOCIALITE-REMOVAL.md` (this report)

Left uncommitted. Nothing published, pushed, or yanked.
