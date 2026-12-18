# Pre-ship: socialite put back in the facade and rebuilt

Date: 2026-12-17. Status: rebuild edits done locally, uncommitted, nothing published,
pushed, or yanked; facade CLI/registry test run and publish dry-run
outstanding when the naming/overlap audit HOLD arrived (see
Verification). Work paused on hold, edits left in place, not reverted. This report supersedes
`PRE-SHIP-SOCIALITE-REMOVAL.md`: the user reversed the removal the same
day ("also put socialite back there in facade there too"), so socialite
stays in facade 0.4.0, rebuilt properly instead of frozen.

## Verdict

`rupirate-socialite` is back as a workspace member, rebuilt on
laravel-rust 0.4 as **0.3.0** (prepared, unpublished), and rewired into
the facade: optional dep (path + version 0.3), `socialite` feature,
`rupirate::socialite` module, registry back to 69 rows. The removal
track's edits are all undone and the counts are back to the
pre-removal shape, with socialite now a real local crate instead of a
crates.io-only frozen one.

## Source and reconciliation

- Base: published 0.2.2 source from the local cargo registry cache.
  The git tree at `823f3cc` (last commit before the necessity-review
  removal `eabe2ad`) is byte-identical to the published crate for
  `src/`, `Cargo.toml`, and `README.md` (verified with `diff -r`), and
  additionally carries `tests/` and `DOCUMENTATION.md`, which the
  published include list omitted. Restored from git, reconciled
  against published 0.2.2: no divergence.
- The reported provider failure was the stale pin, not the trait
  shape: 0.2.2 pins `laravel-rust = "0.1"`, so its
  `SocialiteServiceProvider` implemented the 0.1 `ServiceProvider`
  trait and could not satisfy a current app's bound. The impl shape
  (`config` + `register`) is unchanged in 0.4; the pin moved to 0.4
  (the move track had already landed 0.4 pins in this tree, lockfile
  at laravel-rust 0.4.0).

## Provider proof

Registration is proven in a real app shape against laravel-rust 0.4.0,
not just compiled in isolation: the crate's integration tests build
`Application::configure().for_testing(..).with_providers(|providers|
providers.add(SocialiteServiceProvider)).create()` and then resolve
the `Socialite` singleton, run redirect/callback routes through the
social fake, and complete Google and Facebook logins through the real
state/PKCE/token-exchange path with dummy credentials and the HTTP
fake. All green (counts below). The facade `--all-features` check
additionally proves `rupirate::socialite` compiles wired in.

## Hostile re-read findings and fixes

Read line by line: OAuth flow, state/nonce, redirect handling, token
handling, Facebook driver, error leakage, config, docs. The 0.2.0
audit hardening (nonce, throttle, generic provider errors, unverified
Facebook email, no-redirect provider client) was intact and is kept.
New findings, all fixed with tests:

1. **Facebook empty-id account linking.** A `/me` response with a
   missing or blank `id` produced a profile with `id: ""`; an app
   linking by provider + id would merge every such login into one
   account. Now the login fails with a provider error (502). Covered
   by unit tests and a real-flow integration test.
2. **Untrusted Facebook fields passed through.** The avatar URL was
   unvalidated (`javascript:` survived into JSON), blank/oversized
   name and email were carried as present, and an implausible email
   was kept. Mapping now mirrors the socialite-providers standard:
   https-only avatar, blank/oversized fields become `None`,
   implausible email dropped, numeric id accepted. The email stays
   unverified, so `verified_email()` still filters it out.
3. **Profile-fetch error text carried through.** The Facebook driver
   embedded the underlying client error in `Error::Provider`, which
   can quote the request. Now generic, like the callback path.
