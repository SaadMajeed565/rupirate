# Laravel Rust 0.4.0 move report (rupirate pre-ship, 2026-12-17)

Verdict: the workspace is on laravel-rust 0.4.0. All 108 pin lines in the
55 crates this track owns moved `0.3` -> `0.4`; with `rupirate-socialite`
(rebuilt by its own track, pin already 0.4, not touched here) the workspace
has 70 members and 56 framework-pinning crates, and no `laravel-rust`
`0.3` pin remains anywhere. `Cargo.lock` resolves `laravel-rust 0.4.0`
(and every `laravel-rust-*` sub-crate at 0.4.0). Nothing published, nothing
pushed, nothing committed. No rupirate crate version numbers were changed
by this track.

Two real compile breaks were hit and fixed, both from breaking changes
the bundled upgrade guide does **not** list: `RequestGuard::user` now
takes `&mut Request` (rupirate-sanctum), and `InputValue` is now an
opaque struct instead of a public enum (rupirate-captcha, -money,
-phone, -honeypot). The four documented breaking changes touch no
rupirate code (verified by grep and by compile).

## Guide source

- Primary: the bundled upgrade guide in the installed crate,
  `~/.cargo/registry/src/index.crates.io-*/laravel-rust-0.4.0/docs/upgrade.md`
  (v0.4.0 section, lines 10-54), read line by line, plus the same crate's
  `CHANGELOG.md` (v0.4.0, released 2026-12-16) and top-level `UPGRADE.md`.
  0.4.0 was already in the local registry (crate + all sub-crates), so no
  crates.io fetch was needed.
- Cross-checks: web search found the Laravel News 0.4.0 post and upstream
  issue laravel/rust-framework#1276 reporting two breaking changes missing
  from `docs/upgrade.md` (`RequestGuard::user` `&mut Request`, `S3Disk`
  `prefix` field); both verified against installed 0.3.0 vs 0.4.0 source.
  A third undocumented break (`InputValue`) was found by compiling, and a
  public-item diff of all `laravel-rust-*` 0.3.0 vs 0.4.0 sources
  (2,909 vs 3,002 public items) found two more removals rupirate does not
  use: storage `presign` went `pub` -> `pub(super)`, and
  `validation::deserialize_value` was removed
  (`deserialize_value_with_passwords` remains).

## Breaking changes and workspace impact

Documented in `docs/upgrade.md` v0.4.0:

1. **Validation choice rules take an array.** `one_of`, `not_one_of`,
   `contains`, `doesnt_contain` in `#[validate]` attributes (and the
   `Rule::` builders) now take `["a", "b"]`, single values included.
   Conditional rules (`required_if` etc.) match any value in an
   array/vector/slice; whole-array comparison needs `json!([...])`.
   Workspace: no `one_of(`/`not_one_of(`/`doesnt_contain(`/`required_if(`
   anywhere in src/tests; `#[validate]` uses are `anyone`/`required`/
   custom rules only. No change needed.
2. **Models gain `load_where`.** A `#[model]` field/method named
   `load_where` conflicts. Workspace: no `load_where` anywhere. No change.
3. **`laravel::str::Ulid` is its own lowercase type.** No longer the
   `ulid` crate's type; `Ulid::new()` -> `laravel::str::ulid()`, stored
   keys must be lowercased in a migration on case-sensitive databases.
   Workspace: no `str::Ulid`, `Ulid::new`, `ulid::Ulid`, or `ulid =`
   dependency anywhere (the only Ulid touch remains `DbValue::Ulid` in
   rupirate-activitylog, a different type). No change, and no stored-key
   migration is owed by any package.
4. **`TypesenseEngine` gains `embedding_api_key`.** Struct literals break.
   Workspace: no `TypesenseEngine` construction (site-search mentions
   Typesense in docs only). No change.

Not in the upgrade guide:

