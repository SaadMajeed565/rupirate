# Unified-merge verification (Stage 6b)

Date: 2026-12-18. Verification only: nothing published, pushed, yanked, or
edited in source. Failures below are reported, not fixed, so the run stays
valid under the test rule (no code edits while a track runs).

## Tree validity

- Start and end of the verification runs (2026-12-18T06:23:29Z to
  2026-12-18T06:39:05Z): HEAD `32bbaf7e7994a9840147f7c79a1fd88ddc509dcf`,
  tree `3eba68e0fab5d88e496c4971fd89421bc751beff`, identical at both ends.
- `git status --porcelain=v1 -uall` identical at both ends (sha256 of the
  listing `0e207eda0ddd85ce4dab1059fcf964bbeb0bb4da8d3b2e3dbfe7cc66cc2506af`):
  13 pre-existing untracked files (`.audit-parts/*` x8, `SHIP-LOG.md`,
  `UNIFIED-MERGE-AUDIT.md`, `qa-phase2-run.sh`, `qa-phase2-run2.sh`,
  `qa-phase45-mutants-chain.sh`), no tracked file modified. The QA scripts
  were not read or committed.
- Source did not change during the run: **run is valid**. The commit that
  adds this report is the only change after the runs, and it touches only
  this file.
- Cargo env for every command: `PATH=$HOME/.cargo/bin:$HOME/.laravel/bin:$PATH`,
  `TMPDIR=/home/hatch/workspace/.tmpdir`, `CARGO_PROFILE_DEV_DEBUG=0`,
  `CARGO_INCREMENTAL=0`, `-j 2`, `--offline --locked` except publish
  dry-runs (see section 4).

## Verdict

- Tests: **3,184 passed / 0 failed / 173 ignored, 280 suites, 58/58 members.**
- Clippy `-D warnings`, workspace `--all-features --all-targets`: **FAIL**,
  exactly one error, in facade test code (duplicate `#[test]`). The other
  57 members are clean in that configuration. One further `-D warnings`
  failure is masked by all-features: `rupirate-socialite` default features
  (dead `map_oidc`). Both are real, both unfixed here.
- Facade feature matrix: **24/24 cases exit 0** (22 checks + drift test +
  CLI suite), with the two warnings above surfacing in the relevant cases.
- Publish dry-runs (22): **13 pass, 9 expected-order failures** (depend on
  unpublished survivor versions), **0 real packaging failures**.

## 1. Full workspace tests

Method, replicating the Phase 2 baseline method (`PHASE2-BASELINE.md` /
`PHASE2-REPORT.md`) so the totals are comparable: one `cargo test -p <crate>`
per member, `--offline --locked --no-fail-fast`, `RUST_TEST_THREADS=2`,
counts sum every `test result:` line including doctests. Facade runs
`--features cli`. Crates with optional-feature code run `--all-features`:
the baseline list (captcha, cashier, geoip, mailbox, newsletter,
opening-hours, passport, push-notifications, settings, tenancy, image,
excel; socialite-providers is gone) plus the merged survivors whose merged
code is feature-gated (socialite, mailcoach-sdk, webhook, pdf, pulse,
localization). Everything else runs default features, as in the baseline.

**Total: 3,184 passed / 0 failed / 173 ignored / 280 suites, 58/58 members exit 0.**

Baseline for comparison (Phase 2, 68 members): 3,150 passed / 0 failed /
191 ignored / 300 suites. Delta: **+34 passed, -18 ignored, -20 suites,
-10 members** (11 merged away, 1 new: webhook).

### Delta explanation

Two things sit between the baseline and this tree, and they must not be
conflated:

1. Pre-merge work after the Phase 2 baseline (`6651a75` -> `9112c63`):
   CLI manual version control, Facebook Graph v27.0 default, sluggable
   sqlite, permission README. Test-attribute count (`#[test]` /
   `#[tokio::test]` / `#[laravel::test]`, counted from git) rose 3,094 ->
   3,104, all +10 in the facade CLI suite.
