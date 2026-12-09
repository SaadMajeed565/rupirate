# Socialite audit — Step A (audit) + Step A2 (red-team)

- **Crate:** `~/workspace/rupirate/rupirate-socialite/` (`rupirate-socialite` 0.1.0, OAuth social login on `laravel-rust` 0.1.4)
- **Auditor:** Panda, re-read from scratch. The whole crate was read line by line — every `src/` file (390 lines), the test file (85 lines), README, CHANGELOG, and Cargo.toml (638 lines total) — plus the framework's social login module it is built on (`laravel-rust-0.1.4/src/auth/social/`: `mod.rs` 655 lines, `drivers.rs`, `providers.rs`, `fake.rs`, and the `config::social` section), because this crate is a thin wrapper and its security claims rest on the framework's state, PKCE, token exchange, and ID-token handling. Every finding below was verified against the code I read myself; the one live proof (forged callback → 403) was run as a throwaway test and deleted (see R-H0 / Step A2).
- **Date:** 2026-12-04
- **Commit audited:** `d73a552` ("Drop the planned brand-rename warning, rupirate is final") — the last commit that touched this crate; the working tree is clean. No code was changed by this audit. (Local HEAD at audit time was `32618d4`, a passport README fix that does not touch this crate.)
- **Verification runs (mine, not inherited):** `cargo test -p rupirate-socialite` — 1 lib unit test + 6 integration tests pass, 0 failed; 5 doctests ignored. `cargo clippy -p rupirate-socialite --all-targets` — clean, no warnings. `cargo fmt -p rupirate-socialite --check` — clean. `cargo audit` could not run fresh (the registry is unreachable from this VM — see "Dependency audit"). No `unsafe` blocks, no `unwrap()`/`expect()` in production code.
- **Background read (context only):** `~/workspace/rupirate/CASHIER-AUDIT.md`, `SANCTUM-AUDIT.md`, and `PASSPORT-AUDIT.md` (format and severity scale), `~/workspace/rupirate/QA-REPORT.md` (socialite: mutants unfinished, real-IdP flow unproven, callback doesn't log in, route collision risk, forged callback → 403) and `FIX-REPORT.md`, `~/workspace/rupirate/HARDENING-LOG.md`, and the testbed's social wiring (`~/workspace/rupirate-testbed/src/social.rs`, `src/app.rs`, `src/routes/web.rs`).
- **Conventions:** every finding cites `file:line`. Anything not verified by reading code or running a test is marked **unverified**. Severity is impact × likelihood in this crate as written, not in a hypothetical hardened deployment. Findings in the framework's social module are marked **[framework]** — the crate inherits them and cannot fix them in-crate, but they bound what this crate can claim.

## Summary — finding counts

| Section | Critical | High | Medium | Low | Total |
|---|---|---|---|---|---|
| Step A — audit (production readiness, quality, tests, docs) | 0 | 0 | 4 | 8 | 12 |
| Step A2 — red-team (attack traces) | 0 | 0 | 1 | 3 | 4 |
| **Total** | **0** | **0** | **5** | **11** | **16** |

Headline: the OAuth core is sound — and it is almost entirely the framework's, not this crate's. State is 40 CSPRNG characters compared in constant time and consumed single-use from the session, PKCE is S256 with a 64-character verifier, the code exchange sends the client secret and verifier, the ID token's audience is checked against the app's client ID, and a forged callback gets a 403 (proven live, below). This crate adds a thin Socialite-style API, the routes, and one driver — Facebook — and that is where the findings live: the Facebook driver pins Graph API v19.0, which Meta removed on May 21, 2026; it marks the Facebook email verified without Facebook attesting it in the response; and there is no stateless login mode (upstream Socialite has one), because the framework requires a session and panics without one. The rest is a tail of test gaps, a hardcoded driver list, and packaging staleness. No Critical and no High was found.

## Framework facts verified (read the framework source, not assumed)

- **State and PKCE are CSPRNG and single-use.** `laravel-rust-0.1.4/src/auth/social/mod.rs:390-396`: `state: crate::str::random(40)`, `verifier: crate::str::random(64)`, stored as `PendingLogin` in the session under `social.{provider}`. `str::random` is `getrandom::fill` with bias-free rejection sampling (`laravel-rust-core-0.1.4/src/str/random.rs`) — 40 chars is ~238 bits, 64 chars ~381 bits. The challenge is S256 (`SHA256(verifier)`, base64url, no padding). The callback pulls the login with `Session::pull` (`laravel-rust-http-0.1.4/src/session/mod.rs:198-203`: get + forget), so each state works once, and compares with constant-time `ct_eq` (`mod.rs:505-510`). A missing login, a mismatched state, or a missing code all give `Error::InvalidState` (403).
- **The token exchange sends the secret and the verifier.** `mod.rs:538-556`: POST to the driver's `token_url` with `grant_type=authorization_code`, `code`, `redirect_uri` (the same callback URL stored in the session), `client_id`, `client_secret`, and `code_verifier`. The client is `Client::for_provider()`, which follows no redirects and never retries.
- **The ID token's signature is deliberately not verified — but its audience is.** `drivers.rs:236-263` (`Tokens::id_token`): decodes the middle JWT segment without a signature check, citing OIDC Core 3.1.3.7 (the token came straight from the token endpoint over TLS). It then checks `aud` against the app's `client_id` (string or array) and rejects anything else. The Google driver (`providers.rs:20-24`) additionally checks `iss` is `https://accounts.google.com` / `accounts.google.com`; the Microsoft driver (`providers.rs:54-60`) checks `iss` is `https://login.microsoftonline.com/{tid}/v2.0` where `tid` comes from the token itself. **Neither driver, and neither `id_token()`, checks `exp`, `iat`, or `nonce`.** See R-L2.
- **Email verification follows the provider's attestation.** The framework's `email()` helper (`drivers.rs:326-331`) marks an OIDC email verified only when `email_verified == true` (bool). Google's driver uses it; Microsoft's driver marks verified when the tenant is the consumers tenant (`9188040d-6c67-4c5b-b112-36a304b66dad`) or `xms_edov` is true/`"1"`/`"true"`; GitHub's driver marks the public profile email `verified: false` and only trusts the `/user/emails` primary email's own `verified` flag. The crate's Facebook driver does not follow this convention — see A-M2.
- **The social fake bypasses the whole flow.** `fake.rs:206-214`: `fake.user()` returns the faked user (or `Denied`) with no state check, and `PendingRedirect::redirect()` returns early with a fake URL without storing a `PendingLogin`. So the crate's own tests — all written against the fake — never exercise state, PKCE, or the token exchange. See A-M4.
- **`Client::for_provider()` follows no redirects; `Client::new()` follows up to 10.** `laravel-rust-client-0.1.4/src/http/client/service.rs:93-99`: `for_provider()` is `Client::new()` plus `redirect(Policy::none())` and `retry(never())`, "so credentials only reach the provider". `Client::new()` has a 30 s timeout / 10 s connect timeout and reqwest's default redirect policy, which is `Policy::limited(10)` (`reqwest-0.12.28/src/redirect.rs:163`). reqwest strips the `Authorization` header on cross-host redirects (`redirect.rs:239-249`), so a followed redirect cannot carry the Bearer token to another host — but it can carry it to another path on the same host. See R-L1.
- **The callback panics without a session; the redirect returns an error.** `mod.rs:493-495` (`callback`): `let Some(session) = Session::of(context) else { panic!("social login needs a session...") }`. The redirect path (`mod.rs:378-380`) returns a `laravel::Error` in the same situation. Inconsistent, and a panic rather than a 500. The crate's own routes are in the `web` group, which always starts a session, so this only fires when app code calls `social::user` outside the web group. See R-L3.
- **A provider is configured only when both its client ID and secret are set** (`laravel-rust-core-0.1.4/src/config/social.rs`: `Credentials::from_env` returns `None` otherwise), and an unconfigured or unknown provider is a 404 that says only "Not Found" (`mod.rs:275-283`). `Credentials` Debug redacts the secret.
- **Microsoft's default tenant is `common`** (`config/social.rs:55`, default `"common"`): any Microsoft tenant's token is accepted by design (work, school, and personal accounts). The driver does not check the token's tenant against a configured allow-list.
- **The testbed wires socialite against a mock OAuth server** (`~/workspace/rupirate-testbed/src/app.rs:110`, `src/social.rs`, mock server on 127.0.0.1:18080): its mock driver uses `tokens.user_info(...)`, and its `mock_user_from_raw` marks email verified only from the mock's `email_verified` claim. QA's "forged callback → 403" was against this mock, not the fake.

## Dependency audit

- `cargo tree -p rupirate-socialite --depth 1`: direct deps are `laravel-rust` 0.1.4, `serde` 1.0.229, `serde_json` 1.0.154. No advisory hits any of them in the recorded workspace audit, and none of the 3 recorded workspace vulnerabilities (calamine 0.38 RUSTSEC-2026-0628, lopdf 0.35 RUSTSEC-2026-0187, rsa 0.9.10 RUSTSEC-2023-0071) is in this crate's tree (checked with `cargo tree -p rupirate-socialite --all-features`).
- **A fresh `cargo audit` could not run** — the registry is unreachable from this VM (every request times out; direct crates.io access is blocked by the egress proxy, same as the crates.io connector note). Re-run `cargo audit` from a networked machine before publishing; do not treat this paragraph as a fresh all-clear.

---

## Step A — Audit findings

### Medium

**A-M1 — The Facebook driver pins Graph API v19.0, which Meta removed on May 21, 2026.**
`src/drivers/facebook.rs:14` (`authorize_url`: `https://www.facebook.com/v19.0/dialog/oauth`), `:18` (`token_url`: `https://graph.facebook.com/v19.0/oauth/access_token`), and `:32` (`/me` call: `https://graph.facebook.com/v19.0/me?...`). Meta's version clock is public and verified by web search for this audit: v19.0 was deprecated and removed on **May 21, 2026**; v20.0 followed on September 24, 2026; the current versions are v25.0 (Feb 18, 2026), v26.0 (Jul 29, 2026), and v27.0 (Nov 4, 2026), each supported for about two years. Multiple 2026 sources agree v19.0 calls are past their end date, and that the next fallback (v21.0) is itself removed on January 21, 2027.
- *Why it still (probably) works today:* once Meta removes a version, calls pinned to it are answered under the next oldest usable version's behavior — so the driver likely still gets answers, under v21.0+ behavior rather than v19.0's. That is borrowed time, not a fix: fields and endpoints removed in later versions error without warning, and the behaviour the driver was written against is no longer the behaviour it gets. The `/me?fields=id,name,email,picture.type(large)` call is a plain read, so it is the least likely to break — but the pin is dead, and nobody will notice when the fallback moves again.
- *Impact:* this is the crate's only original driver (Google, GitHub, and Microsoft are the framework's), and a quarter of its advertised providers runs on a removed API version. *Fix:* bump the pin to a supported version (v25.0 or v26.0), verify the `/me` fields still return the same shapes, and add a note (or a test asserting the version) so the next sunset is caught. Rated Medium rather than High because the fallback keeps it working today.

