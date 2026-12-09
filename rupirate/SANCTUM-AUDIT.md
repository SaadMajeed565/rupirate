# Sanctum audit — Step A (audit) + Step A2 (red-team)

- **Crate:** `~/workspace/rupirate/rupirate-sanctum/` (`rupirate-sanctum` 0.1.0, personal access tokens on `laravel-rust` 0.1.4)
- **Auditor:** Panda, re-read from scratch. The whole crate was read line by line — every `src/` file, the one migration, the full test file, README, CHANGELOG, and Cargo.toml (1,089 lines total). Every finding below was verified against the code I read myself; the two headline findings were additionally proven by live throwaway tests (written, run, then deleted — see R-H1 and R-M1).
- **Date:** 2026-12-04
- **Commit audited:** `e852abb` ("Sync from GitHub Larust af2228b (Claude hardening: batch-1/batch-2, permission, settings doctests, response-cache, testbed artifact ignores)") — the last commit that touched this crate; the working tree is clean. No code was changed by this audit.
- **Verification runs (mine, not inherited):** `cargo test -p rupirate-sanctum` — 3 lib unit tests + 9 integration tests pass, 0 failed; 5 doctests ignored. `cargo clippy -p rupirate-sanctum --all-targets` — clean, no warnings. `cargo audit` (workspace) — 3 vulnerabilities, none in this crate's tree (see "Dependency audit" below).
- **Background read (context only):** `~/workspace/rupirate/PASSPORT-AUDIT.md` (format and severity scale), `~/workspace/rupirate/HARDENING-LOG.md`, `~/workspace/rupirate/QA-REPORT.md` and `FIX-REPORT.md` (sanctum sections).
- **Conventions:** every finding cites `file:line`. Anything not verified by reading code or running a test is marked **unverified**. Severity is impact × likelihood in this crate as written, not in a hypothetical hardened deployment.

## Summary — finding counts

| Section | Critical | High | Medium | Low | Total |
|---|---|---|---|---|---|
| Step A — audit (production readiness, quality, tests, docs) | 0 | 0 | 4 | 5 | 9 |
| Step A2 — red-team (attack traces) | 0 | 1 | 1 | 10 | 12 |
| **Total** | **0** | **1** | **5** | **15** | **21** |

Headline: the crate's basics are sound — secrets are CSPRNG-generated (ChaCha12, unbiased over 62 chars, ~238 bits), only SHA-256 hashes are stored, the secret check is genuinely constant-time via `subtle` 2.6.1, the guard fails closed, and the request context is task-local so the stashed token id cannot leak across requests. There is one High, and it is real and proven live: the guard never checks `tokenable_type`, so a token minted for one user model authenticates as a different user model with the same id. The rest is a tail of Mediums (no audit logging, tokens that never expire by default with no way to list them, missing indexes, test gaps) and Lows. No new Critical was found. Sanctum is a much smaller surface than passport (560 lines of `src/` vs 2,484, no routes or endpoints of its own), so a shorter list is expected, not a sign of a lighter pass.

## Framework facts verified (read the framework source, not assumed)

