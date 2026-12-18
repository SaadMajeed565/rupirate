# Pre-ship verification: rupirate-socialite provider trait mismatch

Date: 2026-12-17. Verification only; no package/facade files edited by this
track, nothing rebuilt, removed, published, or pushed by this track.

Decision path during verification: the user first ordered "then remove this
from facade" (a separate track executed removal from facade 0.4.0, registry
69 -> 68, no yank of 0.2.2), then reversed: socialite goes back into the
facade, and a rebuild track will fix the provider against laravel-rust 0.4
and rewire the facade to 69 rows. This file is the confirmation/root-cause
record; options are brief and historical.

## Verdict: CONFIRMED

`rupirate_socialite::SocialiteServiceProvider` (crates.io
`rupirate-socialite` 0.2.2, the frozen crate) does not satisfy
`laravel::foundation::ServiceProvider` from laravel-rust 0.3.0, so the
documented registration idiom fails to compile in a laravel-rust 0.3 app.
The same holds against 0.4.0 by construction (see below). Other rupirate
providers compiled against the current framework register fine (control
below), so the defect is isolated to socialite 0.2.2.

## Exact reproduction

Scratch crate at `~/workspace/.tmpdir/socialite-verify` (own target dir,
offline, `-j 2`, `CARGO_PROFILE_DEV_DEBUG=0`):

```toml
[dependencies]
laravel-rust = { version = "=0.3.0", default-features = false }
rupirate-socialite = { version = "=0.2.2" }
rupirate-socialite-providers = { path = "control-socialite-providers", features = ["facebook"] }
```

```rust
// src/bin/socialite_provider.rs
use laravel::Application;
fn main() {
    let _app = Application::configure()
        .with_providers(|providers| {
            providers.add(rupirate_socialite::SocialiteServiceProvider);
        })
        .create();
}
```

`cargo check --offline -j 2 --bin socialite_provider` -> exit 101:

```text
error[E0277]: the trait bound `SocialiteServiceProvider: ServiceProvider` is not satisfied
   --> src/bin/socialite_provider.rs:5:27
    |
  5 |             providers.add(rupirate_socialite::SocialiteServiceProvider);
    |                       --- ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ the trait `ServiceProvider` is not implemented for `SocialiteServiceProvider`
    |                       |
    |                       required by a bound introduced by this call
    |
note: there are multiple different versions of crate `laravel` in the dependency graph
   --> .../laravel-rust-0.3.0/src/foundation/provider.rs:66:1
    |
 66 | pub trait ServiceProvider: Send + Sync + 'static {
    | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ this is the expected trait
    |
   ::: .../laravel-rust-0.1.6/src/foundation/provider.rs:66:1
    |
 66 | pub trait ServiceProvider: Send + Sync + 'static {
    | ------------------------------------------------ this is the found trait
note: required by a bound in `Providers::add`
   --> .../laravel-rust-0.3.0/src/foundation/provider.rs:192:19
    |
192 |     pub fn add<P: ServiceProvider>(&mut self, provider: P) -> &mut Self {
    |                   ^^^^^^^^^^^^^^^ required by this bound in `Providers::add`
```

This is the exact idiom socialite 0.2.2's own README and lib.rs doctest
document (`providers.add(SocialiteServiceProvider)`), so the crate as
published cannot be installed as documented into a 0.3 (or 0.4) app.

## Root cause evidence

- Socialite 0.2.2 source is in the local cargo registry cache
  (`~/.cargo/registry/src/index.crates.io-*/rupirate-socialite-0.2.2/`).
  Its `Cargo.toml.orig` requires `laravel-rust = { version = "0.1",
  default-features = false }` (both `[dependencies]` and
  `[dev-dependencies]`). A `0.1` caret requirement resolves to the newest
  0.1.x, i.e. laravel-rust **0.1.6**, never 0.2/0.3/0.4. It was never moved
  off the 0.1 line: the 0.2.0 move report already noted "socialite 0.2.2 ->
  0.3.0 if ever re-shipped (removed locally)"
  (`LARAVEL-RUST-0.2.0-MOVE-REPORT.md:106`), and every later move left it
  frozen because the local crate was removed after the necessity review.
- Its provider (`src/provider.rs:3,29`) does
  `use laravel::foundation::ServiceProvider;` and
  `impl ServiceProvider for SocialiteServiceProvider` — i.e. it implements
  **laravel-rust 0.1.6's** trait. In Rust, traits from two versions of the
  same crate in one dependency graph are different traits, even when
  identically shaped.