5. **`RequestGuard::user(&self, request: &mut Request)`** (was `&Request`;
   `laravel-rust-http-0.4.0/src/auth/mod.rs:523`, was
   `laravel-rust-http-0.3.0/src/auth/mod.rs:501`). **Hit:**
   `rupirate-sanctum/src/guard.rs` failed with E0053. Fixed by changing
   the impl signature to `&mut Request` (the body only reads the request;
   no behavior change). This is the only `RequestGuard` impl in the
   workspace.
6. **`S3Disk` gains a `prefix: String` field** (CHANGELOG only).
   Workspace: no `S3Disk` use. No change.
7. **`InputValue` is an opaque struct, not a public enum**
   (`laravel-rust-http-0.4.0/src/http/input.rs:203`; was a public enum at
   `laravel-rust-http-0.3.0/src/http/input.rs:142`). Variant pattern
   matching no longer compiles; use `as_str()`/`is_null()`/etc.
   **Hit in four crates**, all fixed to the accessor API with identical
   semantics:
   - `rupirate-captcha/src/rule.rs`, `rupirate-money/src/rule.rs`,
     `rupirate-phone/src/rule.rs`: `field.value.and_then(|v| v.as_str())`
     instead of matching `InputValue::String(..)`; unused `InputValue`
     imports dropped.
   - `rupirate-honeypot/src/honeypot.rs`: `validate_input_at` now matches
     on `value.as_str()` / `value.is_null()`; null and empty string still
     read as `Seen::Empty`, other non-strings as `Seen::Other`.

Behavioral changes checked:

- **Remember-me cookies carry an expiration**; pre-0.4 cookies force a
  fresh sign-in when sessions expire. rupirate-fortify and
  rupirate-suspicious-login call `.remember(..)`; no code change, but
  downstream apps should expect remembered users to sign in again once.
- **`first_or_create`/`update_or_create` require a lookup condition at
  compile time.** No uses in the workspace.
- **`Decimal::round` rounds halfway away from zero.** rupirate-money's
  `RoundingMode::HalfEven` doc claimed it "matches the framework
  `Decimal::round`" — now false. Fixed the comment in
  `rupirate-money/src/rounding.rs`: `HalfUp` is the mode that matches
  framework `Decimal::round` since 0.4.0. No code used framework
  `Decimal::round` directly.
- **SQLite writable transactions use `BEGIN IMMEDIATE`**; `queue:clear`
  confirms in production; non-form multipart bodies fall under
  `LimitBody`; query-builder `first_or_fail`/`find_or_fail` return 404
  (rupirate-sluggable uses `first_or_fail` — a 404 for a missing row is
  the intended outcome there). No code change; the full test run is the
  proof for the transaction change.
- **Auth events now exist** (`laravel::auth::events`). rupirate-
  suspicious-login's doc said "There is no framework login event in
  Laravel Rust 0.3"; corrected in
  `rupirate-suspicious-login/src/suspicious_login.rs` to say 0.4.0 added
  them but the package does not subscribe yet. Subscribing is a feature
  decision for that package, not done here — flagged as an opportunity.

## Pins touched

- 108 pin lines across 55 `Cargo.toml` files (2 each, except
  rupirate-geoip and rupirate-image with 1 each): activitylog, analytics,
  backup, captcha, cashier, codes, comments, csp, dompdf, excel, feed,
  ffmpeg, fortify, geoip, health, honeypot, horizon, image, impersonate,
  localization, mailbox, mailcoach-mailer, mailcoach-sdk, markdown, mcp,
  medialibrary, model-states, money, nestedset, newsletter, og-image,
  passkeys, passport, pdf, permission, phone, pulse, push-notifications,
  query-builder, response-cache, sanctum, scramble, settings,
  site-search, sitemap, sluggable, smtp, socialite-providers, sortable,
  suspicious-login, tags, tenancy, translatable, webhook-client,
  webhook-server (all `rupirate-` prefixed).
- No `laravel-rust-*` sub-crate pins exist in any manifest (only the
  facade crate is depended on; sub-crates come in exactly pinned by it).