2. The unified merges (`9112c63` -> `32bbaf7`): test attributes 3,104 ->
   3,132 (**+28**), by merge group (survivor now vs survivor+absorbed
   before): pdf +9 (capability-matrix/engine tests), webhook +7 (interop
   suite and unified-scheme tests; the audit asked for the send->receive
   round-trip that did not exist), image +7, mailcoach-sdk +4, facade +2
   attributes for the removed-package guidance (one CLI test replaced, one
   new suggest test carrying the duplicated `#[test]` of section 2, so +1
   net test function there), localization
   +1 (the negotiated-locale catalog+model test named in its stage
   commit), socialite 0, excel 0, captcha 0 (every moved test kept,
   deduped duplicates offset by new unified-API tests), pulse -2
   (horizon/pulse duplicate vocabulary tests deduped). Every non-merge
   crate: 0 attribute change (2,274 before and after), so no test was
   silently lost outside the merge groups.

Passed +34 against attributes +38 (baseline -> now): the -4 remainder is
doctest/feature-gating movement, the same effect that makes ignored fall
by 18: each absorbed crate carried its own ignored doctest examples, and
those suites died with the crates. Spot checks against recorded counts:
socialite group is exactly flat (baseline socialite 37 + providers 26 =
63 passed; now 63, ignored 4 -> 1 as the providers doctests died); facade
30 -> 42, of which +10 test attributes are the pre-merge CLI
manual-version suite and +1 net test function is the merge's
removed-package guidance, the remaining +1 passed being doctest/unit
movement the stage reports do not itemize. Stage
commit counts reproduced exactly: pdf all-features 114, pulse 44,
localization with translatable 39. Suites -20 follows the member count:
10 fewer crates each contributing lib/doctest suites, partly offset by
new integration suites inside survivors (webhook 8, excel 9).

### Per-survivor counts (all-features; facade cli)

| Survivor | Absorbed | Passed | Failed | Ignored | Suites | Test attrs before -> now |
|---|---|---:|---:|---:|---:|---|
| rupirate-socialite | socialite-providers | 63 | 0 | 1 | 5 | 58 -> 58 |
| rupirate-mailcoach-sdk | mailcoach-mailer | 70 | 0 | 4 | 4 | 62 -> 66 |
| rupirate-excel | spreadsheet-ods (simple already in) | 163 | 0 | 4 | 9 | 159 -> 159 |
| rupirate-webhook | webhook-client + webhook-server | 42 | 0 | 3 | 8 | 36 -> 43 |
| rupirate-pdf | dompdf | 114 | 0 | 3 | 7 | 108 -> 117 |
| rupirate-pulse | horizon | 44 | 0 | 2 | 6 | 46 -> 44 |
| rupirate-captcha | honeypot | 65 | 0 | 7 | 6 | 65 -> 65 |
| rupirate-localization | translatable | 39 | 0 | 7 | 6 | 38 -> 39 |
| rupirate-image | image-optimizer + og-image | 231 | 0 | 2 | 6 | 218 -> 225 |
| rupirate | facade (cli) | 42 | 0 | 1 | 5 | 40 -> 42 (one duplicate attr) |

### Every member