- The trait shape barely changed: `foundation/provider.rs` is identical
  between 0.1.6 and 0.3.0 except a test route count (diff verified), and
  `Providers::add<P: ServiceProvider>` is the same signature. So this is
  purely a version-identity mismatch, not an API redesign socialite failed
  to follow. That is also why nothing caught it: the facade only
  re-exports the crate, and re-exporting never checks the provider bound.
- Dependency graph proof: the scratch `Cargo.lock` contains both
  `laravel-rust 0.1.6` (pulled by socialite) and `laravel-rust 0.3.0`
  (the app/control), and the compiler note names both. The workspace
  `Cargo.lock` likewise carried both 0.1.6 and 0.3.0 while socialite was
  wired into the facade.
- How it shipped: facade 0.2.1 added socialite as the 38th module; facade
  0.3.0 ("Facade for the laravel-rust 0.3 line") re-pinned all other
  modules and left "socialite unchanged at 0.2.2" (facade CHANGELOG), and
  0.3.1 kept it. So facade 0.3.1 users on laravel-rust 0.3 already hit
  this error today; it is not new in prepared 0.4.0. At verification start,
  facade 0.4.0 wired it as
  `rupirate-socialite = { version = "0.2.2", optional = true }` (the only
  facade dependency with no local `path`), feature
  `socialite = ["dep:rupirate-socialite"]`,
  `pub use rupirate_socialite as socialite;` in `src/lib.rs`, and registry
  row `local: false, version: "0.2.2", version_req: "0.2.2"` — the one
  crates.io-only row of 69 (`PROGRAM-FINAL-REPORT.md`: 37 existing local +
  socialite 0.2.2 frozen + 31 new).

## Control: another rupirate provider registers fine

`src/bin/control.rs`, same scratch crate, same laravel-rust =0.3.0:

```rust
providers.add(rupirate_socialite_providers::SocialiteProvidersServiceProvider);
```

`cargo check --offline -j 2 --bin control` -> **exit 0**
(`Finished dev profile`). Note on method: the workspace moved its pins
from laravel-rust 0.3 to 0.4 mid-verification (and the facade socialite
removal landed mid-build), so the control used a scratch copy of
`rupirate-socialite-providers` with only its laravel-rust pin set back to
`=0.3.0`; provider source untouched. An earlier scratch build also
compiled `rupirate-sanctum` 0.5.0 (then still on the 0.3 pin) cleanly in
the same graph. Conclusion: the registration idiom and the 0.3 trait are
fine; only socialite's stale framework pin breaks.

## Facade feature / direct use: compiles, but does not work as a package

- The facade `socialite` feature itself compiles: it is a plain re-export,
  and `PROGRAM-FINAL-REPORT.md` records
  `cargo check -p rupirate --all-features` clean with all 69 features.
  Nothing in the facade checks the provider bound, which is how a broken
  provider shipped inside a green facade.
- Direct use without the provider also compiles. `src/bin/socialite_direct.rs`
  (`Socialite::new(SocialiteConfig { routes: false, .. })`,
  `routes_enabled()`, `Socialite::drivers()`) -> **exit 0**.
- But there is **no functional workaround** in a 0.3/0.4 app:
  - Manual registration cannot reuse the provider: its `config`/`register`
    are methods of the 0.1.6 trait taking 0.1.6 `Config`/`Registrar`
    types; there is no way to hand them a 0.3 `Registrar`.
  - Replicating `register` by hand in an app-owned 0.3 provider fails at
    the next type boundary: the Facebook driver implements 0.1.6's
    `laravel::auth::social::Driver`, so 0.3's `app.social().extend(..)`
    cannot accept it; the route handlers in `src/http.rs` take 0.1.6
    `Inject`/`Params`/`Session` types; `SocialiteConfig` derives 0.1.6's
    `Section`.
  - Even the compiling direct API is a dead end at runtime: `Socialite`'s
    `driver`/`redirect`/`user` call 0.1.6's `laravel::auth::social`
    functions, which operate on that crate version's session/container
    state, not the 0.3 app's. (Compile-proven; runtime non-integration is
    by type/state identity, not separately run.)
  - The only app where 0.2.2 works as documented is a laravel-rust 0.1.x
    app. On 0.2+ the provider is simply unusable; Google/GitHub/Microsoft
    login must come from the framework's built-in social login, and extra
    drivers from `rupirate-socialite-providers`.