**A-M2 — The Facebook driver marks the email verified without Facebook attesting it in the response.**
`src/drivers/facebook.rs:58-63`: the email from `/me` is wrapped as `Email { address, verified: true }` unconditionally, with the comment "Facebook only returns the email when the user granted it, and it is the address Facebook verified for the account." Facebook's `/me` response carries no `email_verified` field — nothing in the response attests verification. The framework's own convention is the opposite: its `email()` helper marks an OIDC email verified only when `email_verified == true`, and its GitHub driver marks the public profile email `verified: false` precisely because GitHub does not attest it there.
- *Why it matters:* `User::verified_email()` is the account-linking key — the framework's docs say "Match existing accounts by this address, never by an unverified one" (`mod.rs:206-210`), and the crate's own README tells apps to "find or create the user by `profile.provider` + `profile.id`", with email as the usual second key. An app that links a local account by the Facebook email is trusting a verification the crate asserted, not one Facebook attested in this call.
- *Likelihood is narrow:* Facebook does require email confirmation at signup, and `/me` returns the account's primary email, so the address is verified by Facebook's account process in the normal case. The gap is the edge case (an email change pending confirmation, a policy change) and the absence of any check — the crate cannot tell the difference. Rated Medium (trust boundary: the verified flag is the account-linking key, and the crate asserts what the provider never said in this response); the fix is either to confirm Facebook's attestation in the response (there is none to read — the field is the primary email) or to document that the `verified: true` here rests on Facebook's signup verification, not on this call.