| Crate | Mode | Passed | Failed | Ignored | Suites |
|---|---|---:|---:|---:|---:|
| rupirate | cli | 42 | 0 | 1 | 5 |
| rupirate-activitylog | default | 38 | 0 | 3 | 5 |
| rupirate-analytics | default | 51 | 0 | 1 | 5 |
| rupirate-backup | default | 78 | 0 | 1 | 3 |
| rupirate-browsershot | default | 52 | 0 | 0 | 5 |
| rupirate-captcha | all-features | 65 | 0 | 7 | 6 |
| rupirate-cashier | all-features | 96 | 0 | 6 | 8 |
| rupirate-codes | default | 21 | 0 | 4 | 3 |
| rupirate-comments | default | 18 | 0 | 2 | 4 |
| rupirate-crawler | default | 70 | 0 | 0 | 4 |
| rupirate-csp | default | 26 | 0 | 4 | 4 |
| rupirate-db-dumper | default | 52 | 0 | 0 | 4 |
| rupirate-excel | all-features | 163 | 0 | 4 | 9 |
| rupirate-feed | default | 42 | 0 | 3 | 3 |
| rupirate-ffmpeg | default | 22 | 0 | 3 | 4 |
| rupirate-fortify | default | 24 | 0 | 5 | 4 |
| rupirate-geoip | all-features | 14 | 0 | 2 | 5 |
| rupirate-health | default | 31 | 0 | 2 | 4 |
| rupirate-holidays | default | 62 | 0 | 0 | 5 |
| rupirate-image | all-features | 231 | 0 | 2 | 6 |
| rupirate-impersonate | default | 23 | 0 | 7 | 4 |
| rupirate-localization | all-features | 39 | 0 | 7 | 6 |
| rupirate-mailbox | all-features | 25 | 0 | 2 | 6 |
| rupirate-mailcoach-sdk | all-features | 70 | 0 | 4 | 4 |
| rupirate-markdown | default | 33 | 0 | 3 | 4 |
| rupirate-mcp | default | 25 | 0 | 3 | 4 |
| rupirate-medialibrary | default | 102 | 0 | 1 | 6 |
| rupirate-model-states | default | 21 | 0 | 7 | 4 |
| rupirate-money | default | 18 | 0 | 2 | 4 |
| rupirate-nestedset | default | 23 | 0 | 5 | 4 |
| rupirate-newsletter | all-features | 19 | 0 | 2 | 4 |
| rupirate-opening-hours | all-features | 122 | 0 | 0 | 5 |
| rupirate-passkeys | default | 19 | 0 | 3 | 4 |
| rupirate-passport | all-features | 181 | 0 | 3 | 5 |
| rupirate-pdf | all-features | 114 | 0 | 3 | 7 |
| rupirate-pdf-to-text | default | 32 | 0 | 0 | 3 |
| rupirate-period | default | 79 | 0 | 0 | 4 |
| rupirate-permission | default | 102 | 0 | 0 | 11 |
| rupirate-phone | default | 26 | 0 | 2 | 4 |
| rupirate-pulse | all-features | 44 | 0 | 2 | 6 |
| rupirate-push-notifications | all-features | 21 | 0 | 4 | 4 |
| rupirate-query-builder | default | 33 | 0 | 8 | 4 |
| rupirate-response-cache | default | 59 | 0 | 6 | 5 |
| rupirate-robots-txt | default | 68 | 0 | 1 | 5 |
| rupirate-sanctum | default | 61 | 0 | 0 | 5 |
| rupirate-scramble | default | 44 | 0 | 5 | 5 |
| rupirate-settings | all-features | 53 | 0 | 0 | 4 |
| rupirate-site-search | default | 53 | 0 | 1 | 3 |
| rupirate-sitemap | default | 67 | 0 | 2 | 5 |
| rupirate-sluggable | default | 26 | 0 | 5 | 4 |
| rupirate-smtp | default | 36 | 0 | 5 | 4 |
| rupirate-socialite | all-features | 63 | 0 | 1 | 5 |
| rupirate-sortable | default | 31 | 0 | 5 | 4 |
| rupirate-ssl-certificate | default | 32 | 0 | 1 | 4 |
| rupirate-suspicious-login | default | 87 | 0 | 3 | 5 |
| rupirate-tags | default | 15 | 0 | 2 | 4 |
| rupirate-tenancy | all-features | 78 | 0 | 15 | 7 |
| rupirate-webhook | all-features | 42 | 0 | 3 | 8 |
| **Total (58)** | | **3,184** | **0** | **173** | **280** |

## 2. Clippy

`cargo clippy --workspace --all-features --all-targets --offline --locked
-j 2 -- -D warnings`: **exit 101, one error**:

```
error: duplicated attribute
  --> rupirate/src/cli/suggest.rs:85:5
85 |     #[test]
   = note: `-D duplicate-macro-attributes` implied by `-D warnings`
error: could not compile `rupirate` (lib test) due to 1 previous error
```

`removed_package_points_at_its_survivor` carries `#[test]` twice (lines
84-85). It is a warning in a normal check and the test itself passes; it
only fails `-D warnings`. Not fixed here.

Isolation, same flags: `--workspace --exclude rupirate` (the 57 packages)
exits 0 clean; facade `--all-features` without `--all-targets` (lib+bin)
exits 0; facade `--all-features --all-targets` fails only on the error
above; facade default features `--all-targets` exits 0 (the `cli` feature
gates the file).

Masked by all-features, found via the matrix in section 3:
`cargo clippy -p rupirate-socialite --all-targets -- -D warnings` at
default features (routes+facebook, no OIDC driver) **exits 101**:
`function map_oidc is never used` at `rupirate-socialite/src/profile.rs:174`
(`-D dead-code`). It is used only by the gitlab/linkedin/twitch drivers,
so all-features clippy and the all-features test run never see it; a plain
`rupirate-socialite` install compiles with that warning (also visible in
its publish dry-run verification build). The other eight survivors plus
the facade are clippy-clean at default features `--all-targets`.