- The facade (`rupirate/Cargo.toml`) has no laravel-rust pin and no
  framework-version mention in its docs; untouched. Facade socialite
  wiring untouched (rebuild track owns it; socialite's own two pin lines
  are already 0.4 from that track, giving 56 pinning crates / 110 pin
  lines workspace-wide).
- `Cargo.lock` updated by cargo resolution: `laravel-rust` and all
  `laravel-rust-*` sub-crates at 0.4.0. Note the lockfile diff against
  HEAD also carries other pre-ship tracks' changes; this track only
  caused the laravel-rust 0.3.0 -> 0.4.0 resolution.
- The 13 framework-free crates are untouched. That includes rupirate-spatie-image, which a separate track is renaming (new direct name, descriptions scrubbed); it has no laravel-rust pin, and this track did not edit its name or docs. If the renamed crate gains a pin, the rename track preserves 0.4.

## Proof

- `cargo check --workspace --all-targets -j 2 --offline`
  (CARGO_PROFILE_DEV_DEBUG=0): **passes** for all 70 members including
  socialite, after the two fixes above. First run failed only on
  rupirate-sanctum (E0053); second run failed only on rupirate-phone
  (`InputValue::String`, the other three InputValue crates had not been
  reached yet); third run (`--keep-going`) is clean with no errors.
- Tests: the five crates whose code changed for 0.4 (rupirate-sanctum,
  -captcha, -money, -phone, -honeypot) pass in full:
  `cargo test -p rupirate-sanctum -p rupirate-captcha -p rupirate-money
  -p rupirate-phone -p rupirate-honeypot --offline --no-fail-fast -j 2`
  — 21 suites, 170 passed, 0 failed, 12 ignored (doctests included).
  A 55-crate test run was attempted twice and was cut off by the shared
  build directory hitting disk quota / being cleaned by parallel tracks
  before any test suite ran (compile only, no failures observed); the
  full-tests track reruns everything on 0.4 regardless, and its counts
  are the ones to ship on.
- `rustfmt --check` clean on every `.rs` file this track edited.

## Docs updated

- `~/workspace/laravel-rust/REFERENCE.md` moved to 0.4.0: header and
  version-covered line, the three `laravel-rust = { version = "0.4" }`
  snippets, in-place corrections (validation choice rules, `str::Ulid`,
  `RequestGuard::user` `&mut Request`), a new §23 "0.4.0" subsection
  listing every breaking/behavioral change above with source evidence
  (including the three undocumented breaks), "still true" items
  re-verified against 0.4.0 (forward-only migrations with new line
  numbers; redis feature), and the unverified-detail caveat carried
  forward. Historical 0.2.0/0.3.0 entries left as history.
- Crate docs/comments naming laravel-rust 0.3, each claim re-verified
  against installed 0.4.0 source before updating:
  - `rupirate-scramble/DOCUMENTATION.md` — `Rule` still has no public
    introspection in 0.4.0 (fields private, no getters).
  - `rupirate-mailcoach-mailer/DOCUMENTATION.md` — `Rejection`/`Refused`
    still not publicly exported in 0.4.0.
  - `rupirate-tenancy/DOCUMENTATION.md` — rollback still blocked in
    0.4.0; migrator/migration/command line numbers updated
    (`migrate()` 253, `ran()` 267, `has_run()` 235, `load_schema()` 241,
    `Migration` 155, `Step` 174; commands still at 136/160/277).
  - `rupirate-passport/README.md`, `DOCUMENTATION.md`,
    `src/mtls.rs`, `src/saml.rs` — mTLS peer certificate still not
    exposed and no SAML/XMLDSig in 0.4.0 (searched all
    `laravel-rust-*-0.4.0` sources; only outbound `ssl_client_cert`).
  - `rupirate-webhook-server/src/hmac.rs`,
    `rupirate-webhook-client/src/hmac.rs` — `laravel::crypt::hmac` still
    `#[doc(hidden)]` in 0.4.0. (Comment only; the webhook DX code in
    those crates was not touched.)
  - `rupirate-sanctum/DOCUMENTATION.md` — "Laravel Rust 0.4.0 has
    session auth and the `RequestGuard` pattern".
  - `rupirate-health`, `rupirate-horizon`, `rupirate-pulse`,
    `rupirate-tenancy` `src/provider.rs` — stale "Laravel Rust 0.3:
    `migrations!` is module-level" comments de-versioned.
  - `rupirate-money/src/rounding.rs` and
    `rupirate-suspicious-login/src/suspicious_login.rs` — see behavioral
    notes above.
