# Phase 2 report: naming/overlap resolution

Date: 2026-12-17. Baseline: `ec36d11` (see PHASE2-BASELINE.md).
Nothing published to crates.io, nothing pushed to GitHub. Local
commits only.

## Decisions implemented (user-approved)

- Image merge: `rupirate-image-manipulation` folded into
  `rupirate-image` 0.4.0, one superset `Image` type, both
  vocabularies. Framework integration is the opt-in `laravel`
  feature, not a default. Final `rupirate-spatie-image` 0.2.0
  deprecation shim prepared under `deprecation/` (re-export +
  migration guide), not a workspace member, not published.
- Excel merge: `rupirate-simple-excel` folded into
  `rupirate-excel` 0.4.0 as the `simple` module. Framework
  integration is the opt-in `laravel` feature, not a default.
  Final `rupirate-simple-excel` 0.2.0 deprecation shim prepared
  under `deprecation/`, not published.
- Socialite Path B: Facebook lives only in `rupirate-socialite`
  (configurable `FACEBOOK_GRAPH_VERSION`, default `v26.0`,
  shape-validated at boot even with routes off). Facebook removed
  from `rupirate-socialite-providers`; it has no default feature,
  six drivers remain (Discord, GitLab, LinkedIn, Spotify, Twitch,
  Bitbucket), and its provider refuses to boot with none enabled.
  The facade CLI warns on bare `socialite_providers` installs and
  in `doctor`.
- dompdf/pdf/browsershot kept separate, with "which one should
  you use?" notes in each README, guide, and crate docs.
- ODS kept as-is. Docs corrected: `rupirate-spreadsheet-ods` is
  the only ODS writer within rupirate, not on crates.io; the
  unrelated `spreadsheet-ods` crate is named, with a which-one
  note against `rupirate-excel` and its `simple` module.
- Wiring: 67 packages + facade = 68 workspace members. Facade
  `image`/`excel` features enable the crates' `laravel` feature;
  `image_manipulation`, `simple_excel`, and
  `socialite_providers_facebook` features/modules removed;
  registry, CLI, root README, docs, and changelogs updated.
- Model-states hook test isolation fixed (per-test marker), and a
  browsershot stub-chrome ETXTBSY flake fixed (unique stub dirs +
  write retry). Both were test-isolation flakes, not product bugs.

## Test counts before/after

Baseline (frozen `ec36d11`, 70 members): 3,155 passed, 0 failed,
190 ignored, 304 suites.
After Phase 2 (68 members, same method; image/excel added to the
all-features list): 3,150 passed, 0 failed, 191 ignored, 300
suites. Every drop explained:

| Crate | Before | After | Delta |
|---|---|---|---|
| image + image-manipulation | 154 passed, 1 ignored | 144, 1 | -10: 11 byte-identical duplicated tests deduped, +1 new error-conversion test |
| excel + simple-excel | 126, 4 ignored | 128, 4 | +2 new tests |
| socialite | 32, 0 | 37, 1 | +5 Graph-version tests, +1 ignored doctest |
| socialite-providers (all features) | 29, 3 | 26, 3 | -3: Facebook tests removed with the driver, +1 boot-refusal test |
| facade (cli) | 29, 1 | 30, 1 | +1 bare-socialite-providers guidance test |
| everything else | unchanged | unchanged | suites -4 from the two merges |

Plain (framework-free) installs: image 142 passed; excel 124
passed, 3 ignored. With `laravel`: image 144/1, excel 128/4.

## Plain-install dependency counts

Unique package names (package-version entries), normal edges,
root excluded:

| Crate | Before | After plain | After `laravel` |
|---|---|---|---|
| rupirate-image | 340 (453) with framework; manipulation 87 (105) | 86 (104) | 340 (453) |
| rupirate-excel | 294 (397) with framework; simple-excel 78 (89) | 80 (93) | 303 (406) |

Framework integration is not a default feature in either merged
crate; the facade turns it on.

## Verified

- Full workspace tests, 68/68 members, 0 failures (above).
- Facade no-features build and all-features `--all-targets` check
  clean, 0 warnings. Registry drift test passes.
- Clippy `-D warnings` clean on image, excel, socialite,
  socialite-providers, model-states (all targets, all features)
  and the facade with `cli`. `cargo fmt` applied to touched crates.
- Providers: each single driver feature checks; plain and
  all-features tests pass; no-default check passes.
- Deprecation shims compile and their doctests run (ignored
  examples); publish dry-runs fail only because they depend on
  the not-yet-published merged 0.4 crates, which fixes their
  place in the ship order.
- Publish dry-runs pass for rupirate-image 0.4.0, rupirate-excel
  0.4.0, rupirate-socialite 0.3.0, rupirate-socialite-providers
  0.1.0, and rupirate-og-image 0.3.0.
- Real-app rerun on Laravel Rust 0.4: the pre-ship app (fortify,
  permission, tenancy, passkeys through the facade, Postgres)
  smoke run passes 46/46 checks.
- Facade semver-checks tool ran against published 0.3.1: it
  executed 0 checks (279 skipped) because the facade's default
  feature set is empty, so it proves nothing about the
  feature-gated module removals. Those breaks are documented in
  the facade changelog; 0.4.0 is the pre-1.0 minor bump for them.
- Og-image: report written (PRE-SHIP-OG-IMAGE.md), drift test and
  dry-run pass, DOCUMENTATION.md added to its include list.

## Not verified / still open

- Facebook Graph default `v26.0` is not verified firsthand on
  Meta's official documentation (docs returned HTTP 403 to the
  text fetcher; secondary sources indicate v27.0 exists). Shipped
  docs do not claim v27.0. Verify on Meta docs (live browser)
  before shipping or changing the default.
- Cashier Stripe/Paddle sandbox proof still needs the user's
  sandbox keys.
- Live-provider proofs (social login against real providers,
  Chrome for pdf/browsershot/og-image, analytics, Mailcoach)
  remain fake/stub only, as documented per crate.
- QA scripts `qa-phase2-run.sh` / `qa-phase2-run2.sh` remain
  untracked and excluded from every commit; whether their
  hardcoded testbed passwords are used anywhere real is still
  being verified by the main agent. Do not commit them.
- Nothing is published or pushed. Ship needs the user's go.

## Staged ship plan recount

70 publishes total: 36 existing crates (including merged
image/excel 0.4.0 and rebuilt socialite 0.3.0), 31 new crates,
2 deprecation shims, and the facade last. Order: existing crates
first (the shims after image/excel 0.4.0 are live), new crates in
small groups under the crates.io new-name throttle, facade
0.4.0 last after every dependency version it names is live.
