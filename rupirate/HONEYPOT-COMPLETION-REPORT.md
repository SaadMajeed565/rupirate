# rupirate-honeypot — Completion Report

Package #5 of the Phase 2 publish program. Upstream is
`spatie/laravel-honeypot` (PHP), cross-checked against Spatie's own Rust
port. Full feature comparison is in `HONEYPOT-FEATURES-REPORT.md`.

## Verdict

- **Production ready: YES.** 41 tests pass, 0 fail. Clippy 0 warnings.
  `cargo fmt --check` clean. `cargo publish --dry-run` passes.
  Testbed still builds with `cargo check`.
- **Rich featured: YES.** No gaps remain against upstream. The two
  deliberate differences (422 default instead of blank page, HMAC
  instead of encryption) and the one middleware-scope limitation are
  documented in the features report and in the docs.
- **Clean docs: YES.** README is 85 lines (spec: 80-150).
  DOCUMENTATION.md is a full Laravel-docs-style guide. 0 em-dashes,
  0 testbed mentions, no HTML anchors, every TOC link verified
  against a real heading. Install snippets say 0.1.0.

## Evidence

- Tests: 19 unit + 12 integration + 10 red-team = **41 passed,
  0 failed**. Re-run 3 times in a row, stable.
- Clippy: `cargo clippy --all-targets` reports **0 warnings**.
- Format: `cargo fmt --check` clean.
- Publish: `cargo publish --dry-run` passes (with `--allow-dirty`,
  because the tree is uncommitted until this report lands).
- Testbed: `cargo check` in `~/workspace/rupirate-testbed` passes.
- Audit: workspace `cargo audit` shows 5 vulnerabilities, none in
  this crate's tree except `serde_json 1.0.154` (RUSTSEC-2026-0649,
  RUSTSEC-2026-0650). Both are **not reachable** here: they need
  `serde_json::from_str::<Value>` on attacker text, or `RawValue`
  deserialization. This crate never calls `from_str` on request
  bodies (the framework parses bodies with its own parser) and never
  uses `RawValue`. The fix (serde_json >= 1.0.157) is a workspace-wide
  lockfile bump, outside this package's scope; flagged for the
  program, not done here.

## What the loop found and fixed

Seven security/correctness issues (S1-S7) and nine feature gaps
(F1-F9), all in `HONEYPOT-FEATURES-REPORT.md`. The three that matter
most:

1. The per-process secret was time-plus-pid and guessable (S1). It is
   now 32 OS-random bytes via `getrandom`.
2. Randomized field names did not exist (F1). Every render now gets a
   fresh trap name bound into the signed token, statelessly.
3. The middleware rejected legitimate JSON submissions that had any
   nested field (S4). It now reads the body as values and checks only
   the two protection fields.

The red-team pass (`tests/redteam.rs`, 10 tests) attacks the crate as
a bot would: forged tokens, swapped fields, huge tokens, replay,
case-mismatch trap names, empty-key forgery, duplicate trap fields,
query-string token smuggling, and a real event listener. All green.
Two red-team findings are pinned as documented behavior, not bugs:
tokens are replayable within their lifetime (stateless by design),
and duplicate form fields resolve last-wins in the framework.

## Breaking changes (pre-publish)

This crate was never published, so these break only the local
pre-release state. They are flagged here anyway:

- Env renames to match upstream: `HONEYPOT_FIELD` becomes
  `HONEYPOT_NAME`, `HONEYPOT_MIN_SECONDS` becomes `HONEYPOT_SECONDS`,
  `HONEYPOT_TIME_FIELD` becomes `HONEYPOT_VALID_FROM`.
- Minimum age default changes `3` to `1` second, matching upstream.
- `HoneypotConfig` gained four fields (`required`, `randomize`,
  `check_timing`, `scope`). Struct literals need `..Default::default()`.
- `HoneypotError` gained `MissingField` and `InvalidConfiguration`
  variants (additive).