- **Randomness is real and unbiased.** `rand-0.9.5/src/rngs/thread.rs:194`: `ThreadRng` implements `CryptoRng`; its docs (`thread.rs:54-59`) say automatic seeding via `OsRng` with periodic reseeding, "The currently selected algorithm is ChaCha (12-rounds)". `rand-0.9.5/src/distr/other.rs:137-149`: `Alphanumeric` samples uniformly over 62 chars via rejection sampling (top 6 bits of a `u32`, reject `>= 62`). A 40-char secret is ~238 bits. `rand::rng()` returns that `ThreadRng`.
- **Constant-time compare is real.** Same `subtle` 2.6.1 slice `ct_eq` verified for passport (`subtle-2.6.1/src/lib.rs:313-330`): short-circuits only on length mismatch, then examines every byte. Sanctum's `verify_hash` (`src/sanctum.rs:189-195`) compares the 64-hex stored hash against the 64-hex hash of the presented secret, so the lengths always match for well-formed rows.
- **The request context is task-local.** `laravel-rust-core-0.1.4/src/context/mod.rs:31`: `tokio::task_local! { static CURRENT: Context; }`, and the module docs say the context is "one unit of work: a request, a console command, a job". The token id the guard stashes with `context::add` (`src/guard.rs:73`) therefore cannot leak into another request. Cleared as a concern, not a finding.
- **Bearer parsing is sane.** `laravel-rust-http-0.1.4/src/http/request.rs:546-552`: `bearer_token()` splits on the first space, matches the scheme case-insensitively, trims leading whitespace on the token, and returns `None` for an empty token. (It does not trim trailing whitespace — a trailing space makes the token fail closed, not open.)
- **`update!` is a partial update.** `laravel-rust-model-macros-0.1.4/src/write.rs:114-141`: `update!(token { last_used_at: ... })` expands to `model.update().last_used_at(value)`, and the generated `update()` (`model.rs:790-795`) writes "the columns that changed". The `last_used_at` refresh in `find_token` rewrites only that column, not the whole row.
- **`#[model]` derives `Debug` and `Serialize`.** `laravel-rust-model-macros-0.1.4/src/model.rs:1410-1414`: `derives()` adds `#[derive(Clone, Debug, Serialize)]` to every model struct. So `PersonalAccessToken` prints and serializes its stored hash — see R-L10.
- **`Timestamp` is jiff's, and expiry arithmetic is checked-ish.** `laravel-rust-core-0.1.4/src/time/mod.rs:4-10` re-exports `jiff::Timestamp` and `jiff::ToSpan`. `(n).minutes()` builds a jiff `Span`; `Timestamp::now() + span` panics if the result is out of range (jiff behaviour). See A-L2.

## Dependency audit

- `cargo tree -p rupirate-sanctum --depth 1`: direct deps are `laravel-rust` 0.1.4, `rand` 0.9.5, `serde` 1.0.229, `serde_json` 1.0.154, `sha2` 0.11.3, `subtle` 2.6.1. No advisory hits any of them.
- The workspace `cargo audit` reports 3 vulnerabilities (calamine 0.38 RUSTSEC-2026-0628, lopdf 0.35 RUSTSEC-2026-0187, rsa 0.9.10 RUSTSEC-2023-0071) plus 9 unmaintained warnings — none is in sanctum's tree.
- **RUSTSEC-2026-0097 (rand unsound with a custom logger using `rand::rng()`) does NOT hit sanctum.** The advisory's patched ranges are `>= 0.10.1`, `< 0.10.0, >= 0.9.3`, `< 0.9.0, >= 0.8.6`; sanctum resolves to rand **0.9.5**, which is patched. The vulnerable copy in the workspace lock is rand **0.7.3**, pulled by `phf_generator → kuchiki → printpdf` (the pdf crate's tree), not by sanctum.

---

## Step A — Audit findings

### Medium

**A-M1 — No audit logging anywhere in the crate.**
Grep for `log::`, `tracing::`, `println!`, `eprintln!`, `dbg!` across `src/` returns nothing. Token creation (`src/sanctum.rs:70-103`), successful and failed authentication (`src/sanctum.rs:105-127`, `src/guard.rs:66-80`), revocation (`src/sanctum.rs:129-144`), and pruning (`src/sanctum.rs:146-153`) are all invisible. This is good for leak-avoidance (nothing sensitive can be logged) but bad for incident response: a leaked token being used is undetectable, and there is no record of who minted or revoked what, when. Same class as passport A-M3, same rating.

**A-M2 — Tokens never expire by default, and there is no way to list a user's tokens.**
`src/config.rs:11-12` (`expiration_minutes` default `0`) and `src/sanctum.rs:80-85`: `None` expiry means "no expiry when that is `0`". A leaked token is valid forever unless someone revokes it — and revoking it requires knowing which token leaked, but the public API has no list method (`src/sanctum.rs:42-153` exposes `create_token`, `find_token`, `revoke`, `revoke_all_for`, `prune_expired`, `current_token` — no `list_tokens_for_user`). The plaintext is shown once at creation and cannot be recovered, so an operator who did not record the token id at creation time cannot name the token to revoke; the only coarse tools are `revoke_all_for` (nukes every token, including live CI/CLI ones) and `prune_expired` (only expired rows). The never-expire default matches upstream Laravel Sanctum and is documented in the README, so the fix is not necessarily to change the default — it is docs/ops guidance (set `SANCTUM_EXPIRATION`, record token ids at creation) plus a list API. Rated Medium because the two halves compound: infinite lifetime × no enumeration.

