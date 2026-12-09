# PHASE 0.5 — Report: baseline, tooling, and unblocking fixes

**Date:** 2026-12-03
**Scope:** `~/workspace/rupirate/` (55 crates) + `~/workspace/rupirate-testbed/` + `~/workspace/.github/` (CI file)
**Method:** 6 parallel workers + 4 sequential unblocking fixers + 2 lint fixers + 1 Step A auditor. Every number below is from a fresh tool run in this phase; nothing is reused from Phase 0.
**Git:** local-only repo in `~/workspace/rupirate/`. Phase 0.5 baseline commit `e852abb` (GitHub sync). **22 commits** in this phase (listed below). Nothing pushed, nothing published, no renames.

## Executive summary

The pulled code did **not** compile and did **not** pass lint when Phase 0.5 started: the 9 hardening commits pulled from GitHub broke compilation in 5 crates and left 17 clippy errors across 12 crates. All of that is now fixed — the workspace compiles clean, `cargo clippy --workspace --all-targets -- -D warnings` exits 0, and the full test suite runs at **659 passed / 1 failed / 83 ignored** (160 binaries). The 1 failure is a genuine design decision about tenancy `..` path semantics, not a bug with one right answer — it is left open for the user. CI, workspace lint config, gitleaks, cargo-deny migration, testbed git init, the Tier 3 sandbox, and the `subtle` replacement are all done. Two things are **blocked** and need the user: removing `target-audit/` from GitHub (no connector delete for directories) and a test token sitting in public GitHub history (`qa-phase2-raw2.log:7` — needs a history rewrite to remove).

## 1. Baseline test suite (a)

**Final numbers (post-all-fixes, `cargo test --workspace --offline --no-fail-fast`, log `.tmpdir/workspace-test-phase05-final2.log`): exit 101 — 659 passed / 1 failed / 83 ignored, 160 test binaries.** The 1 failure is `rupirate-tenancy` `tests/package.rs::storage_paths_are_scoped_per_tenant` (line 278) — see §2. Pre-subtle rerun was 657/1/83; the +2 are the new `subtle` tests (cashier, url-signer).

### The pulled code did not compile — 5 crates fixed (one commit each)

The first baseline attempt (W1) failed at compile time with 0 tests run. Each blocker was fixed minimally, one crate per worker, then the baseline was re-run:

| Crate | Error | Fix | Commit |
|---|---|---|---|
| rupirate-scramble | `E0277 OpenApi: Default` not satisfied — `generator.rs:300,321` used `std::mem::take(document)` but `OpenApi` (`document.rs:14`) has no `Default` | Replaced both `take` calls with `document.clone()` (a `Default` would leave an invalid empty document behind; the only caller discards the `&mut` input, so behavior is identical). Also updated a stale test expectation (`get_route_becomes_a_path_with_a_path_parameter`: `users.show` → `get_api_users_id`, line 411 — the pulled commits changed `operationId` derivation and never updated the test). Verified: 5 lib + 4 integration pass. | `cc9e180` |
| rupirate-spreadsheet-ods | `E0425 cannot find value MAX_ROWS` — `src/lib.rs:290` guards on a constant that was never defined | Defined `pub const MAX_ROWS: usize = 1_048_576;` next to `MAX_CONTENT_XML_BYTES` (line 76) — the standard Excel/ODS row ceiling. Verified: 10 pass. | `7c61f93` |
| rupirate-package-tools | `E0599 no method named 'as_os_str' on String` — `src/commands.rs:57` called a `Path`-only method on a `String` in a NUL-byte guard | `path.as_os_str().as_encoded_bytes().contains(&0)` → `path.as_bytes().contains(&0)` (equivalent check). Verified: 8 lib + 4 integration pass. | `9efa542` |
| rupirate-browsershot | `E0599 no method named 'is_private'/'is_link_local' on IpAddr` — `src/lib.rs:517-518` | Matched on the enum variant in `host_is_blocked`: IPv4 uses `is_private()`/`is_link_local()`; IPv6 uses `is_unique_local()`/`is_unicast_link_local()`. Guard still blocks private + link-local for both families. Also fixed a genuine bug found while verifying: `canonicalize_output_path` canonicalized a not-yet-existing parent directly, turning any output under a missing directory into an I/O error that masked the confinement check — now walks up to the nearest existing ancestor, canonicalizes that, re-appends the missing tail. Verified: 13 lib + 2 integration + 1 doctest pass. | `21390a8` |
| rupirate-crawler | Doctest crawled live `https://example.com` (needs external network; in this sandbox it resolves to CGNAT `198.18.78.44`, which the SSRF guard correctly blocks) | Restored the pre-pull doctest verbatim — one-page site on a local `TcpListener` with `.allow_private_hosts(true)`, no network. Verified: all pass incl. doctest. | `ca5e99f` |

