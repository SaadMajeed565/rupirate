# Passport audit — Step A (audit) + Step A2 (red-team)

- **Crate:** `~/workspace/rupirate/rupirate-passport/` (`rupirate-passport` 0.1.0, OAuth2 authorization server on `laravel-rust` 0.1.4)
- **Auditor:** Panda, re-read from scratch. The whole crate was read line by line — every `src/` file, all 4 migrations, the authorize view, the full test file, README, CHANGELOG, and Cargo.toml (2,484 lines total). This report replaces the earlier subagent-written audit; every finding below was verified against the code I read myself.
- **Date:** 2026-12-03
- **Commit audited:** `1aa1a7b` ("Replace hand-rolled constant_time_eq with subtle in rupirate-passport") — the last commit that touched this crate; the working tree is clean. No code was changed by this audit.
- **Verification runs (mine, not inherited):** `cargo test -p rupirate-passport` — 6 lib unit tests + 12 integration tests pass, 0 failed; 6 doctests ignored. `cargo clippy -p rupirate-passport --all-targets` — clean, no warnings.
- **Framework verification (read the framework source myself):** `subtle` 2.6.1 slice compare, `laravel::str::random`, `#[validate(anyone)]`, MiniJinja autoescape, and `laravel::Error` Display — see "Framework facts verified" below. Two items the earlier audit left unverified are now settled: MiniJinja **does** escape the authorize page (R-L6 cleared), and the storage-error text question is narrowed but still needs a live probe (R-M2).
- **Background read (context only):** `~/workspace/rupirate/design-passport-auth.md` (M14 proposal, 687 lines), `~/workspace/rupirate/QA-REPORT.md` (M3 fixed, M14 confirmed-not-fixed, L5 fixed), `~/workspace/rupirate/FIX-REPORT.md`.
- **Conventions:** every finding cites `file:line`. Anything not verified by reading code or running a test is marked **unverified**. Severity is impact × likelihood in this crate as written, not in a hypothetical hardened deployment.

## Summary — finding counts

| Section | Critical | High | Medium | Low | Total |
|---|---|---|---|---|---|
| Step A — audit (production readiness, quality, tests, docs) | 0 | 1 | 6 | 13 | 20 |
| Step A2 — red-team (attack traces) | 1 | 5 | 8 | 5 | 19 |
| **Total** | **1** | **6** | **14** | **18** | **39** |

Headline: the crate's basics are sound — tokens/codes/secrets are CSPRNG-generated and only SHA-256 hashes are stored, secret/PKCE comparison is genuinely constant-time via `subtle` 2.6.1, auth codes are single-use, refresh tokens rotate, and the `ClientRow` Debug leak (QA L5) is fixed. The one Critical and most Highs are all the already-known M14 cluster (refresh-reuse without family revocation, non-atomic rotation, PKCE-optional, session-fingerprint gap) plus two Highs: the revocation endpoint revokes any client's tokens with no authentication at all, and `plain` PKCE is accepted. No new Critical was found. Against the earlier audit this re-read adds three findings (A-L13, R-M7, R-M8), strengthens A-M6 (the whole authorize POST — client, redirect, scopes, challenge — is trusted from hidden form fields, not bound to the GET request that rendered the consent screen), and clears R-L6 (the authorize page is HTML-escaped by the framework — verified). The biggest non-security gap is test coverage: the scope middleware, the public-client flow, the `passport:token` command, and every negative path of the token lifecycle are untested.

## Framework facts verified (read the framework source, not assumed)

- **Constant-time compare is real.** `subtle-2.6.1/src/lib.rs:313-330`: the slice `ct_eq` short-circuits only on length mismatch and then examines every byte (`x &= ai.ct_eq(bi).unwrap_u8()`). The crate's wrapper (`src/passport.rs:38-40`) delegates to it, and both call sites (`src/passport.rs:296` secret hash, `src/passport.rs:396-401` PKCE) compare full-length values.
- **Randomness is real.** `laravel-rust-core-0.1.4/src/str/random.rs:23-52`: `random()` draws from `getrandom` with rejection sampling (limit 248, unbiased over the 62-char alphabet). Secrets are 40 chars (~238 bits), codes 40 chars, tokens 64 chars (~381 bits). `random()` panics on OS RNG failure (`try_random(...).expect(...)`) — see R-L4.
- **`#[validate(anyone)]` is authorization-only.** `laravel-rust-http-0.1.4/src/validation/mod.rs:569`: "lets any request submit the input" (and `:622`). It means "anyone may submit", not field validation. There are no field rules anywhere in this crate — see A-M1.
- **MiniJinja escapes the authorize page — R-L6 cleared.** `laravel-rust-http-0.1.4/src/view/jinja.rs:119-124`: the environment sets `AutoEscape::Html` for every template that is not plain text, and `authorize.html` is an HTML template; the formatter (`jinja.rs:500`) escapes string values. So `{{ client_name }}` and `{{ scope }}` in `resources/views/authorize.html:7-17` are HTML-escaped. A client named `<script>alert(1)</script>` renders as text, not markup. (A value explicitly marked safe would bypass this; the crate marks nothing safe.)
- **Storage-error text can carry internals — R-M2 narrowed, not cleared.** `laravel::Error`'s Display (`laravel-rust-core-0.1.4/src/error.rs:518-531`) writes the full context chain plus the inner message, and `message()` (`error.rs:562-585`) returns `error.to_string()` as-is for SQLite — the Postgres-only branch strips a trailing "at line N" suffix precisely because "it reads as a line of the query", which shows the framework's own authors know error text can carry query-adjacent content. Whether a forced DB failure's text contains SQL fragments or connection details is still **unverified** (needs a live probe); the plumbing provably echoes the framework error string into `error_description`.

---

## Step A — Audit findings

### High

**A-H1 — Security-critical paths have no tests at all.**
`tests/package.rs:1-410` covers 12 happy/near-happy paths; `src/passport.rs:708-744` and `src/models.rs:197-219` add 6 unit tests. Untested (verified by grepping the test files for the names — none appear):
- `require_passport_scope` (`src/middleware.rs:39-57`) — no test exercises it, in either allow or deny direction. A regression that made it always-allow would ship silently.
- The public-client flow: `create_public_client` (`src/passport.rs:237-267`) is never called in tests; no test exchanges a code for a public client, with or without PKCE.
- `passport:token` CLI (`src/commands.rs:63-94`) — never invoked in tests (only `passport:client` and `passport:purge` are, `tests/package.rs:386-410`).
- Negative token-lifecycle paths: code reuse, expired code, wrong-client code, redirect mismatch, missing/wrong PKCE verifier, PKCE `plain`, expired refresh token, refresh for another client, revoked client exchanging, `revoke_client` (`src/passport.rs:309-318`), `purge_expired` with actual rows (`src/passport.rs:640-678`), expired-token `validate_token`, cross-client introspection (the `active: false` branch, `src/http.rs:464-474`).
- `authorize_get` error branches (`src/http.rs:130-141`: unknown/revoked client, unregistered redirect, unsupported response type, invalid scope) and the deny-with-state path is tested but the allow-with-invalid-scope path is not.
- Config/env overrides (`src/config.rs:1-42`): no test sets `PASSPORT_PREFIX`, `PASSPORT_ROUTES=false`, or a lifetime env var.
- Concurrency: no test exchanges the same code / refresh token twice concurrently (the M14 race has no regression test even as a known-failing one).

