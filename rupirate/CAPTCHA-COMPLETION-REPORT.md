# rupirate-captcha completion report

Date: 2026-12-15. Version 0.1.0, built in tree, not published, not pushed, no commits.

## Necessity evidence (installed laravel-rust 0.3.0 source)

Re-checked against `~/.cargo/registry/src/index.crates.io-*/laravel-rust*-0.3.0`
(22 crates), not docs:

- `grep -ri "captcha|recaptcha|turnstile|hcaptcha"` over all framework
  `src/`: 0 hits. No bot-check verification of any kind.
- The framework pieces this package builds on, verified in source: the HTTP
  client (`laravel-rust-client-0.3.0/src/http/client.rs`, `post` /
  `PendingRequest::form` / `timeout` / `redact_url`, `client::fake()` for
  tests), validation rules (`laravel::validation::ValidationRule`, same shape
  as rupirate-phone's `PhoneRule`), and middleware (`laravel::http::middleware`,
  same shape as rupirate-honeypot). Honeypot is a different, invisible trap;
  explicit challenges were uncovered.
- Provider-pattern rule applied: ONE crate, feature-gated drivers
  (`recaptcha`, `turnstile`, `hcaptcha`, all default-on), one verification
  API, provider escape hatches only where providers genuinely differ
  (Turnstile idempotency key, hCaptcha site-key binding, reCAPTCHA v3
  score/action semantics).

Verdict: PASS stands. Built.

## API shape (one concept per type)

- `Captcha` (`src/captcha.rs`): the configured service. `from_config`,
  `verify`, `verify_with_policy`, `provider_name`, `response_field`.
- Drivers (`src/providers/`): `Recaptcha`, `Turnstile`, `Hcaptcha`, one class
  each behind its Cargo feature, implementing public `CaptchaProvider` trait
  (`name`, `response_field`, `verify`). Each owns its fixed endpoint constant,
  form fields, and response-field name; shared `DriverCore` owns token
  validation, the call, strict answer parsing, and policy checks so no driver
  can be the lenient one.
- `VerificationPolicy` (`src/verification.rs`): expected hostname (exact,
  case-insensitive, trailing dot ignored), expected action (exact), minimum
  score in permille. A required value the provider did not return is a
  mismatch, so a v2 token under a v3 policy fails closed.
- `VerificationRequest`: token, optional remote IP, optional idempotency key.
- `CaptchaRule` (`src/rule.rs`): validation rule, generic failure message,
  optional per-route policy.
- `verify_captcha` middleware (`src/middleware.rs`): reads the provider's
  response field from the body, forwards request IP, 422 generic refusal,
  safe methods skipped, unconfigured service refuses everything.
- `SecretKey` (`src/secret.rs`): redacted `Debug`, no `Display`, crate-private
  accessor only.
- Transport (`src/transport.rs`): `CaptchaTransport` trait,
  `FrameworkTransport` (framework HTTP client, no redirects, no retries,
  redacted URL, timeout, 64 KiB response cap), `CaptchaFake` recording fake.
- `CaptchaConfig` / `CaptchaServiceProvider`: `CAPTCHA_PROVIDER`,
  `CAPTCHA_SECRET`, `CAPTCHA_SITE_KEY`, `CAPTCHA_EXPECTED_HOSTNAME`,
  `CAPTCHA_EXPECTED_ACTION`, `CAPTCHA_MIN_SCORE`, `CAPTCHA_TIMEOUT_SECONDS`.
  Half-configuration fails boot; no provider boots and fails closed where used.

No new dependencies beyond `laravel-rust` (default-features off), `serde`,
`serde_json`, matching sibling shape.

## Hostile coverage

- Secret never leaks: errors carry no secret or token (asserted), `SecretKey`
  Debug is `SecretKey([redacted])`, recorded `ProviderCall` Debug redacts
  `secret` and `response` fields, framework client URL redaction on, provider
  error codes capped at 8 and sanitized to `[A-Za-z0-9_-]` before reaching an
  error message (script-tag code tested).