4. **`SOCIALITE_PREFIX` unvalidated.** `auth`, `/auth/`, a full URL, a
   protocol-relative `//host`, or `/auth/{provider}` would register
   wrong or unreachable routes silently. The prefix is now normalized
   (one leading slash, no trailing slash, root = empty) before routes
   register, and validated at boot: URL, `//`, query, fragment,
   whitespace, or braces fail startup with a named error. Unit tests
   plus a normalized-prefix integration test. `Socialite::prefix()`
   returns the normalized form.
5. **Docs drift.** Install was not facade-first; the DOCUMENTATION.md
   link was relative (404s on crates.io) and the file was not even in
   the published include list; "Apple planned for 0.3.0" was stale the
   moment 0.3.0 became this rebuild; the guide said the provider
   `error_description` is logged when the code deliberately logs only
   the fact. All fixed; DOCUMENTATION.md added to the include list.

Checked and sound, no change: state + PKCE are the framework's
(single-use, constant-time), the per-login nonce cookie is HttpOnly +
SameSite=Lax by framework default and encrypted on web routes, the
nonce is checked before profile fetch and a mismatch leaves the state
unconsumed, tokens never enter the JSON callback or logs, login
routes are throttled in their own bucket, unknown/unconfigured
providers answer a bare 404, and the red-team suite (forged callback,
state reuse, wrong provider, missing/wrong nonce, error reflection,
throttle) passes unchanged.

## DX/API and the boundary

Concept classes are already sensible, no god-class: `Socialite`
(service), `SocialiteConfig`, `SocialiteServiceProvider`, `Facebook`
(driver), `ProfileResponse` (JSON shape), framework types re-exported
(`Provider`, `Driver`, `SocialUser`, `Token`, `SocialError`). No API
shape change was needed.

Boundary, now stated in README, DOCUMENTATION.md, and lib.rs: the
framework owns the login itself (state, PKCE, session check, code
exchange) and the Google/GitHub/Microsoft drivers. This crate is the
Socialite-shaped layer on top plus Facebook and the ready-made
routes; it does not duplicate the framework flow.
`rupirate-socialite-providers` adds Discord/GitLab/LinkedIn/Spotify/
Twitch/Bitbucket through the same `Driver` trait. Honest overlap:
both crates ship a Facebook driver. Registering both service
providers is not an error; the framework registry is a map, so the
driver registered last wins for `facebook`. That is documented in
both docs files and lib.rs; `Socialite::drivers()` lists only this
crate's four and says so.

## Version

Prepared **0.3.0**: minor bump, breaking because the framework line
moved 0.1 to 0.4 (anyone on an older framework cannot take it) and
the Facebook/prefix behavior changes above. Flagged for the semver
track's table: `rupirate-socialite 0.2.2 -> 0.3.0`, breaking minor,
counted in the publish plan below (it was previously a no-publish).

## Facade rewiring (removal undone)

- `rupirate/Cargo.toml`: optional dep
  `rupirate-socialite = { version = "0.3", path = "../rupirate-socialite" }`
  and feature `socialite = ["dep:rupirate-socialite"]` restored.
- `rupirate/src/lib.rs`: `socialite` module re-export restored.
- `rupirate/src/registry.rs`: socialite row restored (68 -> 69 rows,
  version 0.3.0, `local: true`); header count back to 69.
- `rupirate/tests/cli.rs`: list assertion back to "69 wired into the
  facade, 0 pending"; the removal-locking test replaced with
  `socialite_is_listed_and_installable`.
- Facade README/DOCUMENTATION/CHANGELOG: removal note and breaking
  bullet deleted, 68 -> 69 counts, module table row restored,
  versioning lists updated (eighteen packages on 0.3.0, socialite
  named), CHANGELOG notes the rebuilt socialite 0.3.0.
- Root `~/workspace/README.md`: headline back to 69, table row for
  `rupirate-socialite` 0.3.0 restored (69 rows), closing paragraph
  rewritten without the removal.
- `Cargo.lock`: socialite returns as the local 0.3.0 workspace crate.
- Stale-removal sweep: no "68 packages/wired", "no socialite module",
  or removal references remain in user-facing docs, facade code, or
  tests. Historical mentions in old reports and shipped-version
  CHANGELOG entries left as record.