**A-M3 — No stateless login mode: the flow requires a session, and the framework panics without one. [framework]**
Upstream Laravel Socialite has `Socialite::driver('google')->stateless()->user()` for API and mobile clients that exchange a code without a browser session. This crate — and the framework it wraps — has no equivalent. `social::user` (`mod.rs:493-495`) panics when the request has no session, and `PendingRedirect::redirect` fails with a server error. A mobile app or SPA backend that receives an authorization code from its own client cannot complete the login through this crate at all; it must either keep a browser session or drop to raw HTTP calls against the provider.
- *Impact:* a whole class of clients (mobile apps, API-only backends) is excluded, and the failure mode is a panic, not a clear error. The crate cannot fix this in-crate — the session is where the framework keeps the state and PKCE verifier — so the fix step can only document the limitation (and, if the user wants it, the framework would need a stateless path that stores the verifier elsewhere). Rated Medium (completeness vs upstream; the README never promises stateless mode, so it is a gap, not a false claim).

**A-M4 — Test gaps: the Facebook driver's `user()` is untested, all 5 doctests are ignored, and the crate's own tests never exercise state, PKCE, or the token exchange.**
`tests/package.rs:1-85` has 6 integration tests, and `src/drivers/facebook.rs:82-98` adds 1 unit test (`facebook_endpoints`, which only asserts the three URL strings). Untested (verified by grepping the test files — none appear):
- `Facebook::user()` (`src/drivers/facebook.rs:29-79`) — the crate's only network call and its only profile parsing — is never called in a test. The `/me` field extraction (`id`, `name`, `email`, `picture.data.url`), the non-object rejection, and the error mapping are all unasserted.
- All 5 doctests are `ignore`d (`src/lib.rs:10,20`, `src/socialite.rs:13,47`, `src/provider.rs:12`) — if an example rotted, nothing would catch it. Same class as cashier's A-M4.
- State, PKCE, and the token exchange are never exercised by the crate's tests: every integration test runs against `social::fake()`, and the fake bypasses the whole flow (see "Framework facts verified" — the fake returns the faked user with no state check, and the redirect path never stores a `PendingLogin`). The only evidence the state check works is QA's mock-OAuth test (forged callback → 403) and this audit's throwaway proof (deleted after running — see Step A2).
- No test for `SOCIALITE_ROUTES=false` (routes off), a custom `SOCIALITE_PREFIX`, `Socialite::drivers()` against a custom-registered driver, or the `ProfileResponse` email being absent when the provider email is unverified (the `verified_email()` filter is unasserted at the crate level).
- No red-team tests at all (the crate has no `tests/redteam.rs`, unlike passport/sanctum/cashier after hardening).
Rated Medium because the happy paths that *are* tested (redirect, callback JSON, denied, unknown provider, service defaults) all pass, but the crate's one original driver and its security-critical flow are untested by its own suite.