- Fail-closed: transport error/timeout (`Unavailable`), non-200 statuses
  including 301 (redirects never followed, so the secret cannot be bounced),
  malformed JSON, non-object JSON, missing/non-boolean `success`, string
  score, score outside 0..=1, and oversized bodies (cap enforced in driver
  core, so a custom transport cannot bypass it) all refuse.
- Junk tokens (empty, whitespace, control characters, 100k length) are
  refused before any network call; fake asserts zero calls made.
- Hostname policy is exact: `example.com.evil.com`, `sub.example.com`,
  `example.co`, and empty all fail an `example.com` policy.
- Replay/expiry: provider duplicate/timeout codes surface as `Rejected` with
  the code; no automatic retry anywhere (transport retry disabled); the one
  safe retry path, Turnstile idempotency key, is supported and documented.
- No SSRF surface: endpoints are fixed `&'static str` constants per driver,
  no configurable URL anywhere in config or API.
- App-level proof: test app with Turnstile config and middleware, framework
  `client::fake()` answering as the provider. Good token reaches handler,
  provider rejection is 422, missing token is 422. (First run failed because
  the test dropped the `HttpFake` guard; fixed by binding it, then green.
  That was a test bug, not a package bug.)

## Verification (where it ran)

Workspace tree (`~/workspace/rupirate`, shared target), `-j 2`, offline,
`CARGO_INCREMENTAL=0`. Heavy parallel-builder contention throughout (load
6-17 on 1.5 CPUs, workspace lock waits, one disk-quota failure, one linker
bus error) before the green run. Final run:

- `cargo test -p rupirate-money -p rupirate-captcha`: captcha 8 package tests
  + 7 redteam tests passed, 0 failed (money counts in its report).
- `cargo fmt` applied to both crates.
- Clippy and publish dry-run: see final message / addendum below.
- Feature-gating: drivers compile under default features; the
  feature-disabled config arm is cfg-gated so a single-driver build still
  refuses the other provider names at boot. A dedicated
  `--no-default-features --features turnstile` compile was not run under the
  contention; listed as a caveat, not claimed.

## Facade wiring spec (facade not edited, per instructions)

In `~/workspace/rupirate/rupirate/Cargo.toml`:

```toml
captcha = ["dep:rupirate-captcha"]
# and under [dependencies]:
rupirate-captcha = { version = "0.1.0", path = "../rupirate-captcha", optional = true }
```

Match the exact dependency style the facade already uses for sibling crates
(path + version, optional). Default features of the crate already enable all
three drivers, so the facade feature needs no driver sub-features unless the
user wants per-driver facade features later. In
`~/workspace/rupirate/rupirate/src/lib.rs`, following the existing module
pattern:

```rust
#[cfg(feature = "captcha")]
pub mod captcha {
    pub use rupirate_captcha::*;
}
```

No `all` feature. Default features unchanged.

## Caveats (honest)

- Own audit, not independent. Never run in a real app; app-level proof is the
  test-app middleware test with the framework HTTP fake.
- No live provider accounts: all provider answers in tests are offline fakes
  shaped like the documented siteverify APIs. No env-gated live test was
  added because there are no credentials to gate on; the first real
  verification against Google/Cloudflare/hCaptcha is unproven.
- Design defaults are mine, overridable: fail-closed everywhere including
  unconfigured, 5s timeout, 64 KiB response cap, 8 KiB token cap, permille
  scores, generic 422/rule messages, widget rendering left to views.
- Score comparison rounds provider scores to the nearest permille.
- Single-driver feature build not separately compiled (see above).
- Needs from user: ship approval (publish + push + facade wiring), provider
  test keys if a live verification proof is wanted before ship, and a call on
  whether facade should expose per-driver features.

## Addendum: clippy and packaging

- Clippy (`--all-targets`, both crates): clean, zero warnings after the
  money formatter fix noted in that report.
- `cargo package --list` verified the publish include list is complete
  (src including providers, README, DOCUMENTATION, CHANGELOG, LICENSE).
  A full publish dry-run is not claimed: `cargo publish --dry-run
  --offline` requires an HTTP request by design, and the packaging
  verify-compile queues behind the shared build lock under
  parallel-builder contention.