### Medium

**A-M1 — No input validation or length caps on any untrusted input.**
`#[validate(anyone)]` on all three form structs (`src/http.rs:180-198`, `src/http.rs:254-274`, `src/http.rs:360-372`, `src/http.rs:414-425`) is authorization-only — verified in `laravel-rust-http-0.1.4/src/validation/mod.rs:569`, it means "any request may submit", not field validation. There are no field rules anywhere in the crate. Consequences, all verified by reading: `create_client`/`create_public_client` (`src/passport.rs:196-267`) accept an empty name, an empty `redirect_uris` list, duplicate URIs, URIs of any scheme, and unbounded-length strings; `create_auth_code` (`src/passport.rs:320-353`) stores an unbounded `code_challenge`/`code_challenge_method` verbatim; the token endpoint accepts unbounded `code`, `code_verifier`, `refresh_token`, `scope`, and `state` values. No `user_id` existence check exists on client/token creation either (`src/passport.rs:205-208`, `src/passport.rs:475-495`).

**A-M2 — Migrations have no indexes (except PKs) and no foreign keys.**
`database/migrations/2026_12_02_000001_create_oauth_clients_table.rs:1-20`, `..._000002_create_oauth_access_tokens_table.rs:1-20`, `..._000003_create_oauth_refresh_tokens_table.rs:1-15`, `..._000004_create_oauth_auth_codes_table.rs:1-22`. No index on `oauth_access_tokens.client_id`, `.user_id`, or `.expires_at`; none on `oauth_refresh_tokens.access_token_id` (used by the `revoke_token` cascade, `src/passport.rs:612-619`) or `oauth_auth_codes.client_id`. `purge_expired` (`src/passport.rs:640-678`) therefore full-scans three tables on every run. No FKs: deleting a client orphans its tokens/codes, and nothing enforces that a refresh token's `access_token_id` points at a live row (the `refresh()` "access token is gone" branch, `src/passport.rs:540-545`, exists precisely because orphans are possible). There is also no down/rollback migration — only the `migrate` function in each file.

**A-M3 — No audit logging anywhere in the crate.**
Grep for `log::`, `tracing::`, `println!`, `eprintln!`, `dbg!` across `src/` returns nothing (only doc examples). Token issuance, failed client authentication, code/refresh reuse attempts, revocations, and introspection are all invisible. This is good for leak-avoidance (nothing sensitive can be logged) but bad for incident response: the M14 refresh-reuse attack is undetectable in production because the "already used" failure (`src/passport.rs:522-526`) is never recorded anywhere.

**A-M4 — No rate limiting, lockout, or brute-force detection on the token endpoint.**
`src/provider.rs:46-52` registers `POST {prefix}/token`, `/revoke`, `/introspect` in the bare `routes` group with no middleware at all — no throttle, no lockout, no attempt counting. (Absence of a framework-provided default throttle is **unverified**; what is verified is that this crate applies none.) Per-attempt guessing of a 40-char secret / 64-char token is infeasible, so this is Medium, not High — but an attacker gets unlimited free attempts and no alarm fires.

**A-M5 — README omits security and operations guidance an OAuth server needs.**
`README.md:1-141` documents install, routes, config, usage, and commands, and honestly notes the fingerprint gap (`README.md:132-141`) and that PKCE `plain` is accepted (`README.md:125-127`). Missing: (a) TLS is never mentioned — nothing says the token endpoint and authorize screen must be HTTPS-only, or what breaks if they are not; (b) the `routes = false` manual-registration path (`README.md:29-31`) has no example, so an app that registers routes itself gets no instruction to add the `Authenticate` middleware the fingerprint note recommends; (c) no guidance on secret handling for `passport:client` output, token storage, or `passport:purge` scheduling (revoked/expired rows accumulate until someone runs it — `src/commands.rs:97-99`, `src/passport.rs:640-678`).