## Counts

| Count | After |
|---|---|
| Local package crates | **69** (68 + socialite back) |
| Workspace members | **70** (69 packages + facade) |
| Wired into facade / registry rows | **69** |
| Publishes in the ship plan | **69**: 36 bumped existing + 31 new + socialite 0.3.0 + facade 0.4.0; og-image unchanged at 0.2.1, no publish |

Verified mechanically: 70 workspace members in the root `Cargo.toml`,
69 registry rows, 69 package directories, 69 rows in the root README
table.

## Verification

All on **laravel-rust 0.4.0** (lockfile line; the move track's pins
had landed), from `~/workspace/rupirate` with the standard PATH,
TMPDIR, `-j 2`, `CARGO_PROFILE_DEV_DEBUG=0`:

- `cargo test -p rupirate-socialite`: **pass, 32 tests** (6 unit,
  13 package integration, 8 red-team, 5 doctests), including the new
  missing-id, mapping, prefix, and normalized-routes tests.
- `cargo clippy -p rupirate-socialite --all-targets -- -D warnings`:
  **pass**, zero warnings.
- `cargo fmt -p rupirate-socialite -p rupirate -- --check`: clean.
- `cargo check -p rupirate --all-features`: **pass** (2m43s), socialite module compiles wired in.
- `cargo test -p rupirate --features cli`: **not completed**. First attempt hit disk quota in the shared target dir; retry was still queued behind other tracks' build lock when the naming/overlap HOLD arrived and was stopped. Registry-drift and CLI suites therefore not yet proven at 69 rows; the registry row, docs table row, dep, feature, and module were added in the same shape the drift test checks, and the all-features check passes, but the test run itself is outstanding.
- `cargo publish -p rupirate-socialite --dry-run --allow-dirty`: **not completed**; failed in tarball verification when the shared target dir was being cleaned concurrently (`fingerprint/invoked.timestamp` missing), not on package contents. Retry outstanding.

## Caveats

- No live provider round-trip: tests run against the framework social
  fake, dummy credentials, and the HTTP fake. The crate has still
  never run in a real deployed app; the app-shape proof is the test
  application above.
- Audit is my own, not independent. Framework gaps stand as
  documented: ID-token `exp`/`iat`/`nonce` unchecked by the
  framework, no stateless mode, one pending login per provider per
  session, no Apple Sign In.
- Registering both this crate's and socialite-providers' Facebook
  drivers silently resolves to the last registered; documented, not
  guarded, because the framework registry offers no way to detect the
  collision from inside a provider.
- Facade publish dry-run not run: it still fails on unpublished
  sibling crates until the staged ship reaches the facade, as before.

## Changed files

- `~/workspace/README.md`
- `~/workspace/rupirate/Cargo.toml` (workspace member)
- `~/workspace/rupirate/Cargo.lock`
- `~/workspace/rupirate/rupirate-socialite/` (whole crate restored:
  Cargo.toml, README.md, DOCUMENTATION.md, CHANGELOG.md, LICENSE,
  src/{lib,config,provider,socialite,http,drivers}.rs,
  src/drivers/facebook.rs, tests/{package,redteam}.rs)
- `~/workspace/rupirate/rupirate/Cargo.toml`
- `~/workspace/rupirate/rupirate/src/lib.rs`
- `~/workspace/rupirate/rupirate/src/registry.rs`
- `~/workspace/rupirate/rupirate/tests/cli.rs`
- `~/workspace/rupirate/rupirate/README.md`
- `~/workspace/rupirate/rupirate/DOCUMENTATION.md`
- `~/workspace/rupirate/rupirate/CHANGELOG.md`
- `~/workspace/rupirate/PRE-SHIP-SOCIALITE-REBUILD.md` (this report)

Left uncommitted. Nothing published, pushed, or yanked.