**A-M3 — Migration has no indexes (except PK/unique) and no down migration.**
`database/migrations/2026_12_02_000000_create_personal_access_tokens_table.rs:1-17`. The `token` column is `unique` (indexed), and `find_token` looks up by PK id, so the hot path is fine. But `revoke_all_for` (`src/sanctum.rs:135-144`) filters on `(tokenable_type, tokenable_id)` and `prune_expired` (`src/sanctum.rs:146-153`) filters on `expires_at` — both unindexed, so both full-scan the table on every call. No FK to the users table either (polymorphic `tokenable_type`/`tokenable_id` cannot FK, which is inherent to the design — noted, not demanded). There is also no down/rollback migration — only the `migrate` function. Same class as passport A-M2, same rating; smaller table, smaller blast radius.

**A-M4 — Test gaps: the High finding has no test, and several negative paths are untested.**
`tests/package.rs:1-343` covers 9 integration tests (all happy/near-happy paths plus guard 401s and ability allow/deny) and `src/sanctum.rs:199-229` adds 3 unit tests. Untested (verified by grepping the test files for the names — none appear):
- Multi-model guard behaviour: no second user model exists in the tests, so the R-H1 cross-type confusion has no test — the bug ships silently, and a fix would have no regression test.
- `CheckAbilities::new([])` / `CheckAbility::new([])` — the R-M1 vacuous-truth behaviour is untested.
- `Sanctum::current_token()` / `current_token_id()` (`src/sanctum.rs:53-67`) — never called in tests.
- A token for a deleted user: the guard path (`find` returns `None` → 401) is untested.
- Guard with an expired token at the HTTP level (only service-level `find_token` is tested, `tests/package.rs:170-189`).
- Non-default config: no test sets `SANCTUM_EXPIRATION` to a nonzero value, so the expiry-default path (`src/sanctum.rs:80-85`) is untested.
- CLI failure paths: `sanctum:prune-expired` is tested only on success (`tests/package.rs:264-269`).
- All 5 doctests are `ignore`d and never execute (`src/lib.rs`, `src/guard.rs`, `src/middleware.rs`, `src/provider.rs`) — if an example rotted, nothing would catch it.
- Concurrency: no test authenticates with the same token concurrently (the `last_used_at` update race has no regression test even as a known-failing one).
Rated Medium rather than passport A-H1's High because the core paths — guard allow/deny at HTTP level, both ability middlewares in both directions, expiry, revocation — *are* tested here; the gaps are around the edges and the one High.

### Low

**A-L1 — No input validation or length caps on `create_token` inputs.**
`src/sanctum.rs:70-103` accepts any `name` (unbounded length), any `abilities` (unbounded count and length, stored verbatim as JSON), and any `expires_at` (including the far past — creating an already-dead token — and the far future). Abilities are not normalized: `"read"` and `"Read"` and `"read "` are three different abilities, and a `"*"` in the list grants everything (`src/models.rs:47-50`). The inputs come from trusted app code, not the network, so this is Low, not passport A-M1's Medium — but a note in the README (abilities are exact, case-sensitive strings; never pass user input through as abilities) would close the footgun. No `user_id` existence check is needed (the caller passes a loaded user object).

**A-L2 — Token-lifetime arithmetic can wrap or panic on extreme config.**
`src/sanctum.rs:82` (`(self.config.expiration_minutes as i64).minutes()`): a `u64` config value above `i64::MAX` wraps negative on the `as i64` cast, producing an expiry in the past (fail-closed: the token is born expired). A large-but-valid value makes `Timestamp::now() + span` panic in jiff when the result is out of range, failing the `create_token` call with a 500. Host-controlled config only, defaults are sane — Low. No live repro was run (would need a scratch harness with a giant config value); the arithmetic is evident from the code and jiff's documented panic-on-overflow. Same class as passport A-L2.

**A-L3 — Corrupt abilities JSON is silently coerced to no abilities.**
`serde_json::from_str(&self.abilities).unwrap_or_default()` in `src/models.rs:39-41` (`abilities_list`). A corrupt `abilities` column becomes "no abilities" instead of an error — fail-closed (the token grants nothing), but it masks database corruption and makes debugging harder. Same pattern as passport A-L4. Low.

**A-L4 — `tokenable_type` is a full module path, so moving the user model silently breaks `revoke_all_for`.**
`src/sanctum.rs:86` stores `std::any::type_name::<U>()` — e.g. `app::models::User`. If the app refactors the model into another module, the stored type no longer matches, and `revoke_all_for` (`src/sanctum.rs:135-144`) filters on the new name and deletes 0 rows with no error. A "revoke all tokens" operation that silently revokes nothing is a quiet security failure. Low (refactors are infrequent, and the failure is silent rather than open).