### The 1 remaining failure — design decision, not fixed

**`rupirate-tenancy`, `tests/package.rs::storage_paths_are_scoped_per_tenant`, line 278.** `storage.path("invoices/../../../outside.txt")` — expected `tenants/acme/outside.txt`, got `tenants/acme/invoices/outside.txt`. The pulled hardening commits added integration-test assertions demanding pop-and-clamp-at-tenant-root `..` semantics, but `src/storage.rs::scoped_path` (unchanged by the pull) drops `..` components entirely, and its own unit test locks that in (`a/../../b.pdf` → `tenants/acme/a/b.pdf`). The two tests demand mutually exclusive semantics, and the integration test's last assertion (`storage.path("../")` → `"tenants/acme/"` with trailing slash) is satisfied by **neither** semantics. Both keep paths inside the tenant directory, so this is a behavior choice. **Recommendation:** pop-and-clamp (the standard path-jail semantics) and fix the trailing-slash assertion — but the user decides; the worker correctly stopped instead of guessing. Until decided, the baseline stands at 659/1/83.

## 2. CI (b)

**Created `~/workspace/.github/workflows/ci.yml`** (NOT in any local git repo — `~/workspace` has no git repo; the file only activates on the next snapshot push to GitHub). GitHub Actions, `push`/`PR` on `main`, one job on ubuntu-latest, `working-directory: rupirate`, toolchain via `dtolnay/rust-toolchain@stable` (+ rustfmt, clippy), cargo-deny/audit via `taiki-e/install-action@v2`, `TMPDIR` on runner temp, PATH export included. Steps: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo audit`, `cargo deny check`, gitleaks (`gitleaks/gitleaks-action@v2`, full history via `fetch-depth: 0`). YAML validated. Testbed deliberately not built here.

**On first activation CI will be red in 3 steps (pre-existing, none caused by the config):** `fmt --check` (113 hunks — see §3), `cargo audit` + `cargo deny check` (2 vulnerabilities + chrono, see §9), gitleaks (testbed `services/localhost-key.pem` — see §4). `cargo test` and `cargo clippy` are green as of this report.

## 3. Workspace lint config (c)

**Created `~/workspace/rupirate/rustfmt.toml`** (edition/style_edition 2021, `max_width = 100`, `hard_tabs = false`, `tab_spaces = 4`) and **`~/workspace/rupirate/clippy.toml`** (`cognitive-complexity-threshold = 25`, `too-many-arguments-threshold = 7` — the two defaults, pinned explicitly). Deliberately left out: `msrv` (no MSRV is established anywhere), `disallowed-methods`/`disallowed-types` (no workspace-wide bans yet; per-crate bans belong in Step A), pedantic/nursery knobs (those lints are not enabled), `imports_granularity`/`fn_call_width`/`chain_width` overrides (each tested, each raises the fmt hunk count).

**`cargo fmt --check`: FAIL — 113 diff hunks across 34 files, pre-existing drift** (identical count with no rustfmt.toml at all). Alternatives tested: max_width 120 → 660 hunks; style_edition 2024 → 247; chain_width 80 → 395. No setting matches current formatting (rustfmt-version/hand-edit churn). Per the brief, no mass reformat was done — CI's fmt step stays red until one reviewed `cargo fmt` pass lands as its own commit. **Open item for the user.**

**`cargo clippy --workspace --all-targets -- -D warnings`: exit 0 — GREEN** (log `.tmpdir/clippy-phase05-final4.log`). It was red at the start of this phase: the pulled code carried 17 lint errors across 12 crates (8× `needless_borrows_for_generic_args` — all `console.line(&format!(…))` / `.screenshot(&…)`; 2× `io::Error::other`; 1× identical `if` blocks; 1× unnecessary `if let`; 1× unused import; 1× unused variable; 1× deprecated `TimeDelta::max_value`; 1× `redundant_pattern_matching`). All fixed minimally, one commit per crate (see §8 for the full list). Fixes were mechanical and behavior-identical, except two worth noting: `rupirate-suspicious-login` merged two identical `"Safari"` branches into one (`src/suspicious_login.rs:81` — the `version/` check was meaningless since both branches returned `"Safari"`); `rupirate-crawler`'s test server loop was restructured from `if let Ok(...)` to `.flatten()` (`src/lib.rs:509`). Every fixed crate's tests were re-run green. The final full test suite (659/1/83) was re-run **after** all clippy fixes and the numbers hold.

## 4. Gitleaks (d)

**Installed gitleaks 8.28.0** at `~/.local/bin/gitleaks` (official GitHub release tarball, no sudo, no cargo build) — persists for reuse and for the CI step.

- **Local history** (`~/workspace/rupirate`, 74 commits): **zero findings.** Caveat: the local history does not contain the GitHub push commits (objects `9250c99…`, `af2228b…` are absent locally — the local sync commit copied tree state, not objects), so the remote scan below is what speaks for the pushed history.
- **Remote history** (scratch clone of `https://github.com/SaadMajeed565/rupirate.git`, 12 commits, HEAD `af2228b`, deleted after): **ONE finding** — rule `generic-api-key`, `rupirate/qa-phase2-raw2.log:7`, introduced in commit `9250c99` (2026-12-03T04:24:21Z). The matched line is `csrf=40 time-token=<…>` from a QA Phase 2 honeypot test run — a time-based token emitted by the testbed app itself (unix timestamp + hex). Assessment: a short-lived test token, not a production credential — but it is in **public GitHub history and still in the current HEAD tree**, so it can only be removed by a history rewrite. **Needs a user decision, not a silent fix.** No secret value is printed anywhere in this report.
- **Working tree `~/workspace/rupirate`**: the same `qa-phase2-raw2.log:7` finding (the file is untracked locally, not gitignored — only a tree scan catches it).
- **Working tree `~/workspace/rupirate-testbed`**: **ONE finding** — rule `private-key`, `services/localhost-key.pem:1–28` — a real RSA private key (1704 bytes, mode 600, no password). Context: locally generated localhost TLS key with matching `services/localhost-cert.pem`; both are explicitly gitignored and nothing in the code references the key path. Dev-only localhost key, will not be committed — but it is a real private key in the working tree, and **CI's gitleaks step will be red on first activation unless that key file is removed, allowlisted, or the testbed is excluded** from the gitleaks step. **Open item for the user.**