- The middleware now answers spam with a generic message instead of
  the `HoneypotError` text, so bots learn nothing about which check
  caught them.

## Design decisions (mine, not the user's)

- HMAC-SHA256 instead of the framework encrypter: the token needs
  integrity, not confidentiality, and a secret rotation is a plain
  config change.
- Randomized names bound into the token instead of the session:
  stateless, no session needed.
- `validate_honeypot` keeps the `422` default; the blank-page
  upstream default is one responder away.
- `required` defaults to true (Rust port), not false (PHP).
- `Honeypot::new` panics on invalid field names so a misconfigured
  app fails at boot; `try_new` returns the error for callers who
  want to handle it.
- `RedirectBackResponder` uses `303`, matching the Rust port.

## Limitations (also in the docs)

- Tokens are stateless and replayable within their lifetime. Use CSRF
  protection and throttling alongside the honeypot.
- A token only validates cross-server when servers share
  `HONEYPOT_SECRET`, and server clocks must agree.
- With `required` false, a submission carrying a randomized trap
  field but no token is treated as having no honeypot fields (the
  trap name is only known from the token).
- The middleware validates with the configured scope. Per-form scopes
  need manual validation in the handler.

## Unsure behaviors (for the user to verify)

- The `min_seconds` default of `1` matches upstream, but a fast
  autofill-and-submit human can beat 1 second on a short form. The
  previous default of `3` was stricter but risked more false
  positives. Kept at `1` for upstream parity.
- The Inertia example in DOCUMENTATION.md shows `honeypot.fields()`
  as a page prop. The `fields()` method itself is tested; the
  Inertia wiring is standard framework usage, not exercised by a
  live Inertia test in this crate.
- `RedirectBackResponder` falls back to the application URL (`/`)
  when there is no `Referer` and no session previous URL. That is
  the framework's `Redirect::back()` behavior.

## Files changed (this crate only)

- `Cargo.toml`: `getrandom 0.4` added; `minijinja` feature enabled
  on the framework dependency.
- `src/config.rs`: four new settings, upstream env names, docs.
- `src/honeypot.rs`: rewritten checker (randomized names, scopes,
  `required` / `check_timing`, value-aware validation, `Fields`,
  config validation, CSPRNG secret).
- `src/middleware.rs`: value-based body reading, `OPTIONS` skipped,
  `protect_against_spam`, event dispatch.
- `src/provider.rs`: one shared instance, MiniJinja helper.
- `src/responder.rs`, `src/event.rs`, `src/rule.rs`: new.
- `src/lib.rs`: new exports.
- `tests/package.rs`: 12 integration tests. `tests/redteam.rs`: 10
  hostile tests. `resources/views/honeypot-form.html`: MiniJinja
  test fixture (not shipped; not in the `include` list).
- `README.md`, `DOCUMENTATION.md` (new), `CHANGELOG.md`: rewritten
  to the two-file spec.

## Honest caveats

- The crate has never run in a real app.
- The audit was mine, not independent.
- The design defaults above are mine, not the user's.
- Database proofs do not apply (this crate has no database), and
  Redis was never tested live.
- `Cargo.lock` is left uncommitted (workspace convention); the
  `getrandom` edge it gains is auto-regenerable.

## Ship state

- NOT published to crates.io. NOT pushed to GitHub. Local commit
  follows this report.
- Version stays 0.1.0 (first publish).

## Phase A finisher pass, 0.2.2 (2026-12-15, local only)

Partial work re-audited and finished: `try_with_scope`,
`HoneypotFields` / `RejectSpamResponder` aliases, 16-byte secret
minimum, impossible-timing boot failure, trap-field-bound tokens,
canonical signatures, oversized-token refusal, trap-shape scan when
timing is off, escaped `Fields::html`. Tests: 28 unit + 12 package +
10 redteam, green in an isolated copy; facade feature compiles.
Not published, not pushed, no commit.
