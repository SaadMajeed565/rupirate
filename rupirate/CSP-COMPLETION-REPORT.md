# rupirate-csp — completion report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed) · **Upstream:** spatie/laravel-csp

## State found

Not started. Built fresh in this pass. Necessity (NEW-PACKAGES-LIST
#12): framework security middleware sends only X-Frame-Options +
nosniff (`laravel-rust-http-0.3.0/src/http/middleware/security.rs`)
and the view layer exposes a CSP nonce (`view/mod.rs`
`use_csp_nonce`/`csp_nonce`) but nothing emits a
Content-Security-Policy header. This package emits it and reuses
the framework nonce storage rather than forking it.

## Concept classes / API

- `CspPolicy` — directive builder: `basic()` preset, `add`/`try_add`
  (merge + dedupe, insertion order), `add_nonce_for`, `report_only`/
  `enforce`, `report_uri`, `report_to` + `reporting_endpoint`
  (Reporting-Endpoints header), `sandbox`, `trusted_types`,
  `require_trusted_types_for_script`, `remove`, `validate`,
  `header_name`/`header_value`.
- `Directive` — every CSP directive as an enum, incl. deprecated
  `prefetch-src`/`navigate-to`/`block-all-mixed-content`; knows
  which take sources, which are valueless, which accept nonces.
- `Source` — `Keyword`, `AnyHost`, `Host`, `Scheme`, `Hash`, `Nonce`;
  string-shaped sources validated at construction.
- `Keyword` — `'self'`, `'none'`, `'unsafe-inline'`, `'unsafe-eval'`,
  `'unsafe-hashes'`, `'strict-dynamic'`, `'report-sample'`,
  `'wasm-unsafe-eval'`, `'inline-speculation-rules'`.
- `Nonce` — fresh per request via framework `str::random(32)`
  (OS entropy, ~190 bits); `is_valid` shape check for handler-set
  nonces.
- `SandboxToken` — sandbox flags as an enum.
- `CspConfig` — `CSP_ENABLED`, `CSP_REPORT_ONLY`, `CSP_PRESET`
  (basic/none), `CSP_REPORT_URI`.
- `CspServiceProvider` — thin: builds the configured policy,
  registers it, bad preset/report URI fails the boot.
- Middleware: `add_csp_headers` (configured policy),
  `add_csp_policy(Arc<CspPolicy>)` (policy in code).

## Parity / adapted / blocked

Parity: policy builder with directives, nonce per request,
report-only, report-uri, basic preset, config-driven enable/report
switches. Beyond upstream: `report-to` + `Reporting-Endpoints`,
sandbox/Trusted Types directives, hash sources with strict shape,
typed keywords. Adapted: no env string for arbitrary directives
(policy is code); a policy header a handler set itself wins
(framework SecurityHeaders precedent); handler-set nonce is honored
in the header after a shape check, so header and page always agree.
Blocked: nothing. Receiving/storing violation reports is the app's
job (documented).

## Fixes in the second audit (2026-12-15)

- Header injection through the public enum variants:
  `Source::Host("x; script-src *")` skipped `Source::host`
  validation entirely. The builder now re-validates every source
  in `try_add` and `validate`, and a nonce supplied to
  `header_value` is shape-checked before rendering.
- `'none'` combined with other sources is refused (browsers
  ignore it there, silently widening the policy); duplicates
  inside the first `add` drop; sandbox/trusted-types tokens dedupe.
- Host ports are strict (single colon, real `u16` or `*`),
  bracketed IPv6 hosts are allowed, hash padding must trail.
- A policy with reporting endpoints but no directives no longer
  sends an empty CSP header; a handler-set policy still receives
  the `Reporting-Endpoints` header.
- Bad preset/report URI fail the boot even when `CSP_ENABLED=false`.
- Docs blob URLs had a doubled `rupirate/rupirate-csp` segment;
  fixed to the absolute single-segment form.

## Hostile tests

26 green (11 package + 15 redteam), clippy `--all-targets` clean,
`cargo fmt` clean. Hostile coverage: header injection through host
sources (directive breakout, CRLF header split, quoted keywords,
userinfo, bare `*`), schemes, hashes (length/charset/injection),
report URIs (protocol-relative, `javascript:`, CRLF), report-to
groups and endpoint names/URLs (quote breakout of
Reporting-Endpoints), trusted-types names; policy shapes browsers
ignore refused (nonce in img-src, sources on sandbox/report-uri,
sources on valueless directives, empty source list, dangling
report-to, nonce policy rendered without a nonce); 200 nonces all
unique and well-shaped; two requests never share a nonce; header
nonce equals the nonce the page saw; handler-chosen nonce honored;
injected nonce (`x'; script-src *`) never reaches the header;
cleared nonce still gets a header nonce; bad preset/report URI
fail the boot. Verified in an isolated target copy (shared target
lock queued behind other builders); identical sources.

## Docs

README 99 lines, DOCUMENTATION 247 lines, two-file spec,
facade-first examples (`rupirate::csp::`), absolute blob URLs,
0 em-dashes. CHANGELOG 0.1.0.

## Facade wiring needed (not done here)

In `rupirate/Cargo.toml`: optional dep
`rupirate-csp = { version = "0.1", path = "../rupirate-csp", optional = true }`
and feature `csp = ["dep:rupirate-csp"]`.
In `rupirate/src/lib.rs`:
`#[cfg(feature = "csp")] pub use rupirate_csp as csp;`
Docs already reference facade version `0.3` / feature `csp`.
Workspace member added in root `Cargo.toml`.

## Caveats

- The `basic` preset is a starting point; CDN hosts must be added,
  report-only first (documented).
- One policy per response; handler-set policy wins, never merged.
- Never run in a real app; audit was the builder's own, not
  independent. No database involved.
- No new dependencies: `laravel-rust` 0.3 with no features only
  (nonce randomness is the framework's), so no cargo-audit impact.
  `cargo package --list` could not run (registry lock contention);
  the include list matches shipped packages exactly.
- Nothing published or pushed; Cargo.lock untouched by this pass.
