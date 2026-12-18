# Phase 2 baseline record

Date: 2026-12-17

## Frozen code

- Baseline commit: `ec36d11cedf0add48f89eceb6c7e81081815e0fd`
  (`Phase 2 baseline: freeze pre-ship state before overlap merges`).
- Parent: `91df2d369256839c8babe5122e2302d954a07658`.
- The commit contains 316 files: the complete pre-ship working tree.
- Excluded and left untracked: `qa-phase2-run.sh`,
  `qa-phase2-run2.sh`, and `qa-phase45-mutants-chain.sh`. The first two
  were reported to contain hardcoded local-testbed passwords; they were
  not read for this record and are not in the baseline commit.
- Workspace at baseline: 70 members = 69 packages + the `rupirate`
  facade. Laravel Rust pins are 0.4.

## Why the earlier test tracks do not count as the baseline

- Full-tests run 1 reported 3,110 passed / 0 failed / 190 ignored across
  69 crates, but source changed during the run: Laravel Rust pins flipped
  0.3 to 0.4 and `rupirate-socialite` joined the workspace mid-run.
- Full-tests run 2 covered only 8 of 70 members and also started before
  later source edits landed.
- The Laravel Rust 0.4 move run covered 55 framework-pinning crates and
  reported 2,251 passed / 1 failed / 184 ignored. It was not a full
  workspace run and source had changed after the wider full-tests run
  started, so it is not exact-code baseline proof either.

## Fresh baseline build and tests

Method: frozen tree at `ec36d11`, no source edits during the run,
`--offline --locked -j 2`, `CARGO_PROFILE_DEV_DEBUG=0`,
`CARGO_INCREMENTAL=0`, `RUST_TEST_THREADS=2`. The facade ran with
`--features cli`. Crates with optional-feature code ran with
`--all-features`: captcha, cashier, geoip, mailbox, newsletter,
opening-hours, passport, push-notifications, settings,
socialite-providers, and tenancy. Counts sum every `test result:` line,
including doctests.

- Build: `cargo check --workspace --all-targets --offline --locked -j 2`
  passed with 0 warnings.
- Tests: **70/70 members passed; 3,155 passed, 0 failed, 190 ignored,
  304 suites.**
- The first 40 members completed before the runner process was
  terminated by the runtime during `rupirate-passport`; the remaining 30
  members were then run on the same frozen commit. No completed member
  was repeated and no source changed between the two parts.

Selected baseline counts for the overlap work:

| Crate | Passed | Failed | Ignored | Suites |
|---|---:|---:|---:|---:|
| rupirate (facade, cli) | 29 | 0 | 1 | 5 |
| rupirate-image | 81 | 0 | 1 | 3 |
| rupirate-image-manipulation | 73 | 0 | 0 | 3 |
| rupirate-excel | 53 | 0 | 4 | 5 |
| rupirate-simple-excel | 73 | 0 | 0 | 6 |
| rupirate-socialite | 32 | 0 | 0 | 4 |
| rupirate-socialite-providers (all features) | 29 | 0 | 3 | 3 |
| rupirate-model-states | 21 | 0 | 7 | 4 |

## Model-states failure classification

The earlier 0.4 run failed
`hook_ordering_and_self_transition`: the global hook log contained
`["before", "after", "before", "after", "committed"]` instead of
`["before", "after", "committed"]`.

Classification: **parallel test-isolation flake, not proven 0.4 behavior
change.** Evidence on the frozen baseline:

- The fresh baseline run passed `rupirate-model-states` 21/0/7.
- The single test passed 5/5 isolated runs.
- The package test binary passed 2/3 parallel runs and failed 1/3 with
  the same extra before/after pair.
- The test records hooks in one process-global `HOOK_LOG` shared by
  concurrent invoice tests, so another invoice transition can append
  entries between clear and assertion.

Phase 2 verification should fix the test isolation (for example, record
the invoice id with each hook entry and filter assertions by id) rather
than treating the product hook order as broken.

## Plain-install dependency counts before merges

Method: `cargo tree -p <crate> --offline --locked --edges normal
--prefix none --format '{p}'`, unique package names excluding the root
crate. Package-version counts are shown in parentheses.

| Crate | Unique package names | Package-version entries |
|---|---:|---:|
| rupirate-image | 340 | 453 |
| rupirate-image-manipulation | 87 | 105 |
| rupirate-excel | 294 | 397 |
| rupirate-simple-excel | 78 | 89 |

These are the before numbers for the merged plain installs. Framework
integration must not be a default feature in either merged crate.

## Pre-ship change inventory in the baseline

Reconciled from git diff and the pre-ship reports:

- `rupirate-spatie-image` renamed locally to
  `rupirate-image-manipulation` 0.2.0; held/unverified, and the approved
  merge supersedes the rename.
- `rupirate-socialite` restored and rebuilt at 0.3.0 on Laravel Rust 0.4;
  32/32 tests in the baseline. Facade CLI drift proof and publish
  dry-run retry were outstanding at baseline; the fresh baseline facade
  CLI run passed 29/0/1.
- 29 Cargo.toml description scrubs removing Spatie name branding.
- 108 Laravel Rust pin lines moved 0.3 to 0.4 across 55 crates; with
  socialite, 110 pin lines across 56 crates.
- Laravel Rust 0.4 breaks fixed: sanctum `RequestGuard::user` signature;
  opaque `InputValue` accessors in captcha, money, phone, and honeypot.
- Eight patch bumps raised to minors for hidden breakage, plus og-image:
  backup, dompdf, feed, honeypot, og-image, pdf, settings, and sitemap
  at 0.3.0; pdf-to-text at 0.2.0.
- Permission Postgres proof and `ModelId` `From` implementations.
- Impersonate hostile loop; tests grew 11 to 23 and a completion report
  was written.
- Geoip `maxminddb` upgraded for the RUSTSEC fix.
- Og-image `ab_glyph` floor and 0.3.0 bump; its report file was missing
  and drift/dry-run proof was outstanding at baseline.
- Webhook request helpers in cashier, webhook-client, and mailbox,
  verified on Laravel Rust 0.4.
- Cashier sandbox harness prepared; live sandbox keys are still needed
  from the user.
- Chrono/chrono-tz narrow deny ignores with review date 2027-03-17.
- Packaging fixes: mcp keyword and include lists.

## Checklist leftovers carried into Phase 2

- Real-app rerun on Laravel Rust 0.4.
- Name/dry-run refresh for socialite, og-image, and the renamed/merged
  image crate.
- Facade semver tool run.
- Og-image report and drift test.
- Cashier Stripe/Paddle sandbox keys from the user.
- Staged ship-plan recount after merges.
- Facebook Graph API default verified firsthand on Meta documentation
  before shipping; secondary research indicated v27.0, but Meta docs
  returned HTTP 403 to the text fetcher during Phase 2 preparation.

Nothing was published or pushed.