### Low

**A-L1 — The default callback returns the profile as JSON and does not log the user in.**
`src/http.rs:20-31` (`callback`): calls `socialite.user(provider)`, wraps it in `ProfileResponse`, and returns it as JSON. It never calls `Auth::login`, never touches the session beyond the framework's state consumption, and never redirects. So the out-of-the-box flow ends with a JSON body in the browser, not a logged-in user — QA flagged this ("callback doesn't log in"). The README does say "for a real app, turn the package routes off (`SOCIALITE_ROUTES=false`) and write your own handlers" — so it is documented, not hidden — but the default route is a dead end for a real app: it proves the login worked and then drops the result. Low (documented; the fix is either a login in the default callback, which needs a user model the crate does not have, or clearer README wording that the default callback is a demo).

**A-L2 — `Socialite::drivers()` is a hardcoded list; a custom-registered driver is not in it.**
`src/socialite.rs:48-50`: `drivers()` returns `&["google", "github", "microsoft", "facebook"]`. An app that registers its own driver with `app.social().extend("gitlab", ...)` — the exact extension point the README documents — gets a driver that works in the flow but is absent from `drivers()`. Any UI that lists "log in with" from `drivers()` silently omits it. Low (the list is a convenience, not the registry; the fix is to read the registry, which the crate does not have access to — the framework's `Registered` map is `pub(crate)`).

**A-L3 — One pending login per provider per session: a second login overwrites the first.**
The session key is `social.{provider}` (`mod.rs:560-562`), a single slot per provider. If a user starts a Google login in one tab and then starts another in a second tab, the second `PendingLogin` overwrites the first, and the first tab's callback fails with `InvalidState` (403). The user must start over. This is the framework's design (one slot per provider), and the failure is a clean 403 rather than a confused login — but two-tab logins are normal browser behaviour. Low (UX; the fix would be a per-login key, which is a framework change).

**A-L4 — The framework's `Token` serializes with the access token; the crate's own route is safe, but the footgun is one `Json(user)` away. [framework]**
`Token` derives `Serialize` (`mod.rs:224-231`), and `User.token` is public. The framework's own docs warn: "Debug output never includes them, but serialized output does, so encrypt a token before you store it." The crate's README repeats the warning ("encrypt it before you store it (`Token` implements `Encryptable`)"), and the crate's default callback deliberately returns `ProfileResponse` — which omits tokens — rather than the `User`. So the crate itself does not leak tokens. But any app handler that returns `Json(user)` or logs a serialized `User` leaks the access (and refresh) token. Low (documented footgun in the framework; the crate's route is correct).

