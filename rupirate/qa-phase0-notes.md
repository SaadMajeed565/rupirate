# QA Phase 0 — Baseline working notes (worker: QA Phase 0)

Date: 2026-12-02/03. Workspace: ~/workspace/rupirate. No package source modified.

## 0. Sources read
- EVALUATION-REPORT.md, BUILD-LOG.md (claims treated as unverified).
- Cargo workspace: 55 members in Cargo.toml (54 packages + rupirate-inspire). laravel-rust 0.1.4 in Cargo.lock. rustc/cargo 1.100.1.

## 1. BUILD-LOG reconciliation (computed before workspace run)
- BUILD-LOG.md DONE rows: 55 rows, 54 unique packages (rupirate-ssl-certificate appears TWICE, both "9 passed, 0 failed, 1 ignored" — second row is a follow-up fix note, counts unchanged).
- Sum all rows: 552 passed. Deduped (ssl once): **543 passed, 1 ignored**.
- rupirate-inspire (2 tests) is NOT in BUILD-LOG. 543 + 2 = 545.
- Report §3.2 batch sums: 46+76+42+81+124+181 = 550. (Batch 6 "181 tests, 1 ignored" — see note: batch sums use the duplicated ssl row? 543 deduped vs 550 batch-sum = +7 discrepancy unexplained in log; the +9 from the ssl dupe minus 2 = +7. I.e. batch sums appear to count ssl twice (552) and then... 552-550=2. Actually 552 (with dupe) vs 550 (batch sums) differs by 2 = exactly inspire's 2 tests? No — inspire is not in either. Unresolved until workspace count known; see §2.)
- EVALUATION-REPORT §5.4 claims the 2-test difference is "within doc-test counting". NOT verified yet — see §2.

## 2. Workspace cargo test — DONE, claim REPRODUCED EXACTLY
- Cmd: `TMPDIR=$PWD/.tmpdir cargo test --workspace --offline`, log qa-phase0/cargo-test-workspace.log.
- Result: **EXIT=0, 548 passed, 0 failed, 91 ignored, 159 `test result` lines, wall 364 s** (6m04s). Matches EVALUATION-REPORT §5.2 exactly.
- Split: unit+integration **519 passed / 0 failed / 1 ignored**; doctests **29 passed / 0 failed / 90 ignored**.
- The 1 ignored unit test = ssl-certificate live example.com fetch (lib.rs:348 #[ignore]). The 90 ignored doctests = exactly the 90 ```ignore fences in src/ (grep count matches).
- Warnings in test build: 16 lines = 8 distinct sites, each emitted twice (lib + lib-test builds): lib warnings — spreadsheet-ods lib.rs:334 unused assignment (`in_table = false` never read), honeypot honeypot.rs:140 deprecated `GenericArray::as_slice`; test warnings — unused imports in analytics tests/package.rs:2, image-optimizer tests/optimize.rs:2, mailcoach-sdk tests/package.rs:1; unused `app` variable in analytics tests/package.rs:68, mailcoach-mailer tests/package.rs:33,59. Matches report §5.5 "16 warning lines".

## 2a. RECONCILIATION — fully resolved
- Workspace total 548 = 519 unit + 29 doctest.
- BUILD-LOG deduped sum 543 = per-package unit+doctest-passed for 51 crates, but unit-only for 3 crates (excel 12, markdown 7, settings 11 — each has 1 passing doctest the log missed). 543 + 3 = 546 (true unit+doc sum for the 54 log packages); 546 + 2 (inspire) = 548. ✓
- The report's "~550" comes from adding the batch HEADER numbers (46+76+42+81+124+181=550), but two headers are wrong vs their own listed per-package numbers: Batch 4 header 81 vs listed sum 80 (off by 1); Batch 5 header 124 vs listed sum 118 (off by 6). Listed numbers sum to 543. The naive row sum 552 includes the duplicated ssl-certificate row (+9).
- So: report §5.4's "2-test difference is within doc-test counting" is imprecise. The precise account: (a) log double-counts ssl (+9), (b) batch headers overstate by 7, (c) log undercounts doctests by 3, (d) log omits inspire (+2). Net: 552 (naive) / 550 (headers) / 543 (deduped) vs 548 (workspace). All four numbers now explained exactly.
- Per-crate unit vs doc split is in the parse (see final report table); every crate's unit+doc total matches its BUILD-LOG claim except excel, markdown, settings (+1 doctest each).

## 2b. INCIDENTAL FINDING — honeypot non-constant-time HMAC compare (Medium)
- rupirate-honeypot/src/honeypot.rs:140: `if expected.as_slice() == given.as_slice()` in verify_token() — plain slice `==` short-circuits on first differing byte: a timing oracle on the HMAC tag. Same line also carries the deprecated-as_slice warning. Contrast: rupirate-url-signer/src/lib.rs:193-203 has a genuine constant-time compare (XOR-accumulate, `constant_time_eq`) — verified by reading. And rupirate-sanctum/Cargo.toml already depends on `subtle = "2"`, so the workspace has the right primitive available; honeypot does not use it. Severity Medium (remote timing exploitation needs many samples + precise timing, but this is a security package and the fix is trivial). Found while verifying the test-build warnings, not by modifying source.

## 3. Stub scan — CONFIRMED clean
- `grep -rn --include="*.rs" -E "todo!|unimplemented!|TODO|FIXME|not implemented" rupirate-*/src` → 0 hits.
- LOC: src 29,873 lines; tests 4,684 lines — EXACTLY matches EVALUATION-REPORT §5.5.

## 4. Ignored-test mechanism — explained (pending live enumeration)
- Only ONE `#[ignore]` marker in src/tests: rupirate-ssl-certificate/src/lib.rs:348 (live example.com fetch test).
- Doc-code-fence ignores: 90 occurrences of ```ignore / ```rust,ignore in rupirate-*/src (grep count; per-crate breakdown to be computed).
- 90 + 1 = 91 → matches the claimed "91 ignored" EXACTLY. Hypothesis: the 91 ignored are 90 ignored doctests + 1 ignored unit test. To confirm against the live run's ignored counts.

## 5. Panic surface (src/ only, 247 files)
- Raw grep: unwrap() 361, expect( 41, panic! 0. Total 402.
- Split (python, brace-matched stripping of #[cfg(test)] mods + doc comments):
  - non-test (production) code: 82
  - #[cfg(test)] modules: 278
  - doc comments (incl. doctest examples): 42
- Non-test top crates: settings 10, tags 10, scramble 9, schedule-monitor 7, permission 6, site-search 6, health 4, holidays 4, tenancy 4, feed 3, missing-page-redirector 3, sitemap 3, suspicious-login 3, crawler 2, honeypot 2, schema-org 2, url-signer 2, response-cache 1, ssl-certificate 1. All other crates: 0 non-test.
- Classification of the 82 non-test sites (sampled, 10+ sites read):
  - ~60 are std::sync::RwLock read()/write() .unwrap()/.expect("... lock poisoned") — settings (10), tags (10), schedule-monitor (7), permission (4 of 6), site-search (6), health (4), feed registry (3), missing-page-redirector (3), sitemap (3), suspicious-login (3), scramble registry (2), tenancy registry (3). Poison-only: panics ONLY if a previous panic poisoned the lock. In a long-lived Axum server a poisoned lock makes EVERY subsequent request using that service panic → persistent DoS until restart. Reachable from request handling (e.g. settings get/set, tags store ops, feed registry read on GET /feed/{name}, permission cache on every has_permission check, response-cache middleware). Severity: Medium (systemic pattern, not input-triggerable directly). Mitigation: map lock errors to the service error type, or use parking_lot (no poisoning).
  - "Infallible" expects (Low/Info): scramble serde_json to_value/to_string_pretty/from_value expects (6, on own serializable types); schema-org to_string expects (2); honeypot HmacSha256::new_from_slice expects (2, HMAC accepts any key length); url-signer dummy-URL parse + HMAC expects (2); crawler reqwest-client-build + static-regex expects (2); ssl-certificate TLS 1.2/1.3 expect (1).
  - permission.rs:47,64 `.expect("role just inserted")` / `("permission just inserted")` after INSERT ... RETURNING id + re-read. Reachable from request handling (create_role/create_permission). Panics only on DB anomaly (insert succeeded but row unreadable, e.g. concurrent delete, trigger). Severity: Low.
  - tenancy commands.rs:178 `std::env::current_exe().expect(...)` — CLI command path only, not request handling. Low.
  - response-cache middleware.rs:98 `.expect("cached response builds")` in restore() — request path (cache HIT), but http::Response builder with already-validated status/headers; effectively infallible. Low.
- Direct indexing: raw `[` grep (677) is mostly type signatures (&[T]) and string literals — NOT a usable count. Targeted python scan of real indexing expressions in non-test code: every site checked is guarded:
  - analytics ga_date: len==8 + all-digits guard before &value[0..4] etc. SAFE.
  - scout records[0]: is_empty early return. SAFE.
  - og-image parse_hex_color: len 3-or-6 validated before slicing; rgb_to_hex on fixed [u8;3]. SAFE.
  - query-builder paginate: page clamped, start/end computed within len. SAFE.
  - suspicious-login network_of: octets()/segments() fixed-size arrays. SAFE.
  - sitemap extract_links: bytes[i-1] guarded by i==0 short-circuit; html[start..end] boundaries are ASCII delimiters. SAFE.
  - excel data_rows: rows[1..] guarded by !is_empty. SAFE.
  - dompdf apply_default_font: at from find() + literal len, ASCII boundary. SAFE.
  - cashier hex_decode: chunks_exact(2), pair always len 2. SAFE.
  - pdf run_browser args[0]/args[1..]: args built internally (chrome path + flags), non-empty by construction. Low (not verified by reading the call site — flag as Low, unverified).
  - opening-hours days[0..6]: [Vec;7], num_days_from_monday() 0..6. SAFE.
  - No unguarded user-input indexing found in the sampled security crates (passport, sanctum, url-signer, honeypot, permission, socialite, cashier).

## 3. Clippy — DONE (two runs)
- Run A (as specified): `cargo clippy --workspace --all-targets -- -D warnings` → **EXIT=101** (fail), wall 633s, log qa-phase0/cargo-clippy.log. BUT coverage was partial: cargo stops scheduling after failures; only 3 diagnostics surfaced before abort:
  - rupirate-ssl-certificate/src/lib.rs:217 `clippy::let_unit_value` — `let _ = conn.send_close_notify();`
  - rupirate-spreadsheet-ods/src/lib.rs:334 `unused_assignments` — `in_table = false` never read (same as test-build warning)
  - rupirate-spreadsheet-ods/src/lib.rs:348 `clippy::unnecessary_map_or` — `rows.last().map_or(false, ...)` → `is_some_and`
  - (honeypot deprecated as_slice did NOT appear in this run — crate not reached before abort.)
- Run B (full coverage, same command without `-D warnings`): `cargo clippy --workspace --all-targets --offline` → **EXIT=0, 81 diagnostics, all warnings, 0 errors**, wall 83s (cached), log qa-phase0/cargo-clippy-allow.log.
  - By lint (distinct sites): needless_borrow "borrowed expression implements the required traits" 28 (systemic: commands.rs `&...` args + provider.rs `&...` — template pattern, Low); "reference immediately dereferenced" 12 (all provider.rs, Low); `Ok`+`?` unneeded 9 (excel spreadsheet.rs:425, passport passport.rs:261, sanctum guard.rs:79 + sanctum.rs:133,145, tenancy tenancy.rs:102,112,122,131); type_complexity 3 (data validation.rs:37, query-builder query_builder.rs:15,72); too_many_arguments 2 (medialibrary library.rs:56 8/7, mailcoach-mailer transport.rs:79 9/7); unnecessary_map_or 2 (image-optimizer lib.rs:121, spreadsheet-ods lib.rs:348); useless format! 2 (package-tools package.rs:309, pdf-to-text lib.rs:138); io::Error::other 2 (site-search search.rs:276,290); unused imports 3 + unused variable `app` 3 (tests, same 6 sites as test-build warnings); deprecated as_slice 1 (honeypot.rs:140 — same line as the HMAC timing finding); unused assignment 1 (spreadsheet-ods lib.rs:334); let_unit_value 1 (ssl lib.rs:217); and 1 each: is_multiple_of (cashier webhook.rs:206), div_ceil (query-builder query_builder.rs:209), method confused with Add::add (sitemap sitemap.rs:170), if-guard bool (opening-hours lib.rs:125 — vestigial, harmless), identical if branches (suspicious-login suspicious_login.rs:84 — both Safari branches; checked, harmless redundancy, Chrome is caught earlier), derivable impl (image format.rs:78), manual char comparison (passport passport.rs:36), unnecessary if-let (crawler lib.rs:319), chunks_exact const size (cashier webhook.rs:217), missing Default (excel spreadsheet.rs:306), explicit closure for clone (schedule-monitor commands.rs:36).
  - Verdict: no correctness/soundness lints; all 81 are style/idiom. The -D failure is real but small (3+1 sites). No clippy finding above Low severity.

## 4. cargo-audit / deny / geiger — audit install retry in progress
- None pre-installed (cargo-audit/cargo-deny/cargo-geiger all "no such command").
- Audit install attempt 1: `cargo install cargo-audit --locked` FAILED exit 101 — /tmp 512MB tmpfs filled ("No space left on device" building aws-lc-sys/deranged). Cleaned /tmp/cargo-install*; retry with TMPDIR + --target-dir on disk in progress (log qa-phase0/install-audit2.log).

## 5. Ignored tests — DONE (enumerated + run)
- Enumeration (`cargo test --workspace --offline -- --list --ignored`, log qa-phase0/ignored-list.log): exactly **91** — 1 unit test + 90 doctests, matching the 90 ```ignore fences per crate exactly (verified per crate: tenancy 6, passport 6, socialite 5, sanctum 5, settings 4, response-cache 4, excel 4, dompdf 4, ...).
- Run: `TMPDIR=... cargo test --workspace --offline --doc --no-fail-fast -- --ignored` → EXIT=101, log qa-phase0/ignored-doctests-run2.log. (First attempt without --no-fail-fast aborted at activitylog; --no-fail-fast attempted all 55 crates.)
  - **8 passed, 82 failed, 0 runtime failures.** All 82 failures are COMPILE failures ("Couldn't compile the test"): E0425 unresolved name ×72, E0433 unresolved type ×68, E0728 await-outside-async ×19, plus a few E0422/E0405/E0277/E0689/E0586. No panics, no assertion failures. The 82 are documentation fragments (provider-registration snippets, handler signatures, route fragments) — ignore JUSTIFIED, recommend keeping. Removing the fences would break `cargo test` (they don't compile as doctests).
  - The 8 that pass: excel lib.rs:13, passport passport.rs:118, scout framework.rs:12, settings lib.rs:14, site-search lib.rs:6, sitemap lib.rs:6, socialite socialite.rs:12, socialite lib.rs:23. Read all 8: 6 pass VACUOUSLY (they only define a `pub async fn` / config fn, never call it — doctest compiles but executes nothing); 2 genuinely execute: site-search lib.rs:6 (index + search) and sitemap lib.rs:6 (build + to_xml). Recommendation: remove the ignore ONLY for site-search lib.rs:6 and sitemap lib.rs:6 (real coverage); keep the other 6 ignored (or rewrite as real examples) — un-ignoring them adds a compile check but zero runtime coverage.
- The 1 ignored unit test — rupirate-ssl-certificate tests::live_fetch_of_example_com (lib.rs:348): NOT RUN — it performs a live TLS fetch of example.com, which is outside this task's allowed network set (crates.io, docs.rs, laravel.com, rustup, GitHub, apt). Ignore JUSTIFIED (needs network); cannot verify it passes here.

## 6. cargo audit — DONE (2026-12-03 ~01:20 UTC)
- Install: attempt 1 failed (exit 101, /tmp tmpfs full — see §4); attempt 2 with TMPDIR + --target-dir on disk succeeded: cargo-audit 0.23.0. Log qa-phase0/install-audit2.log.
- Run: `cargo audit` → **EXIT=1, "error: 20 vulnerabilities found!", "warning: 9 allowed warnings found"**. Advisory DB loaded (1596 advisories), 756 crate deps scanned. Log qa-phase0/cargo-audit.log (2270 lines). Caveat: 669× "error: couldn't check if the package is yanked: registry: request could not be completed in the allotted timeframe" — yanked-status checking failed (registry timeouts); the vulnerability scan itself completed.
- The 20 vulnerabilities (all transitive deps, all with patched upgrades available):
  - calamine 0.28.0 + 0.30.1 — RUSTSEC-2026-0436, 7.5 HIGH, panic + unbounded allocation (OOM) in CFB/OLE2 parser on malformed input. Fix ≥0.38.0. DIRECTLY RELEVANT: rupirate-excel / rupirate-simple-excel parse user-uploaded spreadsheets.
  - lopdf 0.35.0 — RUSTSEC-2026-0187, 7.5 HIGH, stack overflow via deeply nested PDF objects. Fix ≥0.42.0. DIRECTLY RELEVANT: rupirate-pdf-to-text parses user PDFs.
  - quick-xml 0.37.5 + 0.38.4 — RUSTSEC-2026-0194 (7.5 HIGH, quadratic dup-attribute check) + RUSTSEC-2026-0195 (7.5 HIGH, unbounded NsReader allocation → memory-exhaustion DoS). Fix ≥0.41.0. Relevant wherever XML is parsed (spreadsheet-ods, simple-excel XLSX, sitemap XML gen/parse).
  - zip 2.2.3 + 4.6.1 — 7 advisories × 2 versions = 14 entries: RUSTSEC-2025-0168 (7.3 path traversal → arbitrary file write), 2026-0367 (7.3 SUID/SGID preservation), 2026-0368 (7.3 symlink escape), 2026-0369 (9.1 CRITICAL, perms through symlinks), 2026-0429 (7.5 abort on large symlink), 2026-0545 (6.5 AES auth code unchecked), 2026-0548 (local-header name mismatch). Fix ≥9.0.0 (0548: ≥9.0.5). RELEVANCE NUANCE (checked by reading code): NO `.extract()` call exists in any rupirate src/ — backup.rs:206,217 and spreadsheet-ods lib.rs:86 use ZipArchive::by_index/by_name + read_to_end into memory, never writing entry names to disk. So the extract-specific advisories (traversal/symlink/SUID/perms/abort) are NOT directly reachable through rupirate code; 0545/0548 (read-path) apply. Still: upgrade zip.
- The 9 warnings: unmaintained chrono 0.4.45 (RUSTSEC-2026-0543), fxhash 0.2.1 (2025-0057), kuchiki 0.8.1 (2023-0019), paste 1.0.15 (2024-0436), proc-macro-error 1.0.4 (2024-0370), rustybuzz 0.20.1 (2026-0206), ttf-parser 0.15.2 + 0.25.1 (2026-0192); unsound rand 0.7.3 (RUSTSEC-2026-0097, fix ≥0.8.6/0.9.3/0.10.1). All "no fixed upgrade available" except rand. Severity: Low–Medium (transitive, unmaintained — mostly via printpdf/resvg/font stacks, not rupirate code).

## 7. cargo deny — DONE (cargo-deny 0.22.2, defaults, no deny.toml)
- Note: `cargo deny --version` failed before install, but the install reported "cargo-deny v0.22.2 is already installed" — a parallel QA worker likely installed it into the shared ~/.cargo/bin in the meantime. Ran `cargo deny check` → **EXIT=5: advisories FAILED, bans ok, licenses FAILED, sources ok**. Log qa-phase0/cargo-deny.log (72,422 lines).
- Advisories: 21 instances, 12 distinct IDs — the same set as audit's 20 + chrono unmaintained (RUSTSEC-2026-0543). Consistent with audit.
- Bans: ok. Sources: ok.
- Licenses: 735× "error[rejected]: failed to satisfy license requirements" — ALL are "license is not explicitly allowed" because the default config (no deny.toml, first line of log: "unable to find a config path, falling back to default config") has an empty allowlist — even MIT and Apache-2.0 are rejected (MIT OR Apache-2.0 ×303, MIT ×205, Apache-2.0 OR MIT ×39...). 41 distinct expressions, all standard permissive (MIT/Apache/BSD/Zlib/Unicode/MPL-2.0/ISC/CC0/Unlicense/BSL/bzip2/NCSA/CDLA). Only copyleft-adjacent: "MIT OR Apache-2.0 OR LGPL-2.1-or-later" ×2 — an OR choice, so a permissive option always exists. CONCLUSION: licenses FAILED is a config artifact, not a real license problem; a deny.toml allowing the standard permissive set would pass. No GPL-only/AGPL/proprietary crate found.

## 8. cargo geiger — NOT TESTED (tool unusable in this environment; first-party unsafe measured directly instead)
- Install: attempt 1 (`cargo install cargo-geiger --locked`, TMPDIR+target-dir on disk) DIED mid-build with no exit line — process gone, log frozen at "Compiling gix v0.79.0" since 01:42 (plausibly OOM-killed under parallel-worker load; 7.9 GB RAM, 2.8 GB free at retry). Attempt 2 (nohup, CARGO_BUILD_JOBS=1) SUCCEEDED after 61m37s: cargo-geiger 0.14.0. Logs qa-phase0/install-geiger.log, install-geiger2.log.
- Run attempts:
  - `cargo geiger` at workspace root → EXIT=1: "manifest path ... is a virtual manifest, but this command requires running against an actual package in this workspace". No --workspace flag exists.
  - `cargo geiger -p rupirate-url-signer` from root → same virtual-manifest error.
  - From rupirate-url-signer/ → ran 3m31s (check phase), then syn parse failures on 3 dependency files (signal-hook-registry-1.4.8 lib.rs, aws-lc-rs process-criterion-csv.rs, syn-1.0.109 tests/test_item.rs — geiger 0.14.0's old syn can't parse newer sources); tree output was lost to a tail pipe. No usable per-crate table obtained.
  - From rupirate-settings/ → TIMED OUT at 600s (EXIT=124) still in the cargo-check phase. At 3.5–10+ min per crate × 55 crates, a full run is infeasible here.
  - VERDICT: geiger NOT TESTED for the workspace. Reasons: virtual-manifest limitation + per-package runs of 3.5–10+ min + syn parse failures on current dependency sources.
- SUBSTITUTE DIRECT MEASUREMENT (first-party unsafe — the exact question geiger answers for our own code): `grep -rho 'unsafe' rupirate-*/src --include='*.rs'` → **0 hits across all 247 src files in all 55 crates**. No `unsafe` block, `unsafe fn`, `unsafe impl`, or `unsafe extern` anywhere in rupirate code. So every crate's first-party unsafe count is 0 by exhaustive grep; only transitive (dependency) unsafe remains unmeasured — that is what a working geiger run would add, and it is dominated by the shared framework/deps tree (tokio/serde/etc.), not by package code.

## 9. CLEANUP + VERIFICATION OF NO MODIFICATIONS
- `git status`: only `M QA-LOG.md` + untracked `qa-phase0-notes.md`, `qa-phase0/` (my logs). No package source touched. (qa-phase6-notes.md, rename.sh are another worker's files, untouched.)
- Removed my 1.5 GB install scratch `.cargo-install-target/` (cargo-audit/deny/geiger binaries remain installed in ~/.cargo/bin). Left `.tmpdir/` (92K, per instructions) and `qa-phase0/` logs (5.0M).
- All 8 tasks complete except geiger (NOT TESTED, reasons above). No source modified, nothing published, nothing deleted outside ~/workspace/rupirate/ (except my own /tmp/cargo-install* build scratch, freed when /tmp filled).