## 3. Facade 0.5.0 feature matrix

Each case: `cargo check -p rupirate --no-default-features --features <f>
--all-targets --offline --locked -j 2` (no-features and all-features use
`--no-default-features` / `--all-features` in place of the feature flag),
so lib, bin, tests, and examples all compile. Drift and CLI are test runs
with `--features cli`.

| Case | Result | Warnings |
|---|---|---|
| no-features | PASS (exit 0) | none |
| all-features | PASS (exit 0) | 1: duplicated `#[test]` attribute (section 2) |
| socialite | PASS (exit 0) | 1: dead `map_oidc` (section 2) |
| socialite_facebook | PASS (exit 0) | 1: dead `map_oidc` |
| socialite_discord | PASS (exit 0) | 1: dead `map_oidc` |
| socialite_gitlab | PASS (exit 0) | none |
| socialite_linkedin | PASS (exit 0) | none |
| socialite_spotify | PASS (exit 0) | 1: dead `map_oidc` |
| socialite_twitch | PASS (exit 0) | none |
| socialite_bitbucket | PASS (exit 0) | 1: dead `map_oidc` |
| pdf | PASS (exit 0) | none |
| pdf_printpdf | PASS (exit 0) | none |
| webhook | PASS (exit 0) | none |
| captcha_honeypot | PASS (exit 0) | none |
| localization_translatable | PASS (exit 0) | none |
| pulse_queues | PASS (exit 0) | none |
| mailcoach_sdk_mailer | PASS (exit 0) | none |
| image | PASS (exit 0) | none |
| image_optimize | PASS (exit 0) | none |
| image_text | PASS (exit 0) | none |
| image_og | PASS (exit 0) | none |
| excel | PASS (exit 0) | none |
| registry drift test (`--features cli --test registry_drift`) | PASS, 5 passed / 0 failed | none |
| CLI suite (`--features cli --test cli`) | PASS, 32 passed / 0 failed | none |

All seven socialite driver forwarding features were checked individually
(facebook plus the six opt-in drivers: discord, gitlab, linkedin,
spotify, twitch, bitbucket), not just the
facebook+discord sample. `image_optimize` alone compiles light (no
manipulation/laravel), as designed. No case failed.

## 4. Publish dry-runs

Method: `cargo publish --dry-run --allow-dirty -j 2 --manifest-path
<crate>/Cargo.toml`, online against the crates.io index. `--offline` was
tried first and is impossible for publish: cargo refuses with
`attempting to make an HTTP request, but --offline was specified` for all
22, before packaging. `--allow-dirty` bypasses only the VCS dirty check,
needed because of the 13 pre-existing untracked root files; packaging,
manifest normalization, registry resolution, and the verification build
of the packaged crate all still run. Nothing was uploaded (every pass
ends `warning: aborting upload due to dry run`).

For the 9 expected-order failures, resolution against crates.io fails
before packaging because the survivor version is not published yet; that
is the publish order working as designed (survivors first, then
deprecation releases, facade last). To prove those 9 are not packaging
failures, `cargo package --list --allow-dirty --offline` was run on each:
all exit 0 (facade 22 files, each shim 8 files), so every `include` entry
resolves to real files. What `--list` bypasses, stated plainly: the
verification build of the packaged crate and registry dependency
resolution, neither of which can run until the survivors are on
crates.io. The code itself is proven compiling against the same survivor
versions via path dependencies in sections 1-3. `cargo package
--no-verify` was also tried on the facade and still fails at the same
resolution step, so it proves nothing more than `--list` here.