**A-L5 — CHANGELOG is stale.**
`CHANGELOG.md:1-14` has only the 0.1.0 entry (2026-12-02). Since then the crate changed: `e852abb` touched `guard.rs`, `lib.rs`, `provider.rs`, `sanctum.rs`, and `tests/package.rs` (50 insertions), `5a0ae60` touched `guard.rs` and `sanctum.rs`, and `9837c8d` changed the README install block — none of it recorded. A reader cannot tell what changed after 0.1.0. Low.

### Step A — verified good (not findings)

- Randomness: `rand::rng()` is ChaCha12 `ThreadRng`, OsRng-seeded, `CryptoRng`; `Alphanumeric` is unbiased rejection sampling over 62 chars; secrets are 40 chars (~238 bits). Verified in `rand-0.9.5` source (see "Framework facts verified"). rand 0.9.5 is patched for RUSTSEC-2026-0097.
- Only hashes stored: `hash_secret` (`src/sanctum.rs:183-187`) is SHA-256 hex; the plaintext `{id}|{secret}` is shown once at creation and cannot be recovered (`src/sanctum.rs:27-37`).
- Constant-time compare: `verify_hash` (`src/sanctum.rs:189-195`) delegates to `subtle::ConstantTimeEq` over two 64-hex strings (same `subtle` 2.6.1 verified for passport).
- Guard fails closed: no bearer token → `None` (`src/guard.rs:67-69`); unknown id, wrong secret, or expired token → `None` (`src/sanctum.rs:105-127`); deleted user → `find` returns `None` → `None` (`src/guard.rs:79`). The 401s are asserted in tests (`tests/package.rs:283-306`).
- Abilities middleware fails closed: no token in context → `None` → 403 (`src/middleware.rs:40-47`, `src/middleware.rs:64-71`).
- Request context is task-local: the stashed token id cannot leak across requests (verified in framework source).
- `update!` is a partial update: the `last_used_at` refresh writes only that column.
- No `unsafe` blocks in the crate. No `TODO`/`FIXME`/`todo!`/`unimplemented!` in `src/` or `tests/`. No `unwrap()`/`expect()` on request-path code in `src/` (only in unit tests, `src/sanctum.rs:224-227`).
- `NewAccessToken` derives nothing — the plaintext token has no `Debug`/`Display` impl to leak through, and the crate logs nothing at all.
- Clippy clean; tests green (see header).

---

## Step A2 — Red-team pass

### Threat model

**Assets:** personal access tokens (64-char-equivalent bearer, `{id}|{secret}`, 40-char secret ~238 bits); the user identity a token confers; granted abilities (the authorization itself); `last_used_at` / token metadata.

**Entry points:** the application's API routes guarded by `SanctumGuard` (network, `Authorization: Bearer` header); `Sanctum::create_token` / `revoke` / `revoke_all_for` (trusted app code, not network); the `sanctum:prune-expired` CLI (operator shell); env var `SANCTUM_EXPIRATION` and config file (host); the `personal_access_tokens` table (DB). The crate exposes **no routes and no HTTP endpoints of its own** — every network-facing decision happens in the app's routes through the guard and the abilities middleware. SPA cookie auth is explicitly not built (README "Limitations"), so there is no cookie/CSRF surface in this crate.

**Trust boundaries:** (1) network attacker ↔ bearer-guarded routes (no auth needed to *attempt*); (2) one user model ↔ another user model (the `tokenable_type` boundary — the guard does not enforce it, see R-H1); (3) app code ↔ token plaintext (shown once, then unrecoverable); (4) DB dump holder ↔ hashes only (safe by design).

**Likeliest attack paths, ranked:**
1. Hold a low-privilege user model's token, present it to a high-privilege user model's guard — authenticate as the wrong principal (R-H1).
2. Steal a bearer token — fully usable, forever by default, with no binding and no audit trail (R-L3, A-M1, A-M2).
3. Flood bearer-guarded routes with guesses — each attempt costs the app a DB lookup (R-L4).
4. Misconfigure an abilities list (empty, or `"*"` from untrusted input) — an open or over-broad gate (R-M1, A-L1).

### High