- Root `README.md` and facade docs name no framework version; no change.
- Intentional leftovers: historical mentions in CHANGELOGs, completion/
  audit/pre-ship reports, and the 0.2.0/0.3.0 move reports (history, not
  install guidance). A grep of all crate `src/`, `tests/`, README and
  DOCUMENTATION files plus root/facade docs finds no remaining
  `laravel-rust 0.3` / `Laravel Rust 0.3` mention.

## Semver impact (for the semver track — no versions changed here)

Requiring `laravel-rust = "0.4"` instead of `"0.3"` is a breaking change
for downstream users: an application still on framework 0.3 cannot take
any of the 56 pinning crates' new releases, so under 0.x semver each
needs at least a minor bump, never a patch.

During this move, four pinning crates sat at patch-level prepared
versions and needed raising; the semver track raised all four while this
track ran, so as of this report **no pinning crate is patch-only**:

- rupirate-dompdf, rupirate-honeypot, rupirate-sitemap: 0.2.2 -> 0.3.0,
  changelog entries naming the 0.4 requirement.
- rupirate-og-image: was still at the published 0.2.1 when this track
  swept the pins; since raised to 0.3.0 with a changelog entry naming
  the 0.4 requirement, and the facade requirement moved to `"0.3"`.

Every pinning crate now sits at an `x.y.0` prepared version (new crates
at 0.1.0; existing crates at their next minor). The facade itself (0.4.0) has no direct laravel-rust
requirement, but its features pull the pinning crates, so facade users
on framework 0.3 are equally blocked — already covered by its minor bump
from 0.3.1.

## Leftovers and flags

- **Real-app smoke must rerun on 0.4.** `~/workspace/rupirate-pre-ship-app`
  still pins `laravel-rust = { version = "0.3", features =
  ["database-postgres"] }` (Cargo.toml line 16, with a comment saying the
  packages target 0.3). That app is outside this track's workspace and
  was not edited; the integration step must bump it to 0.4 and rerun the
  smoke (login/permissions/tenancy/passkeys) before the ship decision.
- rupirate-suspicious-login could now subscribe to framework auth events
  instead of requiring manual calls; not done (feature decision).
- Downstream apps upgrading with these packages owe the framework's own
  migrations where applicable (lowercase stored ULID keys; remembered
  users sign in again). No rupirate package stores ULID keys or
  remember-me cookies itself.
- Held group (naming/overlap audit, hold received after the pin sweep):
  image/spatie-image, socialite/socialite-providers,
  excel/simple-excel/spreadsheet-ods, dompdf/pdf/browsershot. Pin state
  left exactly as found after the sweep, nothing reverted, no further
  edits in those crates by this track: rupirate-image (1 pin),
  rupirate-socialite-providers (2), rupirate-excel (2), rupirate-dompdf
  (2) and rupirate-pdf (2) were already bumped to 0.4 by the sweep;
  rupirate-socialite's pins are 0.4 from the rebuild track;
  rupirate-spatie-image, rupirate-simple-excel, rupirate-spreadsheet-ods
  and rupirate-browsershot are framework-free and have no pin.
- Working tree left uncommitted, on top of other pre-ship tracks'
  uncommitted changes. Files changed by this track: the 55 `Cargo.toml`
  files listed above, `Cargo.lock` (resolution), the code/doc files
  named in the breaks and docs sections, `~/workspace/laravel-rust/
  REFERENCE.md`, and this report.