## laravel-rust 0.4.0 bearing

0.4.0 is in the local registry cache. Its `ServiceProvider` trait
(`foundation/provider.rs:69`) adds one defaulted method,
`fn providers(&self, providers: &mut Providers)`, and `Providers::add`
keeps the same bound (line 238). A defaulted addition does not rescue
socialite: its impl is still for 0.1.6's trait, a different trait from
0.4.0's, so the identical E0277 occurs against 0.4. Conversely, the
rebuild is not made harder by 0.4: an impl written for 0.3's trait needs
no change for 0.4's (the new method has a default), so rebuilding
directly against 0.4 — the chosen path — costs the same as rebuilding
against 0.3 would have. No 0.4 move was started by this track.

## Options (brief, historical; decision already made)

Decision path: remove from facade (ordered, executed by another track)
-> reversed to restore + rebuild against laravel-rust 0.4, facade back to
69 rows (rebuild track). Costs as assessed at verification time:

- **(a) Rebuild socialite against current laravel-rust + publish fix —
  CHOSEN (against 0.4).** Source exists only as the published 0.2.2 in
  the registry cache (553 lines of `src/`: config 26, drivers 6+116,
  http 156, lib 54, provider 60, socialite 135) plus
  `SOCIALITE-AUDIT.md` / `SOCIALITE-COMPLETION-REPORT.md` in the workspace;
  no local crate dir. Scope: restore the crate locally, bump the
  laravel-rust pin `0.1` -> `0.4`, fix whatever framework API drift
  0.1.6 -> 0.4 surfaces across those files (provider/config/driver/http
  all touch framework types), re-run its tests (7 at last record) plus
  the package loop (clippy/fmt/publish dry-run, two-file docs — 0.2.2
  shipped README only in the crate include list), publish as a breaking
  minor (0.3.0, per the 0.2.0 move report's own note; a `0.2.3` patch
  would hide that the framework requirement jumps three minor lines),
  then facade pin `0.2.2` -> `0.3`, registry row version/version_req,
  facade README/DOCUMENTATION/CHANGELOG version mentions. Necessity
  contradiction to state plainly: this revives the one package that
  failed the necessity test (framework social login covers
  Google/GitHub/Microsoft; `PACKAGE-NECESSITY-REPORT.md` BORDERLINE,
  `NEW-PACKAGES-LIST.md` "FAIL as a clone") — what the rebuild buys is
  the Socialite-style API, ready-made `/auth` routes, nonce/throttle/
  audit layer, and a Facebook driver that duplicates the one now in
  socialite-providers. That is the user's call and it is made; the
  rebuild track should not re-litigate it, but the docs should not claim
  a framework gap that does not exist.
- **(b) Drop socialite from facade 0.4.0 — ordered, then reversed.**
  Would have been: delete the dep/feature/module/registry row (69 -> 68),
  update facade README/DOCUMENTATION/CHANGELOG, root README counts, CLI
  registry tests; point users to framework login + socialite-providers.
  User-facing break: `rupirate::socialite` and the `socialite` feature
  disappear in 0.4.0 (already a breaking facade release); the 0.2.2 crate
  itself stays on crates.io unyanked so facade 0.3.1 resolution does not
  break. Cheapest option, and consistent with the necessity verdict, but
  superseded.
- **(c) Keep frozen + document the broken provider — rejected by events.**
  Would have meant shipping facade 0.4.0 advertising a module whose
  documented install step does not compile, with warnings in facade
  README/DOCUMENTATION/lib.rs docs and the registry description. Risk:
  every user who enables the feature and follows the docs hits E0277;
  docs.rs would show the broken example; the CLI would keep offering
  `socialite` as installable. Not defensible for a pre-ship gate whose
  whole point is that gaps are the headline.

## Recommendation

The chosen path (a) is sound provided the rebuild is treated as a real
package revival, not a pin bump: restore source, move to laravel-rust
0.4, re-run the full loop (tests, clippy, fmt, publish dry-run, docs to
the two-file spec), publish 0.3.0 before the facade (facade dry-run
cannot pass until its deps exist at the pinned line), and add one
regression guard this incident proves is missing: a compile check that
actually registers each facade module's provider against the current
framework trait, since re-export-only checks (`--all-features`) passed
while the provider was broken across two facade releases (0.3.0, 0.3.1).
Until 0.3.0 is published, facade 0.3.1's `socialite` feature remains
broken for laravel-rust 0.3 users; nothing in this track changed that.