**A-L5 — The provider's `error_description` is reflected in the 502 message.**
`mod.rs:518-525` (`callback`): when the provider returns an error other than `access_denied`, the handler returns `Error::Provider` with `{label} returned `{error}` to the callback{description}`, where `description` is the provider's `error_description` verbatim. That becomes the 502 response body. The description comes from the provider, not from the user — but the provider's error text can echo request parameters (the state, the code, the redirect URI), so attacker-influenced text can be reflected to the browser. Low (the provider is a trusted party in this flow, and the reflection needs a provider that echoes query parameters).

**A-L6 — No rate limiting on the login routes.**
`src/provider.rs:37-45` registers `GET {prefix}/{provider}` and `GET {prefix}/{provider}/callback` in the web group with no throttle middleware. Each `/auth/{provider}` visit creates a session entry (a 40-char state + 64-char verifier). An attacker can spam the redirect route to grow session storage; each visit also generates fresh randomness, which is cheap, so this is a storage/robustness issue rather than a forgery issue. The framework has a `Throttle` middleware the provider could attach (cashier's webhook route got one in its hardening). Low.

**A-L7 — No audit logging anywhere in the crate.**
Grep for `log::`, `tracing::`, `println!`, `eprintln!`, `dbg!` across `src/` returns nothing. Logins, denials, invalid-state callbacks, and provider errors are all invisible from the crate's side (the framework logs a warning only when a provider is unconfigured, `mod.rs:568-570`). A login-storm, a burst of forged callbacks, or a provider outage is undetectable from the crate's logs. Same class as cashier A-L6 and sanctum A-M1. Rated Low here because the framework's session and the app's own auth logging are the natural audit trail for logins, and the crate's surface is narrow. Still, a denied/invalid-state log line would close the detection gap.

**A-L8 — Route collision: the package registers `/auth/{provider}` unconditionally when routes are on.**
`src/provider.rs:36-45`: when `SOCIALITE_ROUTES` is true (the default), the package registers `GET {prefix}/{provider}` and `GET {prefix}/{provider}/callback` in the web group. If the app also defines its own `/auth/{provider}` routes (the README's own "write your own handlers" example uses the same paths), the two registrations collide, and which handler wins depends on registration order. QA flagged this ("route collision risk"). The escape hatch exists (`SOCIALITE_ROUTES=false`), but nothing warns when both are registered. Low.

### Step A — verified good (not findings)

- State and PKCE are sound: 40-char CSPRNG state, constant-time compare, single-use via `session.pull`, S256 challenge, 64-char verifier sent in the exchange (framework `mod.rs`, verified in source — see "Framework facts verified").
- The token exchange is sound: client secret and code verifier in the form POST to the driver's token URL, over the framework's no-redirect, no-retry provider client; a missing `access_token` fails the parse, and a provider `error` field is surfaced (framework `mod.rs:528-556`).
- The ID token's audience is checked against the app's client ID, and Google/Microsoft additionally check `iss` (framework `drivers.rs:236-263`, `providers.rs:20-24,54-60`).
- A forged callback gets a 403: proven live (see Step A2), and QA's mock-OAuth test agrees.
- The default callback omits tokens from its JSON (`ProfileResponse`, `src/socialite.rs:88-124`); only the verified email is exposed (`verified_email()` filter).
- An empty provider profile id fails the login (`mod.rs:562-564`), so the Facebook driver's `unwrap_or_default()` on a missing `id` cannot produce an empty-id user.
- Unknown providers and unconfigured providers are 404s that say only "Not Found" (framework `mod.rs:275-283`); the config Debug redacts the client secret (`config/social.rs`).
- The Facebook driver's `/me` call uses `.ensure_successful()` and rejects a non-object response (`src/drivers/facebook.rs:33-48`); its scopes are the minimal `email` + `public_profile`.
- `Socialite::driver()` refuses the framework's reserved authorization parameters with a panic naming the parameter (`mod.rs:361-372`), so an app cannot silently override `state`, `code_challenge`, or `redirect_uri`.
- No `unsafe` blocks. No `unwrap()`/`expect()` in production code. No `TODO`/`FIXME`/`todo!`/`unimplemented!` in `src/` or `tests/`. Clippy clean; fmt clean; tests green (see header).

---

## Step A2 — Red-team pass

### Threat model

**Assets:** the provider client secrets (`GOOGLE_CLIENT_SECRET`, etc. — full power to impersonate the app at the provider); the user's access/refresh tokens at the provider (API access as the user); the login session (who the app thinks the user is); the `verified_email()` link between a provider account and a local account.

**Entry points:** `GET /auth/{provider}` (starts a login; anyone can visit); `GET /auth/{provider}/callback` (network, unauthenticated — anyone can GET with any `code` and `state`); the provider's token endpoint and user-info endpoints (outbound, with the client secret); env vars `{PROVIDER}_CLIENT_ID` / `{PROVIDER}_CLIENT_SECRET` / `{PROVIDER}_REDIRECT_URI` (host).

**Trust boundaries:** (1) network attacker ↔ callback (no auth needed to *attempt*; the session state is the only gate); (2) provider ↔ app (the client secret and the token endpoint's TLS are the trust root); (3) provider's user-info response ↔ the app's user record (the profile fields are trusted as the provider's word — including the email's verified flag); (4) app code ↔ the `User`/`Token` values (the token serializes with the secret in it).

**Likeliest attack paths, ranked:**
1. Forged callback with an attacker code/state → must fail the state check (proven: 403).
2. Login CSRF (attacker starts a login, victim completes it on the attacker's account) → the state is bound to the victim's session, so the attacker's code cannot complete in the victim's session; the victim would have to visit the attacker's authorization URL, which is the standard login-CSRF shape and is *not* prevented here (no `state` binding to a per-login nonce beyond the session itself — see R-M1 below).
3. Facebook driver on a dead API version → behaviour drift / breakage (A-M1).
4. Account linking by an email the crate marked verified without attestation (A-M2).
5. Token leakage through a redirect or a serialized `User` (R-L1, A-L4).

### Medium

**R-M1 — No login-CSRF binding beyond the session: an attacker can start a login and have the victim finish it on the attacker's provider account.**
- *Where:* the `PendingLogin` (`mod.rs:556-560`) holds only `{state, verifier, callback_url}`. The state is random and bound to the *session*, not to anything about the user who started it. The standard login-CSRF attack: (1) the attacker starts a Google login in their own browser, getting an authorization URL with a state tied to the *attacker's* session; (2) the attacker tricks the victim into visiting that URL (e.g. an `<img>` or a link — the authorization URL is a plain GET); (3) the victim, already logged in to Google as themselves, approves it (or Google auto-approves, since the victim is already authenticated at Google); (4) Google redirects the *victim's* browser to the callback with the code and the state — but the state belongs to the attacker's session, not the victim's, so the victim's callback fails `InvalidState` (403). **The attack fails at step 4 as written** — the state is session-bound, so the victim's session cannot complete the attacker's login.
- *The residual gap:* the protection rests entirely on the session binding, and there is no additional per-login binding (no `nonce`, no binding of the state to the session ID at creation time beyond the session store itself). If the app's session is shared or fixated (an attacker who can set the victim's session ID), the binding collapses. That is a session-management failure, not a crate failure — the framework's session is the trust root here. Rated Medium (not High) because the session binding does stop the straightforward attack, and the residual requires a session compromise; the fix (a `nonce` claim or a state that binds the session ID) is a framework change, and upstream Laravel Socialite has the same shape.
- *Confidence:* code-reading (the session binding was verified in the source; no live login-CSRF attempt was run, because it needs two browsers and a real provider, and the mechanism is evident).

### Low

**R-L1 — The Facebook driver uses `Client::new()`, which follows redirects, instead of the framework's no-redirect provider client.**
- *Where:* `src/drivers/facebook.rs:32-40`: `Client::new().get("https://graph.facebook.com/v19.0/me?...")`. The framework's token exchange uses `CLIENT`, built with `Client::for_provider()` — no redirects, no retries, "so credentials only reach the provider" (`service.rs:93-99`). `Client::new()` follows reqwest's default policy of up to 10 redirects (`redirect.rs:163`).
- *Why it is Low, not Medium:* reqwest strips the `Authorization` header on cross-host redirects (`redirect.rs:239-249`), so the Bearer token cannot be carried to another host — it can only follow to another path on `graph.facebook.com`. The residual is a deviation from the framework's deliberate hardening (and a retry policy the framework explicitly disables for provider calls), not a live leak. *Fix:* use `Client::for_provider()` (public, doc-hidden) for the `/me` call, or set `Policy::none()` on the request. One line.

**R-L2 — The ID token's `exp`, `iat`, and `nonce` are never checked. [framework]**
- *Where:* `Tokens::id_token()` (`drivers.rs:236-263`) checks only `aud`; the Google driver checks only `iss` and reads `sub`/`name`/`email`/`picture`; the Microsoft driver checks only `iss` and reads `tid`/`oid`/`email`. No expiry, no issued-at, no nonce anywhere in the social module.
- *Why it is Low:* the ID token arrives directly from the provider's token endpoint over TLS in the same exchange that produced it — an attacker cannot inject a stale token without compromising TLS or the provider, and the `aud` check already stops cross-client confusion. The missing `exp` check is a defense-in-depth gap, not an exploitable hole in the normal flow. *Fix (framework):* check `exp` (and `iat`/`nonce` where the flow has one) when decoding the ID token. The crate cannot fix this in-crate — it does not touch the ID token.

**R-L3 — The callback panics without a session, while the redirect returns an error. [framework]**
- *Where:* `mod.rs:493-495` (`callback` panics) vs `mod.rs:378-380` (`redirect` returns a `laravel::Error`). A panic in a request handler is a 500 at best and a crashed task at worst, and it is inconsistent with the redirect path's graceful error. It only fires when app code calls `social::user` outside the `web` group — the crate's own routes always have a session — so the blast radius is app misuse, not normal traffic. Low. *Fix (framework):* return `Error::InvalidState` (or a server error) instead of panicking.

### Step A2 — checked and not vulnerable (no finding)

- **Forged callback (no started login) → 403.** Proven live (throwaway test, deleted after running): an app with dummy Google credentials, no login started, no social fake — `GET /auth/google/callback?code=attacker-code&state=attacker-state` → **403**, and `GET /auth/google/callback` with no query at all → **403**. Both assertions passed. The state check works through the crate's own routes with the real flow.
- **Denied login → 403.** Covered by the crate's own test (`tests/package.rs:70-76`, `socialite_callback_when_denied_is_forbidden`) and the framework's `error=access_denied` branch (`mod.rs:514-517`).
- **Unknown provider → 404.** Covered by the crate's own test (`tests/package.rs:78-84`) and the framework's `UnknownProvider` branch.
- **Login CSRF (straightforward shape):** fails at the callback, because the state is bound to the session that started the login (see R-M1 for the residual).
- **Open redirect:** the authorize redirect target is the driver's fixed `authorize_url` plus the server-side callback URL; no user input reaches the redirect target. The `Redirect::to(url)` in `leave_for` never sees a user-supplied URL.
- **Redirect URI confusion:** the callback URL is stored server-side in the session at login time and reused verbatim in the token exchange; the app configures it (`{PROVIDER}_REDIRECT_URI` or the `/auth/{provider}/callback` default). An attacker cannot supply a different redirect URI.
- **Token/secret in logs or Debug:** the framework's `Credentials` Debug redacts the secret; `Token` Debug redacts access and refresh; the crate logs nothing. The client secret is sent in the token-exchange form body (standard OAuth), never in a URL.
- **Driver confusion (one provider's token used against another):** the pending login, the token exchange, and the profile fetch are all keyed by the same provider from the route parameter, and the `Tokens` carry the driver's label; the ID token's `aud` is checked against the requesting client's ID. A GitHub token cannot be presented to the Google driver — the exchange is per-provider by construction.
- **Replay of a callback:** the state is consumed single-use (`session.pull`), so a captured callback URL works at most once, and only in the session that started it.
- **Timing oracles on the state:** constant-time `ct_eq` over the presented vs stored state (framework `mod.rs:505-510`).
- **SQL injection / XSS / CSRF on the crate's routes:** no database, no HTML rendering; the callback route has no session-cookie auth of its own (the session holds the login state, not a user), so there is no CSRF surface beyond the login-CSRF shape above.
- **Facebook profile injection:** the driver's `id` defaults to `""` when missing and the framework rejects an empty-id profile (`mod.rs:562-564`); all other fields are optional strings read with `as_str`, so a non-string field is ignored rather than misparsed. The `raw` field carries the provider's JSON verbatim, as documented.

---

## Proposed features (ranked by value vs effort)

Proposals only — none implemented.

| # | Feature | Value | Effort | Notes |
|---|---|---|---|---|
| 1 | Bump the Facebook Graph API pin off dead v19.0 (A-M1) | Highest — the crate's only original driver runs on a removed version | Low (version strings + verify the `/me` fields) | Check the current version and the field shapes; add a test asserting the pin. |
| 2 | Fix the Facebook email verification claim (A-M2) | High — the verified flag is the account-linking key | Low (document the basis, or stop asserting it) | Needs the user's word on whether Facebook's signup verification is the basis. |
| 3 | Test the Facebook `user()` and the real flow (A-M4) | High — the crate's only network call is untested | Low–Medium (mock HTTP or the testbed's mock OAuth server) | The testbed's mock driver already exists; the crate's tests could use it. |
| 4 | Use `Client::for_provider()` in the Facebook driver (R-L1) | Medium — aligns with the framework's deliberate hardening | Trivial (one call) | Public, doc-hidden API. |
| 5 | Document the no-stateless limitation (A-M3) | Medium — sets the expectation for mobile/API clients | Trivial (README line) | A real stateless mode is a framework change, not a crate fix. |
| 6 | Log denied / invalid-state callbacks (A-L7) | Medium — makes login attacks detectable | Low (log facade choice is the question) | Must never log the code or the state. |
| 7 | Throttle the login routes (A-L6) | Low | Trivial | Framework `Throttle` middleware, as cashier did. |
| 8 | Fix the README path + publishable packaging (A-M5) | Low–Medium — the crate cannot be published as-is | Low (explicit version/edition/license + include list) | Same fix passport/sanctum/cashier got; README path without `/rupirate/`. |
| 9 | List custom drivers in `Socialite::drivers()` (A-L2) | Low | Low–Medium (needs framework access to the registry) | The registry is `pub(crate)` in the framework — may not be doable in-crate. |
| 10 | `SOCIALITE_ROUTES=false` + prefix tests, red-team tests (A-M4) | Low | Low | Regression tests for the proof above (forged callback → 403) belong here. |

---

## Open questions

1. **Facebook Graph API version (A-M1):** bump the pin to v25.0 or v26.0 (current as of December 2026)? And should the version be a constant the tests assert, so the next sunset is caught?
2. **Facebook email verification (A-M2):** keep `verified: true` on the documented basis that Facebook verifies the primary email at signup, or stop asserting it (mark it unverified and let the app decide)? The framework's own convention is to mark verified only when the provider attests it in the response.
3. **Stateless logins (A-M3):** document the limitation only, or is a stateless mode wanted (a framework change, not a crate fix)? Upstream Socialite has `stateless()`.
4. **The default callback (A-L1):** leave it returning the profile as JSON (a demo that proves the login worked), or should it do more — and if so, what, given the crate has no user model to log in?
5. **Audit logging (A-L7):** which log facade, and what is logged for logins, denials, and invalid-state callbacks? (Must exclude the code and the state by construction.)
6. **Publishing (A-M5):** publish 0.2.0 on crates.io after the fix (which needs the standalone Cargo.toml fix first), or keep it unpublished for now? The README currently says "Not on crates.io yet" with the `/rupirate/` path — both need updating either way.
7. **Testbed verification:** should Step C re-run the QA mock-OAuth flow (redirect 302, forged callback 403, full login through the testbed's mock server at 18080) against the fixed crate, including a real (non-fake) callback?

---

## Blocked / not run

- **No Tier 3 sandbox tests were run.** Two live proofs *were* run as a temporary test file (`tests/proof_tmp.rs`): a forged callback without a started login → 403, and a callback with no query at all → 403. Both passed, proving the state check through the crate's own routes with the real (non-fake) flow. The file was deleted afterwards and the working tree is clean.
- **No real-IdP flow was run** (still true from QA): a full login against Google, GitHub, Microsoft, or Facebook needs real credentials and a real provider, which is forbidden. The framework's flow was verified by reading its source and by the mock-OAuth evidence (QA's forged callback → 403, the testbed's mock server).
- **Three items marked unverified:** whether Meta's version fallback (removed versions answered under the next usable version) applies to the `/me` endpoint the same way it applies to the general Graph API (the search results describe the general behaviour; the `/me` call was not run against Facebook); whether `url::to` (used for the configured redirect URI) validates or normalizes its input (the function was not located in the framework source read); and whether the framework's session has any fixation protection beyond the session store itself (not read in detail).
- **A fresh `cargo audit` could not run** (registry unreachable from this VM); the dependency verdict rests on the recorded workspace audit plus the `cargo tree` output.
- Nothing else blocked the audit: all crate files, the framework's social module (mod, drivers, providers, fake, config), the testbed's social wiring, and QA/FIX reports were read; the full test suite (7 tests) plus clippy and fmt were run green (see header).