**R-H1 — The guard never checks `tokenable_type`: a token for one user model authenticates as another user model with the same id.**
- *Where:* `src/guard.rs:66-80` (`user()`): finds the token by id, checks the secret and expiry, then loads the user with `id_from_string::<U::Key>(&token.tokenable_id)` and `laravel::model::__query::<U>().find(id)`. `token.tokenable_type` is never read — grep for `tokenable_type` in `src/` finds only the write at creation (`src/sanctum.rs:86`) and the filter in `revoke_all_for` (`src/sanctum.rs:138`). `Sanctum::current_token()` (`src/sanctum.rs:59-67`) and both ability middlewares inherit the same blind spot, since they reload the token by the stashed id.
- *Attack (proven live, not just code-read):* (1) The app has two `Authenticatable` models — the documented, intended configuration; the guard is generic over `U` precisely so apps can use several ("The guard loads the user with the model's own `find`, so it works for any model user", `src/guard.rs:47-48`). Take `User` and `Admin`, both with id 1 (both tables start at 1). (2) Attacker holds a token minted for the regular `User` (abilities `["*"]`, the documented "grants everything" pattern). (3) Attacker presents it to a route guarded by `SanctumGuard::<Admin>`. The guard finds the token, verifies the secret, loads `Admin` id 1 — a different person — and authenticates the request as that admin. The `tokenable_type` field says the token belongs to `User`; nothing looks at it.
- *Proof:* a throwaway test file (`tests/proof_tmp.rs`, deleted after running) built an app with `User` and `Admin` models, minted a `["*"]` token for `User` id 1, and called the admin-guarded route with it. Result: **200, responding as `admin@example.com`** — the user's token authenticated as the admin. Both assertions in the proof file passed; the file was deleted and the tree is clean.
- *Impact:* authentication as the wrong principal — privilege escalation from any low-privilege user model to any higher-privilege model sharing the id space. In Laravel Sanctum (PHP) this cannot happen: the token's `tokenable` *is* the user, there is no separate load-by-id step, so type confusion is impossible by construction. This crate reintroduced the gap by splitting the lookup into "find token, then load user by id". *Severity:* High (not Critical: it needs a multi-model app, and the single-model case — the common one — is unaffected). *Confidence:* proven (live test + code-reading).
- *Fix:* in the guard, after loading the token, require `token.tokenable_type == std::any::type_name::<U>()` before loading the user; return `None` on mismatch. Same check belongs in `current_token()` if it is to be trusted as "the token that authenticated this request". Add a regression test with two user models (the proof test above is the shape — resurrect it as a permanent test).
- *Secondary effect, same root cause:* a token minted for a string-id user type, presented to an i64-key guard, makes `id_from_string::<U::Key>` fail and the `?` at `src/guard.rs:76` propagates a 500 instead of a clean 401 — a crash path and a (minor) oracle that the token exists for another type. The type check fixes this too.

### Medium