**A-M6 — `authorize_post` trusts the whole authorization request from hidden form fields; nothing binds it to the GET that rendered the consent screen.**
`src/http.rs:196-232`: the `client_id`, `redirect_uri`, `scope`, `code_challenge`, and `code_challenge_method` that end up in the issued code all come from the POSTed form's hidden fields (`resources/views/authorize.html:20-25`), not from the `GET /oauth/authorize` request that rendered the consent screen. The POST re-validates the redirect against the POSTed client's registered URIs (`src/http.rs:214-216`) and the scopes against the allow-list (`src/http.rs:232-237`), but it never checks that the POSTed client is the one the user saw, or that the scopes/challenge are the ones the client originally requested. A user (or script) submitting the form can therefore authorize a *different* client than the one shown on the consent screen, grant scopes the client never asked for, and substitute a different PKCE challenge from the one the client will verify against — the client then fails the exchange with a confusing `invalid_grant`. The resource owner is the party tampering, so impact is limited (Medium/Low boundary, rated Medium because the issued token can exceed the consent the client presented, and because the consent screen's client name is the only thing the user actually saw).

### Low

**A-L1 — CHANGELOG is stale.** `CHANGELOG.md:1-21` has only the 0.1.0 entry (2026-12-02). It does not record the QA L5 `ClientRow` Debug fix or the Phase 0.5 `subtle` replacement (commit `1aa1a7b`), so a reader cannot tell what changed after 0.1.0 or that the hand-rolled comparator is gone.

**A-L2 — Token-lifetime arithmetic can overflow/wrap on extreme config.** `src/passport.rs:328` (`(self.auth_code_minutes as i64) * 60`), `src/passport.rs:431-436` (`lifetime_minutes * 60` as `u64`, then `now_unix() + expires_in as i64`), `src/passport.rs:453` (`(self.refresh_token_minutes as i64) * 60`). A `u64` config value above `i64::MAX` wraps negative on the `as i64` cast; the `* 60` then panics in debug builds (overflow checks) and wraps in release, producing immediately-expired or far-future tokens, and `expires_in` (u64 arithmetic) can disagree with `expires_at` (i64 arithmetic). Host-controlled config only, defaults are sane — Low. No live repro was run (would need a scratch harness).

**A-L3 — `now_unix` silently returns 0 on a pre-epoch clock.** `src/passport.rs:17-22`: `.unwrap_or(0)`. A clock set before 1970 makes every token instantly expired and every code unusable, with no error surfaced. Low (operator error, fail-closed direction).

**A-L4 — Corrupt DB rows are silently coerced to empty.** `serde_json::from_str(&row.scopes).unwrap_or_default()` in `src/passport.rs:405` and `src/passport.rs:514`; `serde_json::from_str(&row.redirect_uris).unwrap_or_default()` in `src/models.rs:147`; same pattern for token scopes in `src/models.rs:171`. A corrupt `scopes`/`redirect_uris` JSON column becomes "no scopes" / "no redirect URIs" instead of an error — fail-closed for scopes, but it masks database corruption and makes debugging harder. Low.

**A-L5 — `authorize_get` error redirects omit `state`.** `src/http.rs:130-141`: the `unsupported_response_type` and `invalid_scope` redirects carry only `error`, no `state`, although RFC 6749 §4.1.2.1 requires echoing `state` on errors so the client can match the response. `authorize_post` (`src/http.rs:207-223`) does include `state` on deny/invalid-scope — inconsistent. Low (client-side correlation, not a credential leak).

**A-L6 — `append_query` mishandles redirect URIs containing a fragment.** `src/http.rs:53-63` appends `?code=…` (or `&…`) to the raw URL string without considering `#fragment`: a registered redirect URI such as `https://app.example/callback#section` gets the code appended after the `#`, so it lands in the fragment and the client never receives it in the query. Low (unusual registration; fail-closed, no leak — fragments are not sent to servers).

**A-L7 — `purge_expired` deletes unboundedly with no batching.** `src/passport.rs:640-678`: six un-batched `DELETE` statements. On a large table this can hold locks / take a long time; there is no limit, no dry-run, and no scheduling (it only runs when an operator invokes `passport:purge`). Low.

**A-L8 — Public API surface includes internal helpers.** `pub fn now_unix` (`src/passport.rs:17`), `pub fn hash_token` (`src/passport.rs:27`), `pub fn split_scopes` (`src/passport.rs:44`) are public and re-exported surface of the crate, although they are implementation helpers. Low (API hygiene; `hash_token` being public also documents the storage scheme, which is already documented in the module docs).

**A-L9 — All 6 doctests are `ignore`d and never execute.** `cargo test` output: 6 ignored doctests (`src/lib.rs` ×2, `src/middleware.rs` ×2, `src/passport.rs` ×1, `src/provider.rs` ×1). The `lib.rs:35-46` example calls `request.extension::<AccessToken>().unwrap()` and formats `token.user_id.unwrap_or(0)` — if the example rotted, nothing would catch it. Low.

**A-L10 — Malformed Basic auth silently falls through to form credentials.** `src/http.rs:278-299` (`client_credentials`): a present-but-unparseable `Authorization: Basic …` header (bad base64, non-UTF-8, no `:`, non-numeric id) is ignored and form `client_id`/`client_secret` are tried instead, with no error. A client that misconfigures Basic auth gets a confusing `invalid_client`/`invalid_request` instead of a clear "malformed credentials" error. Low. (Note: the `Basic ` prefix match is case-sensitive — `basic …` is also ignored; `bearer_token()` in the framework is case-insensitive, so the two parsers disagree. Same shape: a non-numeric form `client_id` (`src/http.rs:297`) also falls through and is reported as "client_id is required", which is misleading when the field was present.)

**A-L11 — Personal-access tokens default to a 1-year lifetime with no rotation.** `src/config.rs:37-38` (`personal_token_minutes` default `525600`) and `src/passport.rs:462-495`: personal tokens are issued with no refresh token and no rotation; a leaked one is valid for a year unless individually revoked. Documented behaviour for PATs, so Low — but the default deserves a callout in the README, which it does not get.

**A-L12 — `revoke_client` leaves all of the client's tokens live.** `src/passport.rs:309-318`: revoking a client does not revoke its outstanding access/refresh tokens or auth codes; the doc comment says so honestly ("Its tokens keep working until they expire — revoke those … as needed"), but there is no cascade helper, so the safe operation (revoke client *and* its tokens) requires the caller to enumerate tokens it cannot enumerate through the public API (no list-tokens method exists). Low.

**A-L13 — `personal_access_token` never checks the client belongs to the requesting user.** `src/passport.rs:475-495`: the method takes `user_id` and `client_id`, checks the client is a personal-access client and not revoked, but never compares `client.user_id` with the requested `user_id`. Any caller of this library method (app code, or the `passport:token` CLI) can mint a token for *any* user from *any* personal-access client — including a client owned by a different user. The caller is trusted app code, not a network attacker, so this is a footgun rather than an exploit — but the method's doc does not warn about it, and a buggy app (or a confused-deputy call) mints tokens for the wrong user. Low. (New in this re-read; the earlier audit did not flag it.)

### Step A — verified good (not findings)

- Secret/PKCE comparison after Phase 0.5: `src/passport.rs:38-40` delegates to `subtle::ConstantTimeEq`; `subtle` 2.6.1's slice impl short-circuits only on length mismatch and is constant-time over contents (verified in `subtle-2.6.1/src/lib.rs:313-330`). Both call sites (`src/passport.rs:296` secret hash, `src/passport.rs:396-401` PKCE) use it over full-length values. The unit test `src/passport.rs:731-743` covers equal/first-byte-diff/last-byte-diff/length-mismatch/empty cases.
- Randomness: `laravel::str::random` (framework `laravel-rust-core-0.1.4/src/str/random.rs:23-52`) draws from `getrandom` with rejection sampling (limit 248, unbiased over the 62-char alphabet). Secrets are 40 chars (~238 bits), codes 40 chars, tokens 64 chars (~381 bits). Verified, not assumed.
- Only hashes stored: `src/passport.rs:28-30` (`hash_token` = hex SHA-256); client secret hash at `src/passport.rs:205-208`; token/code ids are hashes at `src/passport.rs:327`, `src/passport.rs:430`, `src/passport.rs:450`.
- Redirect URIs require exact match: `src/models.rs:38-41` (`allows_redirect_uri`); checked on both authorize steps (`src/http.rs:126-128`, `src/http.rs:191-193`) and on exchange (`src/passport.rs:384-388`).
- No raw SQL anywhere in the crate: every query goes through the `db::table(...).filter(db::col(...).eq(...))` builder (`src/passport.rs`, `src/http.rs` — grep for `SELECT`/`raw(`/`query(` finds only `append_query`); SQL injection via crate code is not reachable. (Whether the framework builder itself parameterizes is framework behaviour, **unverified** here.)
- No `unsafe` blocks in the crate (grep for `unsafe` in `src/` returns nothing). No `TODO`/`FIXME`/`todo!`/`unimplemented!` in `src/` or `tests/`. No `unwrap()`/`expect()` on request-path code in `src/` (only doc examples and tests).
- `authorize_post` deny default is safe: any `decision != "allow"` denies (`src/http.rs:207`).
- Revocation is 200-always and does not leak token existence (`src/http.rs:373-399` doc comment and code — but see R-H4: the same endpoint's missing authentication is the problem, not the 200).
- No scope escalation at exchange: the `authorization_code` and `refresh_token` grants ignore the requested `scope` and issue the scopes stored on the code / the old access token (`src/passport.rs:405`, `src/passport.rs:548-575`); only the `client_credentials` grant uses the requested scope, after allow-list validation (`src/passport.rs:462-473`).
- Clippy clean; tests green (see header).
- **Cleared by this re-read — stored XSS via client name is NOT exploitable.** The earlier audit marked it unverified (R-L6). I verified the framework escapes it: `laravel-rust-http-0.1.4/src/view/jinja.rs:119-124` sets `AutoEscape::Html` for non-plain-text templates, `authorize.html` is HTML, and the formatter (`jinja.rs:500`) escapes string values. `{{ client_name }}` renders as text. No finding.

---

## Step A2 — Red-team pass

### Threat model

**Assets:** client secrets (40-char, SHA-256-hashed at rest); authorization codes (40-char, single-use, 10 min); access tokens (64-char bearer, 60 min) and refresh tokens (64-char, 14 days); personal access tokens (64-char, 1 year); user IDs and the user→client authorization relationship; granted scopes (the authorization itself).

**Entry points:** `GET/POST /oauth/authorize` (browser, session cookie, CSRF-protected via the `web` group — framework `PreventRequestForgery`, verified in `laravel-rust-http-0.1.4/src/session/forgery.rs`); `POST /oauth/token`, `/revoke`, `/introspect` (unauthenticated network, form body + optional Basic auth); CLI commands `passport:client`, `passport:token`, `passport:purge` (operator shell); env vars `PASSPORT_*` and config file (host); the four `oauth_*` tables (DB); MiniJinja template `resources/views/authorize.html` (server-side rendering of client-controlled `client_name`/scopes — now verified escaped, see above).

**Trust boundaries:** (1) network attacker ↔ token endpoint (no auth needed to *attempt*); (2) malicious/registered OAuth client ↔ user browser (redirect URIs, `state`, PKCE); (3) authenticated user ↔ authorize form (user can tamper with hidden fields — see A-M6); (4) any client ↔ any other client's tokens (revocation/introspection boundary — introspection enforces it, revocation does not, see R-H4; the refresh path has the same hole, see R-M7); (5) operator/CLI ↔ secret output (stdout); (6) DB dump holder ↔ hashes only (safe by design).

**Likeliest attack paths, ranked:**
1. Steal a refresh token → rotate it → own a live token pair forever; legitimate user cannot recover (no family revocation) — R-C1.
2. Intercept an authorization code for a public client that skipped PKCE → exchange it with no secret and no verifier — R-H2.
3. Race a stolen code / refresh token against the legitimate exchange → both succeed — R-H1.
4. Use a stolen/old session to authorize a client after password change — R-H3.
5. Revoke a victim's tokens as any client (or nobody) — R-H4.
6. Intercept a code for a confidential client using PKCE `plain` — R-H5.

### Critical

**R-C1 — Refresh-token reuse does not revoke the token family (M14, confirmed).**
- *Where:* `src/passport.rs:498-575` (`refresh()`); schema has no family id — `database/migrations/2026_12_02_000003_create_oauth_refresh_tokens_table.rs:1-15` and `..._000002_create_oauth_access_tokens_table.rs:1-20` store no `family_id`/`replaced_by`/`revoked_at`.
- *Attack (3 steps):* (1) Attacker obtains a victim refresh token (log leak, XSS elsewhere, stolen device backup — any single disclosure). (2) Attacker calls `POST /oauth/token` with `grant_type=refresh_token` first; `refresh()` revokes the presented token and issues the attacker a fresh pair (`src/passport.rs:505-520`, `src/passport.rs:556-575`). (3) Victim's next refresh fails with "the refresh token was already used" (`src/passport.rs:522-526`) — and nothing revokes the attacker's new pair. The compromise is undetectable (see A-M3: no logging) and unrecoverable except revoking tokens one by one, which the victim cannot enumerate (see A-L12).
- *Impact:* persistent account takeover via a live token pair; the legitimate user is locked out of refresh while the attacker stays in. *Severity:* Critical. *Confidence:* confirmed (code-reading; same as QA M14).
- *Fix:* per `design-passport-auth.md` §§2–3: add `family_id` to both token tables, revoke the whole family on reuse of a rotated token, with the proposed grace window; needs the 6 open questions answered first.
- *Regression test:* steal-and-reuse test — issue pair, refresh as attacker, then refresh again with the original token and assert the attacker's pair is dead (`validate_token` → `None`, `/api/me` → 401). (Not written — no code changes in this audit.)

### High

**R-H1 — Auth-code and refresh-token rotation are check-then-update, not atomic (M14, confirmed).**
- *Where:* `src/passport.rs:352-367` (`exchange_code`: read row → check `revoked` → separate `UPDATE revoked=true`); `src/passport.rs:505-520` (`refresh()`: same shape); `src/passport.rs:424-480` (`issue_token`: access-token insert and refresh-token insert are two separate statements, no transaction).
- *Attack:* (1) Attacker and victim (or two attacker requests) exchange the same code / refresh token concurrently. (2) Both reads see `revoked=false` before either `UPDATE` lands. (3) Both exchanges succeed — two live token pairs from one grant. The single-use guarantee in the README (`README.md:121-124`) is then false under concurrency.
- *Impact:* duplicate live token pairs from one stolen code/refresh token; also a crash between the two `issue_token` inserts leaves an access token with no refresh token (orphan). *Severity:* High. *Confidence:* confirmed (code-reading; race window is real, width depends on DB latency — a live concurrent repro was not run, see "Blocked").
- *Fix:* conditional update (`UPDATE … SET revoked=true WHERE id=? AND revoked=false`, affected-row count is the decision) inside `db::transaction`, per `design-passport-auth.md` §3.
- *Regression test:* concurrent double-exchange test — spawn N parallel exchanges of one code, assert exactly one succeeds (HTTP 200) and the rest get `invalid_grant`; same for refresh. Tier 2; run in the Tier 3 sandbox if executed under load (see "Blocked").

**R-H2 — Public clients may omit PKCE entirely (M14, confirmed).**
- *Where:* `src/passport.rs:320-353` (`create_auth_code` stores whatever challenge it is given, including `None`); `src/passport.rs:390-408` (`exchange_code` only checks a verifier *if* a challenge was stored); `src/http.rs:124-151` (`authorize_get` accepts a request with no `code_challenge` and renders the consent screen); `src/http.rs:235-245` (`authorize_post` stores an empty challenge as `None`).
- *Attack:* (1) A public client (no secret — `src/passport.rs:237-267`) starts authorization without `code_challenge`. (2) Attacker intercepts the code (redirect-URI leak, browser history, malicious app claiming the redirect scheme on mobile, referrer/log exposure — the code travels in a query string, `src/http.rs:238`). (3) Attacker exchanges the code with no secret and no verifier; `authenticate_client` passes public clients with no secret (`src/passport.rs:283-302`) and `exchange_code` skips the PKCE check. Full account access as that user.
- *Impact:* authorization-code interception — the exact attack PKCE (RFC 7636) exists to prevent — succeeds against any public client that does not opt into PKCE. *Severity:* High. *Confidence:* confirmed.
- *Fix:* mandatory S256 PKCE for public clients, enforced at authorize and token steps (`pkce_mode`, default `public`), per `design-passport-auth.md` §4; needs open question 4 answered.
- *Regression test:* public-client flow without `code_challenge` → authorize must reject (or exchange without verifier must fail `invalid_grant`); with S256 challenge, exchange without/incorrect verifier must fail.

**R-H3 — Authorize screen does not re-validate the session fingerprint (M14, confirmed, documented).**
- *Where:* `src/http.rs:20-30` (`current_user_id` reads `_auth.web.id` and ignores the `fingerprint` field sitting next to it in the same session value); `src/provider.rs:39-45` (authorize routes registered in the `web` group with no `Authenticate` middleware); `README.md:132-141` documents the gap honestly.
- *Attack:* (1) Victim's session is stolen, or victim changes their password (which should invalidate the session). (2) Attacker (or the stale session) calls `GET /oauth/authorize` and approves a malicious client. (3) The code is issued to the attacker-controlled client although the session should have been dead after the password change.
- *Impact:* a session that the app considers invalidated can still mint authorizations until it expires — privilege is granted on a dead credential. *Severity:* High. *Confidence:* confirmed (code-reading + README admission).
- *Fix:* attach the framework's `Authenticate` middleware to the authorize routes in the provider, per `design-passport-auth.md` §6 (verification item V3: confirm a provider can attach middleware to its own routes).
- *Regression test:* seed a session with a stale/wrong fingerprint, request `/oauth/authorize`, assert redirect to login / 401 instead of the consent screen.

**R-H4 — Revocation endpoint authenticates nobody and enforces no ownership (new in the earlier audit, confirmed here).**
- *Where:* `src/http.rs:373-399` (`revoke`): client authentication runs only `if let Some(...)` credentials are supplied (`src/http.rs:382-397`); with no credentials at all it proceeds straight to revoking whatever `token` value was posted. And even when a client *does* authenticate, the token's `client_id` is never compared with the authenticated client — contrast introspection, which does exactly that check (`src/http.rs:464-474`).
- *Attack:* (1) Attacker learns any victim token value (same disclosure as R-C1 step 1 — but note the attacker does not need to *use* the token, only to know it; e.g. from a log line, a shared screenshot, a support ticket). (2) Attacker `POST /oauth/revoke` with no credentials and the victim's token. (3) The victim's access token — and, via the cascade in `src/passport.rs:612-619`, its refresh tokens — are revoked. Repeat for every token the attacker can enumerate. A registered client A can likewise revoke client B's tokens by authenticating as itself.
- *Impact:* unauthenticated, cross-client denial of service against any token whose value leaks; violates RFC 7009 §2.1 (client authentication required when the client is confidential) and the ownership boundary introspection already enforces. *Severity:* High (impact is availability, not takeover — the attacker must know the token value, which is 64 random chars; guessing is infeasible). *Confidence:* confirmed (code-reading; the branch structure is unambiguous).
- *Fix:* require client authentication on `/oauth/revoke` for confidential clients (RFC 7009), and after resolving the token, revoke only when its `client_id` matches the authenticated client (or when the caller is the token's user — a product decision); keep the 200-always response for unknown tokens.
- *Regression test:* (a) `POST /oauth/revoke` with a valid token and no credentials → token must stay valid; (b) authenticated as client B, revoke client A's token → token must stay valid; (c) authenticated as client A, revoke its own token → revoked.

**R-H5 — PKCE `plain` is accepted (OAuth BCP forbids it).**
- *Where:* `src/passport.rs:395-396` (`Some("plain") => constant_time_eq(verifier.as_bytes(), challenge.as_bytes())`); `README.md:125-127` documents both methods as accepted; `src/http.rs` passes any `code_challenge_method` through unchecked (`src/http.rs:149-150`, `src/http.rs:235-245`).
- *Attack:* (1) Client uses `plain` (challenge == verifier). (2) Attacker intercepts the authorization request (the challenge travels in the `GET /oauth/authorize` query string) or the code. (3) The intercepted challenge *is* the verifier — no code exchange secret remains. Combined with R-H2's interception surface, `plain` gives PKCE's appearance with none of its protection.
- *Impact:* code interception succeeds whenever the challenge is observable, same as no PKCE. *Severity:* High (downgraded from Critical only because the client must choose `plain`; S256 is the documented default path). *Confidence:* confirmed.
- *Fix:* reject `code_challenge_method=plain` (or accept it only behind an explicit opt-in); validate the method at authorize time, not only at exchange. Note the related fallback bug: any method other than `"plain"` — including garbage like `"md5"` or `"s256"` — is silently treated as S256 (`src/passport.rs:397-404`, the `_ =>` arm); an invalid method should be rejected at authorize time with `invalid_request`.
- *Regression test:* authorize with `code_challenge_method=plain` → rejected; exchange with method `bogus` → rejected at authorize, not silently verified as S256.

### Medium

**R-M1 — A failed exchange burns the code, letting an attacker deny the legitimate flow.**
- *Where:* `src/passport.rs:357-363` ("Single use: revoke it before checking anything else") — the code is revoked before expiry, client, redirect, and PKCE checks run.
- *Attack:* (1) Attacker intercepts (or merely observes) a code value — e.g. from a redirect log — without the PKCE verifier. (2) Attacker exchanges it with a wrong verifier. (3) The exchange fails, but the code is already revoked; the legitimate user's exchange now fails with "already used". One wrong guess permanently kills the authorization.
- *Impact:* availability of the authorization flow; turns any code disclosure (even without the verifier) into a denial of authorization. *Severity:* Medium. *Confidence:* confirmed (documented behaviour, `README.md:121-124`).
- *Fix:* per `design-passport-auth.md` open question 3 — decide whether failed validation rolls the claim back (code stays usable) or keeps burn-on-failure; at minimum, do not burn the code when the failure is a PKCE mismatch vs. a successful validation.
- *Regression test:* exchange with wrong verifier → `invalid_grant`; then exchange with the correct verifier → must still succeed (if rollback is chosen) or must fail (if burn-on-failure is kept — then the test asserts the documented behaviour).

**R-M2 — Storage errors are returned to the caller with framework error text.**
- *Where:* `src/passport.rs:98-104` (`PassportError::Storage(String)` carries `laravel::Error.to_string()` verbatim); `src/http.rs:66-77` (`oauth_error` puts `error.to_string()` in `error_description` for every error, including `server_error` 500s); `src/http.rs:470-474` (introspect maps a storage error into the same shape).
- *Attack:* (1) Attacker induces a DB failure (e.g. by taking the DB down, or via a malformed value that breaks a query). (2) The 500 response's `error_description` contains the framework/DB error text.
- *Impact:* information disclosure (SQL fragments, connection details, paths) to unauthenticated callers. *Severity:* Medium. *Confidence:* likely — the plumbing provably echoes the error string; whether `laravel::Error`'s `Display` includes SQL was **not verified** in this audit either (the framework's `message()` strips a Postgres query-line suffix, which shows the class is real, but a forced-failure probe is still needed for SQLite). Mark the SQL-inclusion part **unverified**.
- *Fix:* map `Storage` to a fixed `"server_error"` description and log the detail server-side only (see A-M3).
- *Regression test:* force a storage failure (e.g. point the app at a missing DB file) and assert the token endpoint returns `{"error":"server_error"}` with no SQL/connection text in the body.

**R-M3 — `TokenPair` derives `Debug` over live tokens (latent leak, same class as fixed L5).**
- *Where:* `src/models.rs:81-96` — `#[derive(Debug, Clone, Serialize)] pub struct TokenPair { pub access_token: String, … pub refresh_token: Option<String>, … }`. `AccessTokenRow`/`RefreshTokenRow`/`AuthCodeRow` (`src/models.rs:147-195`) also derive `Debug`, but their `id` fields are hashes — safe. `ClientRow`'s hand-written redacting `Debug` (`src/models.rs:113-126`) shows the fix pattern already in use.
- *Attack:* (1) Any future (or downstream) code formats a `TokenPair` with `{:?}` — a debug log line, a panic message including the pair, an error report. (2) Live access + refresh tokens land in logs. No in-crate `{:?}` formatting of a `TokenPair` was found (grep for `dbg!`/`{:?}` in `src/` is empty), so this is latent, not live.
- *Impact:* credential disclosure into logs on a single careless debug print. *Severity:* Medium (latent). *Confidence:* confirmed-latent.
- *Fix:* hand-write `Debug` for `TokenPair` printing `"[redacted]"` for both token fields, mirroring `ClientRow`.
- *Regression test:* mirror `src/models.rs:197-219` (`client_row_debug_redacts_the_secret`): format a `TokenPair` with `{:?}` and assert neither token value appears.

**R-M4 — `issue_token` and `refresh` are not transactional; partial failure strands the user.**
- *Where:* `src/passport.rs:424-480` (access insert, then refresh insert, no transaction); `src/passport.rs:548-575` (`refresh()` revokes the old access token, then calls `issue_token` — if that fails, the user has no working tokens at all).
- *Attack/failure:* (1) DB error or crash between the two inserts in `issue_token` → orphan access token with no refresh token (or vice versa in `refresh()`: old pair revoked, new pair never issued). (2) The user must re-authorize from scratch. This is a reliability/availability issue more than a theft issue, and it shares the root cause with R-H1.
- *Impact:* users left tokenless after a transient DB failure; orphan rows accumulate. *Severity:* Medium. *Confidence:* confirmed (code-reading).
- *Fix:* wrap issuance/rotation in `db::transaction` (per `design-passport-auth.md` §3).
- *Regression test:* inject a failing second insert (test-only hook or a DB constraint) and assert no partial rows exist and the old pair is untouched.

**R-M5 — Public clients can obtain client-credentials tokens with no authentication.**
- *Where:* `src/passport.rs:283-302` (`authenticate_client`: a client with no stored secret passes with `secret=None`); `src/http.rs:311-344` (`token()` routes `grant_type=client_credentials` to `passport.client_credentials` after that check, with no distinction between public and confidential clients); `src/passport.rs:462-473` (`client_credentials` validates scopes only).
- *Attack:* (1) Attacker reads a public client's id (it is public — it appears in authorize URLs). (2) `POST /oauth/token` with `grant_type=client_credentials`, `client_id=<public id>`, no secret. (3) Receives a bearer token minted in that client's name, with any allow-listed scopes.
- *Impact:* unauthenticated callers mint tokens carrying a real client's identity; any scope-gated API that trusts "client X called" without a user is now callable by anyone. The tokens carry no user, so this is impersonation of the client, not of a user. *Severity:* Medium. *Confidence:* confirmed.
- *Fix:* reject the `client_credentials` grant for public clients (`is_confidential()` is false — `src/models.rs:43-46`), i.e. require a secret for this grant.
- *Regression test:* create a public client, request `client_credentials` with no secret → expect `401 invalid_client`.

**R-M6 — Token responses carry no `Cache-Control: no-store` (RFC 6749 §5.1).**
- *Where:* `src/http.rs:343-355` (`token()` returns `(StatusCode::OK, Json(pair))` with no headers); same for introspection (`src/http.rs:471-476`). No header-setting code exists anywhere in `src/http.rs`.
- *Attack:* (1) A caching proxy / CDN / browser cache between the client and the server stores the token response. (2) Tokens leak to whoever can read that cache, and live beyond revocation in the cached copy.
- *Impact:* bearer tokens persisted in caches outside the app's control. *Severity:* Medium (depends on deployment — no cache in front → no exposure; hence Medium, not High). *Confidence:* confirmed (absence verified by reading the whole file).
- *Fix:* add `Cache-Control: no-store` and `Pragma: no-cache` to all `/oauth/token` (and `/oauth/introspect`) responses.
- *Regression test:* call `/oauth/token`, assert the response headers include `cache-control: no-store`.

**R-M7 — `refresh()` burns the refresh token before checking which client it belongs to, so any authenticated client can destroy another client's token.**
- *Where:* `src/passport.rs:505-520` — `refresh()` revokes the presented refresh token ("Rotate: revoke the old refresh token whatever happens next") *before* the expiry check, the access-token lookup, and the `access.client_id != client.id` check (`src/passport.rs:540-545`).
- *Attack:* (1) Attacker is a registered client B (or knows any client id + secret — or a public client id, no secret needed). (2) Attacker learns client A's refresh token value (same disclosure as R-C1 step 1 — 64 random chars, so the attacker must know it, not guess it). (3) Attacker calls `POST /oauth/token` with `grant_type=refresh_token`, client B's credentials, and A's refresh token. (4) The exchange fails with "the refresh token belongs to another client" — but A's token is already revoked. Client A's user must re-authorize from scratch.
- *Impact:* cross-client denial of service against a specific token, using the same burn-before-check shape as R-M1 (codes) but on refresh tokens, which are the long-lived credential. *Severity:* Medium (requires token knowledge, same as R-H4). *Confidence:* confirmed (code-reading; the revoke statement precedes the client check in the same function). (New in this re-read; the earlier audit covered the code-burning case R-M1 but not the refresh-token case.)
- *Fix:* reorder — validate expiry and client ownership *before* revoking, and only revoke once the rotation is committed (same fix shape as R-M1/R-H1: conditional update + transaction). This is the same decision as design open question 3 (burn-on-failure vs rollback), extended to refresh tokens.
- *Regression test:* refresh client A's token while authenticated as client B → expect `invalid_grant`, and assert A's refresh token still works afterwards (for client A).

**R-M8 — Revoking a refresh token does not revoke its access token.**
- *Where:* `src/passport.rs:622-629` (`revoke_refresh_token` updates only `oauth_refresh_tokens`); `src/http.rs:388-392` (the revoke endpoint with `token_type_hint=refresh_token` calls only `revoke_refresh_token`). Contrast `revoke_token` (`src/passport.rs:598-619`), which *does* cascade from an access token to its refresh tokens.
- *Attack/failure:* (1) An operator or client revokes a refresh token because it was compromised. (2) The access token issued with it stays valid until it expires (up to 60 minutes by default). (3) Whoever holds the access token keeps calling the API for that window, even though the credential pair was supposedly revoked.
- *Impact:* incomplete revocation — the access token outlives the revocation of its refresh token. RFC 7009 §2.2.1 says the authorization server SHOULD also revoke the access token when its refresh token is revoked. *Severity:* Medium. *Confidence:* confirmed (code-reading; the cascade is one-directional). (New in this re-read; the earlier audit did not flag it.)
- *Fix:* in `revoke_refresh_token`, also revoke the access token named by `access_token_id` (the same cascade, reversed); keep the 200-always response.
- *Regression test:* issue a pair, revoke the refresh token, assert `/api/me` with the access token returns 401.

### Low

**R-L1 — Client secrets are hashed with fast, unsalted SHA-256.**
- *Where:* `src/passport.rs:28-30` and `src/passport.rs:205-208`. A stolen DB dump lets an attacker offline-brute-force the hash — but the secret is a 40-char CSPRNG value (~238 bits), so brute force is infeasible, and the hash is not the token itself. A slow hash (Argon2/bcrypt) or pepper would still be defense-in-depth if secret generation ever changed. *Severity:* Low. *Confidence:* confirmed.
- *Fix:* consider a peppered/slow hash at the next schema change; do not change silently (it changes the stored format).

**R-L2 — No token binding: a stolen bearer token is fully usable.**
- *Where:* `src/middleware.rs:17-24` (`authenticate_with_passport` accepts any valid bearer token, no DPoP/mTLS/certificate binding); `src/passport.rs:579-596` (`validate_token` checks only revocation/expiry). This is standard bearer-token behaviour and matches the crate's design, so it is a documented limitation rather than a bug — but it is why every token disclosure in this report (R-C1, R-H2, R-H4) is full compromise rather than partial. *Severity:* Low (accepted design). *Confidence:* confirmed.

**R-L3 — Secrets and tokens are printed to CLI stdout.**
- *Where:* `src/commands.rs:47-49` (`Client secret: {secret}`) and `src/commands.rs:90-92` (`Token: {access_token}`). Documented as "shown once" (`src/commands.rs:36-37`, `README.md:99-100`), but stdout is captured by CI logs, shell history wrappers, and terminal scrollback. *Severity:* Low. *Confidence:* confirmed.

**R-L4 — `laravel::str::random` panics if the OS RNG fails.**
- *Where:* framework `laravel-rust-core-0.1.4/src/str/random.rs:23-26` (`try_random(...).expect(...)`); called on every secret/code/token creation (`src/passport.rs:205`, `src/passport.rs:327`, `src/passport.rs:430`, `src/passport.rs:450`). A getrandom failure panics the request task (500 / possible worker crash) instead of returning `Storage`. *Severity:* Low (OS RNG failure is near-impossible on a healthy host; the failure mode is a panic, not a weak token). *Confidence:* confirmed (framework source read).
- *Fix (framework-side or local):* use `try_random` and map the error to `PassportError::Storage`.

**R-L5 — Unbounded token/code/verifier inputs are hashed and looked up without a length cap.**
- *Where:* `src/passport.rs:579-596` (`validate_token` hashes any bearer string), `src/passport.rs:346-351` (`exchange_code`), `src/passport.rs:499-504` (`refresh()`), `src/middleware.rs:17-24`. A 10 MB bearer/code value is SHA-256-hashed (linear cost) and looked up; the framework's header/body size limits (if any) are **unverified**, so the actual cap is unknown. *Severity:* Low. *Confidence:* confirmed-code / unverified-cap.
- *Fix:* reject bearer tokens / codes / verifiers over a sane length (e.g. 128–256 chars; real values are 40–64 chars, PKCE verifiers ≤128) with `invalid_request`/`invalid_grant` before hashing.

### Step A2 — checked and not vulnerable (no finding)

- **SQL injection:** no raw SQL in the crate (see Step A verified-good).
- **Timing oracles on secrets/PKCE:** fixed by the `subtle` change; verified (see "Framework facts verified"). Residual length short-circuit in `subtle`'s slice impl leaks only lengths, and the compared values are fixed-length hashes (64 hex) or S256 challenges (43 chars); the `plain` verifier length leak is negligible next to R-H5.
- **Open redirects:** redirect URIs require exact match against registration (`src/models.rs:38-41`); `state` and `code` are percent-encoded into the redirect (`src/http.rs:40-63`). The residual risk is a malicious *registration* (any scheme allowed — see A-M1), not a redirect check bypass.
- **SSRF:** no outbound HTTP calls in the crate; no URL fetching.
- **Path traversal:** no filesystem access in the crate (views are embedded via `laravel::embed!`, `src/provider.rs:57-58`).
- **Unsafe deserialization:** the only deserialization of untrusted data is the framework's form/query parsing into typed structs and `serde_json::from_str` on DB-stored scopes (trusted source); no `unsafe`, no `bincode`/raw pointer casts.
- **Stored XSS via client name:** **cleared in this re-read** — the framework HTML-escapes `{{ client_name }}` (see "Framework facts verified"). The earlier audit's R-L6 is withdrawn.
- **Integer overflow in token math:** covered as A-L2 (config-controlled, Low).
- **Parsers present / fuzzing:** the crate has no hand-written parsers — it relies on the framework's form/query parsers, `serde_json`, base64 (`STANDARD` decode of Basic auth, `src/http.rs:280-285`), and URL-safe base64 for PKCE. None of these is fuzzed *by this crate*; fuzzing them is framework-level work. Noted, no finding.
- **Log/header/template injection:** no logging exists (A-M3); no attacker data is placed in response headers (header values are framework-generated); template output is escaped (see above).

---

## Proposed features (ranked by value vs effort)

Proposals only — none implemented.

| # | Feature | Value | Effort | Notes |
|---|---|---|---|---|
| 1 | Token families + reuse revocation + atomic rotation (M14 design) | Highest — closes the Critical | High (schema migration + transactions + tests) | Blocked on the 6 open questions; see below. |
| 2 | Mandatory S256 PKCE for public clients (+ reject `plain`) | High — closes R-H2/R-H5 | Low–Medium (validation at authorize + exchange, config flag) | Part of the M14 design; can ship ahead of families. |
| 3 | `Authenticate` middleware on authorize routes (fingerprint) | High — closes R-H3 | Low (provider change + test; verify V3 first) | Part of the M14 design §6. |
| 4 | Authenticated, ownership-checked revocation (R-H4) | High — closes an unauthenticated DoS | Low (http.rs change + 3 tests) | Not in the M14 design; needs a product call on the no-credentials case. |
| 5 | `Cache-Control: no-store` on token/introspect responses (R-M6) | Medium — cheap RFC compliance | Trivial | — |
| 6 | Bar public clients from `client_credentials` (R-M5) | Medium | Trivial | One check + test. |
| 7 | Audit logging (issuance, failed auth, reuse attempts) | Medium — makes R-C1 detectable | Low–Medium (log facade choice is the question) | See A-M3; must never log token/secret values. |
| 8 | `TokenPair` redacting `Debug` (R-M3) | Medium — removes a latent leak class | Trivial | Mirror the `ClientRow` fix. |
| 9 | Input validation + length caps (A-M1, R-L5) | Medium — DoS/robustness | Low–Medium | Field rules on forms + CLI + service methods. |
| 10 | Rate limiting / lockout on `/oauth/token` (A-M4) | Medium — brute-force defence in depth | Medium (needs a store + config) | Framework may already offer a throttle — check first. |
| 11 | Redirect-URI validation at registration (https-only, no fragment) | Medium | Low | Closes A-M1/A-L6 and the malicious-registration residual. |
| 12 | Reject unknown `code_challenge_method` at authorize time (R-H5) | Low–Medium | Trivial | — |
| 13 | Indexes + FKs on the `oauth_*` tables (A-M2) | Medium — perf + integrity | Low (migrations) | Needs a migration-numbering decision. |
| 14 | `passport:client` / `passport:token` secret output to stderr or `--show-secret` opt-in (R-L3) | Low | Trivial | Avoids CI-log capture. |
| 15 | Bind `authorize_post` to the original authorize request (A-M6) | Medium — closes consent confusion | Low–Medium (stash the GET request in the session, re-derive on POST) | New in this re-read (strengthened A-M6). |
| 16 | Cascade refresh-token revocation to its access token (R-M8) | Medium — completes revocation | Trivial | One extra update + test. |
| 17 | Check client ownership in `personal_access_token` (A-L13) | Low–Medium — closes a footgun | Trivial | One check + test; document the contract. |
| 18 | Token binding (DPoP, RFC 9449) | High value, high effort | High (new grant surface, key management) | Future; not for this hardening pass. |
| 19 | JWT access tokens (stateless validation) as an option | Medium | High | Changes the storage model; needs a design of its own. |

---

## Open questions

1. **The 6 M14 design questions** (`design-passport-auth.md` §10) still block the Critical fix: (1) should explicit revocation cascade to the family, or only rotation reuse; (2) grace-window default — 10 s or strict 0; (3) failed exchange no longer burns the code — acceptable, or keep burn-on-failure (now also covers R-M7's refresh-token case); (4) PKCE escape hatch at client creation (`--no-pkce`) vs server-level `off` only; (5) account deletion/suspension check on authorize — passport hook or app middleware; (6) `refresh_reuse_revokes_family` default — `true` or `false` (observe-first) for the first release.
2. **Revocation authentication (R-H4):** should `/oauth/revoke` require client authentication always (breaking unauthenticated clients that currently rely on it), or only for confidential clients per RFC 7009 §2.1 — and may a user revoke their own tokens without client credentials?
3. **Scope binding (A-M6):** should `authorize_post` re-derive client/redirect/scopes/challenge from the original authorize request (e.g. stashed in the session) instead of trusting the form's hidden fields?
4. **Audit logging (A-M3):** which log facade, and what is the retention/PII policy for auth events? (Must exclude token/secret values by construction.)
5. **Rate limiting (A-M4):** does the framework already provide a throttle middleware the provider should apply, or does this crate need its own?
6. **Storage-error text (R-M2):** does `laravel::Error`'s `Display` include SQL/connection internals for SQLite? Needs a forced-failure probe to confirm or clear.
7. **Migration policy (A-M2):** are index/FK additions shipped as new migrations, and is a down-migration convention wanted?

---

## Blocked / not run

- **No Tier 3 sandbox tests were run.** The Tier 3 candidates (concurrent double-exchange race repro for R-H1; oversized-input DoS probe for R-L5) would require a scratch test harness: adding a test file to the crate is a code change, which this task forbids, and building an out-of-tree harness against the crate's `#[laravel::test]` infrastructure was not proportionate — the findings they would confirm (R-H1, R-L5) are already confirmed by code-reading, and the race width is DB-latency-dependent rather than a yes/no. No Tier 3 test was attempted and none failed; the sandbox script itself (`~/workspace/rupirate/scripts/tier3-sandbox.sh`) was read and its limits noted (no privilege drop, RLIMIT_AS not RSS, no seccomp/chroot, no network).
- **One item marked unverified** (down from two in the earlier audit): whether `laravel::Error` Display includes SQL for SQLite (R-M2). The MiniJinja autoescape question is now **verified** (escaped — R-L6 withdrawn).
- **No live concurrent race repro** for R-H1 (see above); confidence is "confirmed" on the code shape (separate read-then-update statements with no transaction or conditional update), not on a measured double-success.
- Nothing else blocked the audit: all crate files, the design proposal, QA/FIX reports, and the framework sources for `str::random`, `bearer_token`, CSRF, `#[validate(anyone)]`, MiniJinja autoescape, `laravel::Error` Display, and `subtle` were read; the full test suite (18 tests) and clippy were run green (see header).