## 5. Cargo deny config (e)

**`~/workspace/rupirate/deny.toml` was invalid for the installed cargo-deny 0.22.2** — `cargo deny check` failed validation (exit 1, no checks ran) on four removed keys (`deny.toml:39` `vulnerability = "deny"`, `:45` `notice = "warn"`, `:76` `copyleft = "deny"`, `:77` `default = "deny"` — all removed per PR #611; `[advisories]` now only takes `ignore`/`db-path`/`db-urls`). Migrated to the 0.22 schema (verified empirically against cargo-deny 0.22.2 and its `init` template). Scope choice: `unmaintained = "workspace"`, `unsound = "workspace"` — **not** `"all"` (tested: `"all"` expands the failure set from 3 to 11 errors, adding 8 unactionable transitive-only unmaintained/unsound crates with no fixed upgrade). `[bans]`: `multiple-versions = "warn"`, `wildcards = "deny"`, `highlight = "all"`. `[sources]`: unknown registry/git denied, `allow-registry = ["https://github.com/rust-lang/crates.io-index"]`, `allow-git = []` (verified: 0 git sources, 710 crates.io entries in Cargo.lock, no wildcard deps). `[licenses]`: the original 18-entry allowlist kept verbatim, `confidence-threshold = 0.8`, `unused-allowed-license = "warn"` (all 18 licences used). **No `ignore` entries** — the 3 open advisories stay failing as signal, with fix instructions in the file header.

**Fresh `cargo deny check`: exit 1 — advisories FAILED, bans ok, licenses ok, sources ok.** Exactly 3 errors: lopdf RUSTSEC-2026-0187, calamine RUSTSEC-2026-0628, chrono RUSTSEC-2026-0543 (unmaintained). Plus 55 `warning[duplicate]` (multiple-version warnings, expected, warn-level by design) and 0 unused-licence warnings. `cargo deny check bans licenses sources` alone exits 0.

## 6. Testbed git init (f)

**`git init` in `~/workspace/rupirate-testbed/` — initial commit `e528bf6`** ("Initial commit: rupirate-testbed app (all 55 packages wired)"), **128 files, 18,578 insertions**, branch `master` (git's default; left as-is), working tree clean after commit. No remotes configured, nothing pushed. The `.gitignore` covered everything required (target, node_modules, .vite, public/build, public/hot, bootstrap/ssr, .env, database/*.sqlite*, storage/, logs, services/.pids, services/meili-data, services/meilisearch, services/*.log, localhost cert/key, ray-captured.jsonl, .tmpdir). Staged-file verification: zero forbidden-pattern hits except `.env.example`, which is the clean template (all secret fields empty, only `<public-key>` / `${REVERB_APP_KEY}` placeholders) — intentionally committed. 14 paths spot-checked with `git check-ignore -v`; `git status --ignored` shows 32 ignored entries and zero untracked leftovers. **No manual exclusions were needed.**

## 7. Target-audit (g)

**`.gitignore` updated in both places (uncommitted in the local repo; the root one rides with the next snapshot push):** `~/workspace/.gitignore` created with one line (`target-audit/`); `~/workspace/rupirate/.gitignore` appended with `target-audit/` (now: `target/`, `.tmpdir/`, `.qa-log.lock`, `target-audit/`). The rupirate change was committed in `7cd2411` (see §8).

**Removal from GitHub: effectively BLOCKED.** The GitHub connector doc was read and 46 tools listed: a `delete_file` tool exists, but it deletes exactly **one file per call** — clearing the 480-file `rupirate/target-audit/` directory would take 480 individual approved calls. There is no delete-directory / remove-path tool, and the snapshot-push tool cannot delete (unselected files remain). No delete was attempted. **Exact manual step for the user** (from a full checkout, since the local repo deliberately does not contain the folder):
```bash
git clone https://github.com/SaadMajeed565/rupirate.git
cd rupirate
git rm -r rupirate/target-audit/
git commit -m "Remove committed build directory rupirate/target-audit"
git push origin main
```
(The GitHub web UI cannot delete a whole directory in one action, so the git route above is the realistic path.)

## 8. `subtle` replacement (h)

**All four hand-rolled `constant_time_eq` copies replaced with the `subtle` crate — one commit per crate, no behavior change:**

| Crate | Commit | What changed |
|---|---|---|
| rupirate-cashier | `d4de488` | `subtle = "2"` added to Cargo.toml; `src/webhook.rs:197-201` now `a.ct_eq(b).unwrap_u8() == 1`; added test `signature_comparison_is_constant_time_and_full_length` (equal / first- and last-byte diff / both length-mismatch directions / empty-empty). Tests: 17 pass. |
| rupirate-honeypot | `5d76690` | `subtle = "2"` added; `src/honeypot.rs:215-219` replaced; existing test `token_comparison_is_constant_time_and_full_length` already covered all cases. Tests: 11 pass. |
| rupirate-passport | `1aa1a7b` | `subtle = "2"` added; `src/passport.rs:35-38` replaced; call sites unchanged (line 296 client-secret check, lines 396-401 PKCE). Existing test `secret_comparison_is_constant_time_and_full_length` already covered all cases. Tests: 18 pass. |
| rupirate-url-signer | `c6f364c` | `subtle = "2"` added; `src/lib.rs:207-210` replaced; added test `signature_comparison_is_constant_time_and_full_length`. Tests: 13 pass (was 12, +1 new). |

**`subtle` 2.6.1 was already in the tree** (`rupirate-sanctum/Cargo.toml:20` declares `subtle = "2"`, lock pins 2.6.1) — no new major version introduced. Semantics verified against the vendored source (`subtle-2.6.1/src/lib.rs`, `[T]::ct_eq`): short-circuits on differing slice lengths returning `Choice(0)` = false, otherwise compares in time independent of contents — exactly what all four old copies did. The conversion pattern matches the existing in-tree usage at `rupirate-sanctum/src/sanctum.rs:173-175`. All four helpers kept their original name/signature, so no call site changed. `Cargo.lock` changed only by adding `"subtle"` to those four crates' dependency lists (4 lines, rode with the cashier commit).

**Permission clippy fix (same class, one commit):** `rupirate-permission/src/commands.rs:14,26` — `console.line(&format!(…))` → `console.line(format!(…))` (commit `1dcaf02`; crate clippy exits 0).

**Config commit:** `7cd2411` — workspace `rustfmt.toml` + `clippy.toml`, `deny.toml` 0.22 migration, `target-audit/` gitignore, Tier 3 sandbox script.

**Lint-fix commits (one per crate, §3):** `9b1ff3d` medialibrary (`redundant_pattern_matching` → `.is_err()`, `src/library.rs:155`), `c84b065` crawler (`unused-mut`, `src/lib.rs:309`), `183847b` analytics (unused import, `tests/package.rs:2`), `499c248` backup (3× needless borrow, `src/commands.rs:10,23,38`), `1ac162c` browsershot (needless borrow in test, `src/lib.rs:743`), `a996d08` crawler (unnecessary `if let` → `.flatten()`, `src/lib.rs:509`), `965918b` mailcoach-mailer (needless borrow, `src/commands.rs:22`), `a2c2209` package-tools (unused variable `c` → `_c`, `src/package.rs:41`), `10594a7` site-search (3× needless borrow + 2× `Error::other`, `src/commands.rs:9,28,39`, `src/search.rs:279,293`), `4d11509` period (deprecated `TimeDelta::max_value` → `MAX`, `src/lib.rs:310`), `dfc8d22` suspicious-login (identical `if` blocks merged, `src/suspicious_login.rs:81`).

## 9. Helper dedup plan (i) — proposal only, not implemented

Full draft was written by the worker; the substance is recorded here (draft file removed after folding in).

**XML escaping — 6 sites in 6 crates, 3 distinct behaviours** (verified by `diff` on the extracted bodies):
- `xml_escape` in `rupirate-simple-excel/src/lib.rs:295-300` and `rupirate-spreadsheet-ods/src/lib.rs:156-161` — **byte-identical**: escape `& < > "` only, control chars passed through.
- `escape_xml` in `rupirate-og-image/src/og_image.rs:482-499` vs `rupirate-sitemap/src/sitemap.rs:283-296` — differ in exactly one respect: og-image also escapes `'` (`&apos;`) *and strips C0 controls* (except `\t\n\r`); sitemap escapes `'` but passes controls through.
- Bonus sites Phase 0 missed: `rupirate-feed/src/feed.rs:257-270` `escape` (identical to sitemap's) and `rupirate-scramble/src/ui.rs:35-47` `html_escape` (HTML context, matches simple-excel/ODS behaviour).
- **Security note:** only og-image is valid XML 1.0 on all inputs — the other copies emit illegal XML if user-controlled input (cell contents, sheet names, sitemap URLs) contains NUL/control chars. Only og-image has a control-char test (`og_image.rs:626-632`); simple-excel/ODS/sitemap have no direct escaper tests.
- **Recommendation:** one shared internal helper crate with og-image's rules canonical (strictest, only XML-1.0-valid), public names kept as deprecated re-exports; **blocked only by the undecided brand name** — do not mint a new `rupirate-*` crate name until picked. Interim (no brand needed, ~0.5 day): documented copy rule + upgrade all copies to og-image's rules + shared test vectors. **Effort: ~1–1.5 days total** (XML S ~0.5–1 day; percent_decode XS ~1–2 hours).

**`percent_decode` — byte-identical:** `rupirate-query-builder/src/params.rs:204-231` (`pub`) vs `rupirate-site-search/src/http.rs:25-52` (private) — `diff` confirms identical bodies; only the `pub` keyword differs. Shared edge cases: trailing/incomplete `%` and invalid hex left literal, invalid UTF-8 → U+FFFD, `%00` → NUL kept, `+` → space (correct for query strings only — both call sites are query values). Site-search has no `percent_decode` test at all. **Recommendation:** fold into the same shared-util decision (one crate, two helpers); if deferred, do the copy-rule interim (~1 hour: add site-search tests, document the `+`-is-query-only caveat).

**Sequencing:** brand decision first (blocks the shared crate's name) → interim copy rule (~1 day total) → shared crate once the brand is picked (~0.5–1 day). Explicitly out of scope: `constant_time_eq` ×4 (done via `subtle`, §8).

## 10. Tier 3 sandbox (Phase 0.5, user requirement)

**Script: `~/workspace/rupirate/scripts/tier3-sandbox.sh`** (executable, committed in `7cd2411`, usage in its header, `--self-test` mode included). **Mechanism: `unshare`** (net + mount + uts + ipc + pid namespaces, private tmpfs scratch) + `prlimit` (RLIMIT_AS/CPU/FSIZE/NOFILE) + inner/outer `timeout` + `env -i` scrubbing. Defaults: 2048 MiB AS, 300 CPU-s, 300 s wall, 256 MiB scratch under `~/workspace/rupirate/.tmpdir/` (on-disk, not the 512M `/tmp` tmpfs).

**Test evidence (all run, all passed):** network blocked — `curl https://example.com` → http_code `000`, rc=6; DNS `getent hosts example.com` rc=2; `http://127.0.0.1:9` → `000`; loopback is DOWN inside. Limits enforced — `python3` allocating 500 MB under `--mem 100` → `MemoryError`, non-zero exit; `sleep 30` under `--timeout 3` → exit 124. Normal command works — `echo hello-from-sandbox` exit 0; full `--self-test` (4/4) passes; real use case `cargo test --offline -p rupirate-sitemap` inside the sandbox → all tests pass, exit 0. Scratch isolation verified (a file written inside is absent from the host-side scratch dir after exit); env scrub verified (`FOO=secret` → unset inside).

**Rejected alternatives (verified, not assumed):** `bwrap --unshare-net` fails on this VM (`loopback: Failed RTM_NEWADDR`); `systemd-run` transient services fail (no system bus socket) and `--scope -p MemoryMax=50M` is **silently ignored** (500 MB allocation succeeded); cgroup limits are unavailable (`/sys/fs/cgroup/cgroup.controllers` is empty).

**Limitations Step A2 workers must know (also in the script header):** no privilege drop — commands run as the invoking user (root on this VM), so namespaces are the only boundary; no cgroup limits — memory is RLIMIT_AS (virtual address space, not RSS), so set `--mem` generously (≥2048, 4096 for cargo test) and do not expect a precise RSS OOM-kill; no seccomp filter and no chroot — the whole host filesystem is readable inside, only the scratch dir is private, so confine Tier 3 tests' writes to repo/scratch; RLIMIT_NPROC is set but unenforced for root (fork bombs are stopped by pid-namespace teardown + timeouts, not the count).

## 11. Fresh advisory re-verification (j)

**`cargo audit` 0.23.0 (DB fetched 2026-12-03, 1597 advisories, 765 deps): 2 vulnerabilities, 9 warnings, exit 1.** Full log: `/tmp/cargo-audit-fresh.txt` (ephemeral).

| Advisory | Crate/version | Severity | Fix available? |
|---|---|---|---|
| RUSTSEC-2026-0628 (crafted .xls/.xlsb/.ods DoS) | calamine 0.38.0 | 7.5 high | **YES — upgrade to ≥0.39.0** (verified against crates.io API: `max_stable = 0.39.0`). Direct deps pin `"0.38"` in `rupirate-excel/Cargo.toml:16` and `rupirate-simple-excel/Cargo.toml:13` — a one-line bump each. **This corrects Phase 0's "no fixed upgrade available yet", which is now false.** |
| RUSTSEC-2026-0187 (stack overflow, nested PDF objects) | lopdf 0.35.0 | 7.5 high | **YES — upgrade to ≥0.42.0**, but blocked: the vulnerable 0.35.0 comes only via printpdf 0.8.2 (`Cargo.lock:4446`, pins `lopdf 0.35.0`), used by `rupirate-dompdf` (`printpdf = "0.8"`). printpdf `max_stable = 0.13.0` (requires `lopdf ^0.47.0`) — so the fix needs a **printpdf major upgrade 0.8 → 0.13** (likely breaking API changes) or replacing printpdf. |

Warnings (9): chrono 0.4.45 unmaintained (RUSTSEC-2026-0543, no safe upgrade); fxhash 0.2.1, kuchiki 0.8.1, paste 1.0.15, proc-macro-error 1.0.4, rustybuzz 0.20.1, ttf-parser 0.15.2 + 0.25.1 — all unmaintained, no fix; rand 0.7.3 unsound (RUSTSEC-2026-0097, fix available ≥0.8.6/≥0.9.3/≥0.10.1, pulled transitively via `phf_generator`). Caveat: ~200 `couldn't check if the package is yanked` timeouts in the audit log (registry yanked-checks timed out) — vulnerability results (from the advisory DB) are unaffected.

**No upgrades were implemented in Phase 0.5** — dependency upgrades are Step B work for the affected packages (excel/simple-excel for calamine; dompdf for lopdf/printpdf). Recorded here only.

**Chrono migration: DEFERRED** (user decision) — tracked as a follow-up, not attempted. `chrono` types are in the public API of 6–7 crates; migration is a breaking major-version redesign, and it would not clear RUSTSEC-2026-0543 anyway (lopdf 0.42.0 itself depends on chrono).

## 12. Phase 0 report updates (revised order + checklist)

`PHASE0-REPORT.md` §4 and §5 were updated in this phase (not rewritten elsewhere):
- **§4 — revised order (user-approved 2026-12-03):** db-dumper, browsershot, pdf, crawler, schedule-monitor and health moved earlier into Group 1 (now 1–15); passport stays #1. Group 2 is now 16–23 (url-signer, honeypot, suspicious-login, data, response-cache, site-search, settings, markdown); Group 3 is 24–33 (lighthouse, excel, simple-excel, spreadsheet-ods, dompdf, pdf-to-text, image, spatie-image, image-optimizer, ssl-certificate); Groups 4–6 unchanged (feed/sitemap/robots-txt/schema-org/activitylog/backup; analytics/mailcoach-sdk/mailcoach-mailer/tags/translatable/missing-page-redirector/temporary-directory; calendar-links/holidays/opening-hours/period/ray/scramble/og-image/package-tools/inspire last).
- **§5 — red-team checklist additions:** panics on untrusted input, integer overflow, unsafe blocks, fuzzing of parsers, insecure defaults. Tier 3 runs only inside the sandbox (§10). Process rules: cite file:line for every finding; re-verify advisories with fresh tooling. Chrono migration deferred.

## 13. Open decisions (need the user)

1. **Tenancy `..` semantics** (§1) — pop-and-clamp vs drop-`..`, plus the trailing-slash assertion. Blocks a green baseline (659/1/83 until decided).
2. **Calamine upgrade to ≥0.39.0** — one-line bump in `rupirate-excel` and `rupirate-simple-excel`; Step B work for those packages (Group 3), or approve now as a Phase 0.5 follow-up.
3. **Reviewed `cargo fmt` pass** — 113 hunks across 34 files; one commit that reformats the tree (no behavior change, but touches 34 files).
4. **CI gitleaks red on first activation** — testbed `services/localhost-key.pem` (dev-only localhost key): remove the key, allowlist it in a `.gitleaks.toml`, or exclude the testbed from the gitleaks step.
5. **Remove `target-audit/` from GitHub** (§7) — needs the user's say-so for the manual git route (or 480 single-file connector calls).
6. **`qa-phase2-raw2.log:7` test token in public GitHub history** (§4) — history rewrite to remove, or accept it (short-lived test token, not a credential).
7. **Brand pick** — still undecided; blocks the rename, the shared-helper crate name (§9), and the spatie-image Critical.
8. **Cashier (M8) + passport (M14) design answers** — the 6+6 open questions still block implementation of those two designs (Step A for passport is done; see `PASSPORT-AUDIT.md`).