**R-M1 — `CheckAbilities::new([])` lets every authenticated token through (vacuous truth).**
- *Where:* `src/middleware.rs:33-48` (`CheckAbilities::handle` → `token.can_all(&self.abilities)`); `src/models.rs:53-56` (`can_all` is `abilities.iter().all(|ability| self.can(ability))` — `all()` on an empty iterator is `true`). `CheckAbility` (`can_any`) fails closed on empty (`any()` of empty is `false`), so only the all-version has the hole.
- *Attack/misconfiguration:* a developer builds the ability list dynamically (from config, from a route parameter, from a helper that returns an empty list for "no restriction") and ends up with an empty list. The route is then open to any valid token — including a `["read"]`-only token on a route the developer believed was ability-gated. The guard still requires *a* valid token, so this is not unauthenticated access — but the ability gate the developer thought they had is silently absent.
- *Proof:* the same throwaway test file (`tests/proof_tmp.rs`, deleted after running) put a route behind `CheckAbilities::new(Vec::<String>::new())` under the `User` guard and called it with a `["read"]`-only token. Result: **200, "open ok"**. Proven live.
- *Impact:* a silent open gate on any route whose ability list is accidentally empty. *Severity:* Medium (requires a misconfiguration, but the misconfiguration is easy, silent, and the middleware's doc — "Let through only requests whose token grants every listed ability" — does not warn that zero listed abilities means "let everything through"). Note Laravel PHP Sanctum has the same vacuous behaviour (its loop simply never denies), so this is parity with upstream — but parity with a footgun is still a footgun. *Confidence:* proven.
- *Fix:* deny when `self.abilities` is empty (or document loudly that an empty list means "any authenticated token"). Add a regression test: empty-list route + low-privilege token → 403.
- *Regression test:* the proof test above is the shape (resurrect as a permanent test).

### Low

**R-L1 — `current_token()` reloads the token without re-checking expiry.**
- *Where:* `src/sanctum.rs:59-67` (`PersonalAccessToken::find(id)`, no `is_expired()` check) — used by both ability middlewares (`src/middleware.rs:40-47`, `src/middleware.rs:64-71`) and exposed as public API. The guard already validated expiry at auth time, so the only gap is a token whose expiry passes *between* the guard and the middleware inside one request (sub-second to seconds), or a token revoked mid-request by the app's own code and then re-read via `current_token()`. Narrow window, fail-open direction. *Severity:* Low. *Fix:* re-check `is_expired()` in `current_token()` (cheap; also re-check revocation is impossible — revocation deletes the row, so `find` already returns `None` for revoked tokens).

**R-L2 — Token secrets are hashed with fast, unsalted SHA-256.**
- *Where:* `src/sanctum.rs:183-187` and `src/sanctum.rs:86`. A stolen DB dump lets an attacker offline-brute-force the hash — but the secret is a 40-char CSPRNG value (~238 bits), so brute force is infeasible, and the hash is not the token itself. A slow hash (Argon2/bcrypt) or pepper would still be defense-in-depth if secret generation ever changed. *Severity:* Low. *Confidence:* confirmed (same class as passport R-L1, same rating).
- *Fix:* consider a peppered/slow hash at the next schema change; do not change silently (it changes the stored format).

**R-L3 — No token binding: a stolen bearer token is fully usable.**
- *Where:* `src/guard.rs:66-80` and `src/sanctum.rs:105-127` accept any valid bearer token, with no DPoP/mTLS/certificate binding. This is standard bearer-token behaviour and matches the crate's design, so it is a documented limitation rather than a bug — but it is why every token disclosure in this report (R-H1, A-M2) is full compromise rather than partial. *Severity:* Low (accepted design). *Confidence:* confirmed.

**R-L4 — No rate limiting on bearer authentication; each attempt costs a DB lookup.**
- *Where:* the guard (`src/guard.rs:66-80`) does a `PersonalAccessToken::find(id)` plus a SHA-256 on every request with a bearer token, and `find_token` does a `last_used_at` UPDATE on every success. There is no throttle, attempt counting, or lockout in the crate — and the crate cannot easily add one, since it exposes no routes of its own; throttling belongs to the app's routes or the framework. Per-attempt guessing of a 238-bit secret is infeasible, so this is a DoS/robustness issue, not a brute-force issue: an attacker can force unbounded DB SELECTs (and, with a valid token, unbounded UPDATEs) by flooding bearer-guarded routes. *Severity:* Low. *Fix:* README guidance — rate-limit bearer-guarded routes (framework throttle, if one exists) and monitor auth failures (see A-M1).

**R-L5 — Token-id existence is observable via timing.**
- *Where:* `src/sanctum.rs:105-127` (`find_token`): an unknown id returns `None` after one DB lookup; a known id does the same lookup *plus* a SHA-256 *plus* a `last_used_at` UPDATE (a write). The timing difference is measurable, so an attacker can enumerate which token ids exist. The ids are sequential (`table.id()`), so enumeration is cheap — but knowing an id exists is useless without its 238-bit secret. *Severity:* Low.
- *Fix:* none proportionate; noted for completeness. (A constant-time-shaped lookup would not remove the DB round-trip difference.)

**R-L6 — Unbounded bearer input is hashed and looked up without a length cap.**
- *Where:* `src/sanctum.rs:105-127` (`find_token` hashes whatever secret string follows the `|`), `src/guard.rs:67` (`bearer_token()` returns the raw header value). A multi-megabyte `Authorization` header value is SHA-256-hashed (linear cost) and looked up. Whether the framework caps header/body sizes is **unverified**. *Severity:* Low. *Confidence:* confirmed-code / unverified-cap (same class as passport R-L5).
- *Fix:* reject bearer tokens / secrets over a sane length (e.g. 256 chars; real values are 41–42 chars) with a 401 before hashing.

**R-L7 — Every successful authentication performs a DB write (`last_used_at`).**
- *Where:* `src/sanctum.rs:119-124` — `update!(token { last_used_at: Timestamp::now() })` on every `find_token` success, with the error swallowed (`let _ =`). This is upstream Laravel behaviour (Sanctum PHP updates `last_used_at` too) and the doc says so ("best effort"). Consequences: write amplification on every API call (a read-heavy API becomes write-heavy on the token row), and on SQLite — single-writer — concurrent requests serialize on the token row's write lock, which is a throttle/DoS vector under load. The swallowed error also means a failing write is silent. *Severity:* Low (upstream parity; the failure mode is slowness, not a bypass).
- *Fix:* document the write-per-request cost; consider making the refresh opt-in or sampled in a future version.

**R-L8 — Deleting a user leaves orphaned tokens; `find_token` still returns them.**
- *Where:* no FK and no cascade (the migration has none, and polymorphic `tokenable_*` cannot FK). Deleting a user row leaves that user's tokens in `personal_access_tokens`. The guard still returns `None` (the user `find` fails — fail-closed, verified by reading `src/guard.rs:79`), but `Sanctum::find_token` at the service level returns `Some` for an orphaned token, and `prune_expired` only deletes expired rows, so orphaned non-expired tokens accumulate forever. An operator cannot clean them up except by `revoke_all_for` on a user object that no longer exists. *Severity:* Low.
- *Fix:* document that user deletion must also call `revoke_all_for` (before deleting the user), or add a `prune_orphaned` helper — which needs an app hook, since the crate cannot know which users exist.

**R-L9 — Middleware ordering is fail-closed but silently confusing.**
- *Where:* `src/middleware.rs:40-47` — `CheckAbilities` reads the token id from the context, which only the guard sets (`src/guard.rs:73`). If an app places `CheckAbilities` *before* `Authenticate::via::<SanctumGuard<User>>()` in the middleware stack, the context is empty and every request gets 403 — even with a valid token. Fail-closed (safe), but the failure gives no hint that the ordering is wrong. The docs show the correct order (`src/middleware.rs:12-21`, README) but never state that the order is required. *Severity:* Low. *Fix:* one sentence in the docs ("put the guard first — the abilities middleware reads the token the guard stashed").

**R-L10 — `PersonalAccessToken` derives `Debug` and `Serialize` over the stored hash.**
- *Where:* the `#[model]` macro adds `#[derive(Clone, Debug, Serialize)]` to every model struct (verified in `laravel-rust-model-macros-0.1.4/src/model.rs:1410-1414`), so `{:?}` on a `PersonalAccessToken` prints the `token` field — the stored SHA-256 hash — and serializing one (e.g. returning it from a handler by mistake) emits the hash as JSON. The hash cannot be used to authenticate (the guard hashes the presented secret and compares), so this is not a live credential leak — but it is a credential-adjacent value that must never reach logs or responses, and nothing in the crate prevents it. Contrast `NewAccessToken`, which derives nothing (good — the plaintext has no `Debug`/`Display` to leak through), and passport's `ClientRow`, which hand-writes a redacting `Debug`. *Severity:* Low (latent; no in-crate `{:?}` formatting of a token exists — the crate logs nothing at all).
- *Fix:* hand-write `Debug` for `PersonalAccessToken` printing `"[redacted]"` for the `token` field, mirroring passport's `ClientRow` fix; consider `#[serde(skip)]` on the field or a note in the docs.

### Step A2 — checked and not vulnerable (no finding)

- **SQL injection:** no raw SQL in the crate; every query goes through the model/query builder (`src/sanctum.rs`, `src/guard.rs`).
- **Timing oracles on the secret itself:** fixed by construction — `subtle` `ct_eq` over two 64-hex strings; only lengths leak on corrupt rows (see "Framework facts verified").
- **Open redirects / SSRF / path traversal:** the crate has no routes, no HTTP client, and no filesystem access.
- **Stored XSS:** no HTML rendering in the crate.
- **CSRF:** bearer-only auth, no cookies; SPA cookie auth is explicitly not built. If the app uses the framework's session guard for browser sessions, CSRF is the framework's job.
- **Cross-request context leak:** **cleared** — the context is `tokio::task_local!`, one per unit of work (verified in framework source).
- **`rand::rng()` unsoundness (RUSTSEC-2026-0097):** **cleared for this crate** — sanctum resolves to rand 0.9.5, inside the patched range; the vulnerable 0.7.3 copy belongs to another crate's tree.
- **Token-id enumeration → forgery:** the id is sequential and visible in the plaintext token, but forging still needs the 238-bit secret. The residual oracle is R-L5 (Low).
- **Integer overflow in token math:** covered as A-L2 (config-controlled, Low).
- **Parsers present / fuzzing:** the crate has no hand-written parsers — it relies on the framework's header parsing, `serde_json`, and `split_once('|')`. None is fuzzed *by this crate*; fuzzing them is framework-level work. Noted, no finding.
- **Log/header/template injection:** no logging exists (A-M1); no attacker data is placed in response headers; no templates exist.

---

## Proposed features (ranked by value vs effort)

Proposals only — none implemented.

| # | Feature | Value | Effort | Notes |
|---|---|---|---|---|
| 1 | Check `tokenable_type` in the guard (and `current_token`) | Highest — closes the High | Low (one comparison + tests) | The proof test is the regression test; resurrect it as a permanent test. |
| 2 | List-tokens API for users (+ revoke by id) | High — makes A-M2's revocation story real | Low–Medium (query + tests) | Lets an operator find the leaked token instead of nuking all of them. |
| 3 | Deny on an empty ability list in `CheckAbilities` | Medium — closes R-M1 | Trivial | One check + test; needs the open question 2 answered. |
| 4 | Audit logging (creation, failed auth, revocation) | Medium — makes abuse detectable | Low–Medium (log facade choice is the question) | Must never log token/secret values; see A-M1. |
| 5 | Indexes on `(tokenable_type, tokenable_id)` + `expires_at` | Medium — perf | Low (one migration) | Needs a migration-numbering decision. |
| 6 | Redacting `Debug` for `PersonalAccessToken` (R-L10) | Low–Medium — removes a latent leak class | Trivial | Mirror passport's `ClientRow` fix. |
| 7 | Length caps on bearer input + name/abilities (R-L6, A-L1) | Low–Medium — DoS/robustness | Low | Reject over-long values before hashing/storing. |
| 8 | `current_token()` re-checks expiry (R-L1) | Low | Trivial | Closes the intra-request window. |
| 9 | Rate-limit guidance in the README (R-L4) | Low | Docs only | Point at the framework throttle if one exists. |
| 10 | Token binding (DPoP, RFC 9449) | High value, high effort | High | Future; not for this hardening pass. |

---

## Open questions

1. **Guard type check (R-H1):** should the guard strictly require `tokenable_type == type_name::<U>()` (a behaviour change — any app relying on cross-type auth, however unlikely, breaks), or should it be opt-in / behind a config flag?
2. **Empty ability list (R-M1):** should `CheckAbilities::new([])` deny (fail-closed), or is "empty list = any authenticated token" a supported use that should be documented instead?
3. **Never-expire default (A-M2):** should the default change, or stay at upstream Laravel parity with docs guidance + a list API?
4. **Audit logging (A-M1):** which log facade, and what is the retention/PII policy for auth events? (Must exclude token/secret values by construction.)
5. **`current_token()` re-validation (R-L1):** re-check expiry on every call, or leave it as a raw lookup and document that callers must check?
6. **Migration policy (A-M3):** are index additions shipped as new migrations, and is a down-migration convention wanted?
7. **Orphaned tokens (R-L8):** should user deletion be documented as "call `revoke_all_for` first", or should the crate offer a `prune_orphaned` hook for apps to wire into their user-deletion path?

---

## Blocked / not run

- **No Tier 3 sandbox tests were run.** Two live proofs *were* run as a temporary test file (`tests/proof_tmp.rs`): the cross-type authentication (R-H1) and the empty-abilities gate (R-M1). Both passed, proving the findings; the file was deleted afterwards and the working tree is clean. A concurrent-load repro for the `last_used_at` write contention (R-L7) was not run — the write-per-request shape is confirmed by code-reading, and a load repro was not proportionate for a Low.
- **Two items marked unverified:** whether the framework caps `Authorization` header sizes (R-L6), and whether jiff's `Timestamp + Span` panics on the extreme `expiration_minutes` values (A-L2) — both are code-reading plus framework-docs, no live probe.
- Nothing else blocked the audit: all crate files, the design proposal, QA/FIX reports, and the framework sources for `context` scoping, `bearer_token`, `update!`, `#[model]` derives, `rand` 0.9.5, and `subtle` were read; the full test suite (12 tests) and clippy were run green (see header).