| Crate | Dry-run | Classification |
|---|---|---|
| rupirate-socialite 0.4.0 | PASS | verification build passes with the 1 dead-code warning from section 2 |
| rupirate-mailcoach-sdk 0.4.0 | PASS | packaged and verification build clean |
| rupirate-excel 0.5.0 | PASS | packaged and verification build clean |
| rupirate-webhook 0.1.0 | PASS | packaged and verification build clean |
| rupirate-pdf 0.4.0 | PASS | packaged and verification build clean |
| rupirate-pulse 0.2.0 | PASS | packaged and verification build clean |
| rupirate-captcha 0.2.0 | PASS | packaged and verification build clean |
| rupirate-localization 0.2.0 | PASS | packaged and verification build clean |
| rupirate-image 0.5.0 | PASS | packaged and verification build clean |
| rupirate 0.5.0 (facade) | FAIL (101) | expected-order: `rupirate-captcha = ^0.2` not on crates.io (only 0.1.0); facade publishes last |
| deprecation/rupirate-socialite-providers 0.2.0 | FAIL (101) | expected-order: `rupirate-socialite = ^0.4` not published (latest 0.3.0) |
| deprecation/rupirate-mailcoach-mailer 0.4.0 | PASS | pointer-only, no dependencies |
| deprecation/rupirate-spreadsheet-ods 0.3.0 | PASS | pointer-only, no dependencies |
| deprecation/rupirate-webhook-client 0.2.0 | FAIL (101) | expected-order: `rupirate-webhook` not on crates.io at all yet |
| deprecation/rupirate-webhook-server 0.2.0 | FAIL (101) | expected-order: `rupirate-webhook` not on crates.io at all yet |
| deprecation/rupirate-dompdf 0.4.0 | PASS | pointer-only, no dependencies |
| deprecation/rupirate-horizon 0.2.0 | FAIL (101) | expected-order: `rupirate-pulse = ^0.2` not published (only 0.1.0) |
| deprecation/rupirate-honeypot 0.4.0 | FAIL (101) | expected-order: `rupirate-captcha = ^0.2` not published (only 0.1.0) |
| deprecation/rupirate-translatable 0.2.0 | FAIL (101) | expected-order: `rupirate-localization = ^0.2` not published (only 0.1.0) |
| deprecation/rupirate-image-optimizer 0.2.0 | FAIL (101) | expected-order: `rupirate-image = ^0.5` not published (latest 0.4.0) |
| deprecation/rupirate-og-image 0.4.0 | FAIL (101) | expected-order: `rupirate-image = ^0.5` not published (latest 0.4.0) |
| deprecation/rupirate-simple-excel 0.2.1 | PASS | resolves against published `rupirate-excel 0.4.0` from crates.io, verification build clean |

Totals: 22 dry-runs, 13 pass, 9 expected-order failures, 0 real packaging
failures. Publish order implied: the 9 survivors first (any order; pdf's
only rupirate dependency, browsershot 0.1, is already published), then
the 8 re-export deprecation releases and the 3 pointer-only releases,
simple-excel 0.2.1 any time, facade 0.5.0 last.

Notes from the dry-run logs, neither a failure: packaged `Cargo.lock`s
warn that `serde`/`serde_core`/`serde_derive 1.0.229` in the workspace
lock are yanked on crates.io (consumers resolve fresh; the lock in the
package is informational), and each crate warns that its `tests/*.rs`
are not in the published package, which is the standing `include` design.

## 5. Counts

- Workspace members: **58** (`cargo metadata --no-deps`: 58 members, 58
  packages) = 57 packages + facade `rupirate` 0.5.0.
- Registry rows: **57** in `PACKAGES`, **11** in `REMOVED`
  (`rupirate/src/registry.rs`); the drift test that checks registry
  against Cargo.toml features/deps/modules passes (5/5).
- Package directories: **57** `rupirate-*/` + `rupirate/` facade = 58,
  matching the member list exactly; no merged-away directory remains in
  the workspace root.
- `deprecation/`: **13** directories = the 11 final deprecation releases
  for the merged-away crates + `rupirate-simple-excel` 0.2.1 final +
  `rupirate-spatie-image` 0.2.0 (pre-existing shim, pointer updated, no
  new release, correctly excluded from the dry-run list). None are
  workspace members.

## Open items for the fix step (not done here)

1. Remove the duplicated `#[test]` at `rupirate/src/cli/suggest.rs:84-85`
   (one line). Until then workspace clippy `-D warnings` is red.
2. Gate or allow `map_oidc` in `rupirate-socialite/src/profile.rs:174` so
   default-feature builds are warning-free (it is only used by the
   gitlab/linkedin/twitch drivers).
3. After those fixes, re-run clippy (workspace all-features all-targets,
   plus socialite default) before any publish go; the test, matrix, and
   dry-run results above stand on the tree recorded at the top.
