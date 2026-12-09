# Rupirate publish program — state

## Plan change (user, 2026-12-07 ~23:26 EST)
"you have to keep working on packages.... git publish will be at the end."
- NO per-package GitHub pushes. The blocked Phase 1 push retry is cancelled — do not act on it.
- Keep working the packages: loop one at a time + crates.io publish for each that meets the standards.
- At the very END of the program (after the last package in the list is finished): ONE GitHub snapshot push of everything published, then report it.

## Published on crates.io, NOT yet pushed to GitHub
- passport 0.2.0 (commit d6e64d8)
- sanctum 0.3.0 (commit 517c592)
- cashier 0.3.0 (commit 4cf9344)
- permission 0.3.0 (commit 249181e)
- tenancy 0.4.0 (commit 8eae8e2)
- crawler 0.1.0 (commit b32180d)
- browsershot 0.1.0 (commit a8f368d)
- pdf 0.1.0 (commit 9863081)
- db-dumper 0.1.0 (commit cab087d)
- honeypot 0.1.0 (commit 44fc3e2)
- suspicious-login 0.1.0 (commit e7cd9ae)
- response-cache 0.1.0 (commit 67f1476 + 4d88ebc)
- site-search 0.1.0 (commit de62727 + 22bf8b5)
- settings 0.1.0 (commit b967641)
- excel 0.1.0 (commit c02122c)
- simple-excel 0.1.0 (commits 2e14279 + c93744c)
- spreadsheet-ods 0.1.0 (commits 04da9b3 + 8fd85b8)
- dompdf 0.1.0 (commit 644def2)
- pdf-to-text 0.1.0 (commit 57d2e1b)
- image 0.1.0 (commits 28a6f6b + 647e7e9)
- spatie-image 0.1.0 (commits f4be394 + 8c3b427)
- image-optimizer 0.1.0 (commits 0cd5f3c + 5a5335b)
- ssl-certificate 0.1.0 (commits 8977972 + 9161915)
- feed 0.1.0 (commit 584413c)
- sitemap 0.1.0 (commit 66dac10)
- robots-txt 0.1.0 (commits 7b8fa44 + c85bc2c)
- activitylog 0.1.0 (commits 4d0b972 + 58b15a4)
- backup 0.1.0 (commits bc98400 + 7419046) — published 2026-12-08 ~11:08 UTC, 68 tests (54 unit + 14 integration, 1 ignored doctest), README 98 lines, DOCUMENTATION.md 491 lines. https://crates.io/crates/rupirate-backup
- analytics 0.1.0 (commits eec067c + 6a8aeeb) — published 2026-12-08 ~11:25 UTC, 47 tests (19 unit + 1 live-HTTP + 20 integration + 7 red-team, 1 ignored doctest), README 82 lines, DOCUMENTATION.md 414 lines. https://crates.io/crates/rupirate-analytics
- mailcoach-sdk 0.1.0 (commit d4ae7bf) — published 2026-12-08 ~11:47 UTC, 36 tests (33 in tests/package.rs + 3 doctests, 2 ignored), README 80 lines, DOCUMENTATION.md 480 lines. https://crates.io/crates/rupirate-mailcoach-sdk
- mailcoach-mailer 0.1.0 (commits 92a1528 + 25eaaff) — published 2026-12-08 ~12:02 UTC, 27 tests (10 unit + 16 integration + 1 doctest, 3 ignored), README 86 lines, DOCUMENTATION.md 341 lines. https://crates.io/crates/rupirate-mailcoach-mailer
- holidays 0.1.0 (commit e570a8d) — published 2026-12-08 ~12:21 UTC, 59 tests (12 unit + 27 integration + 13 red-team + 6 doc-example + 1 doctest), README 83 lines, DOCUMENTATION.md 516 lines. https://crates.io/crates/rupirate-holidays
- opening-hours 0.1.0 (commit ebe92c7) — published 2026-12-08 ~12:41 UTC, 115 tests (32 unit + 35 doc-example + 30 integration + 16 red-team + 2 doctests), README 82 lines, DOCUMENTATION.md 871 lines. https://crates.io/crates/rupirate-opening-hours
- period 0.1.0 (commit 5169d44) — published 2026-12-08 ~12:55 UTC, 74 tests (51 unit + 10 integration + 12 red-team + 1 doctest), README 80 lines, DOCUMENTATION.md 586 lines. https://crates.io/crates/rupirate-period
- scramble 0.1.0 (commits 16dc764 + 72aa3b1) — published 2026-12-08 ~13:11 UTC, 41 tests (20 unit + 2 no-docs + 9 integration + 10 red-team, 5 ignored doctests), README 90 lines, DOCUMENTATION.md 412 lines. https://crates.io/crates/rupirate-scramble
- og-image 0.1.0 (commits 541aec8 + e768150) — published 2026-12-08 ~13:27 UTC, 43 tests (34 unit + 9 integration, 3 ignored doctests), README 105 lines, DOCUMENTATION.md 377 lines. https://crates.io/crates/rupirate-og-image

## Final GitHub snapshot push — DONE 2026-12-08 ~13:52 UTC
- Live head BEFORE push verified to match sync record: 2c8a445b7d578cda62263555a116c6ae81cdbbbc (medialibrary). Diff base: local commit 0defdde ("all crates standalone"); coverage verified — no Phase 2 commits in the gap window (Dec 4 18:10 UTC → 0defdde), Phase 1 changes covered by entries 18–27 + tenancy snapshot 8791bc10 + 0f5184a2 Cargo.tomls; image commit 647e7e9 touched only root IMAGE-COMPLETION-REPORT.md (included).
- Pushed 465 files (4.54 MiB UTF-8, all verified UTF-8, no symlinks) in 4 batches of ~1.19 MiB (135/119/115/96 files), all approvals granted, no timeouts:
  - Batch 1: decf285d27e674735f8615ff19e0ff8d9276fea5 (135 files)
  - Batch 2: 312fe364edbcbdd9c1f37ac882dc0ea7ab2b2bbe (119 files)
  - Batch 3: 6f96bdd58fc22fcdb83808e97bbd969fe8fd449a (115 files)
  - Batch 4: 570bd91ab229c1daf44008d1b8eb614162114ac4 (96 files)
- New GitHub head: 570bd91ab229c1daf44008d1b8eb614162114ac4. Sync record now 34 entries (4 appended).
- VERIFIED at the new head via get_file_contents: passport 0.2.0, sanctum 0.3.0, cashier 0.3.0, permission 0.3.0, tenancy 0.4.0; all 31 Phase 2 crates 0.1.0; info crate `rupirate` 0.1.0; medialibrary still 0.2.0; root Cargo.toml members = current 38-member workspace. All 38 published crates now on GitHub.
- INCLUDED: the rupirate info crate 0.1.0 (5 files) — state file had it as "separate decision, not part of this program", but the final-push brief said include if unsure, since it is a published workspace member.
- NOT LANDED (11 binary test fixtures, snapshot-push cannot carry non-UTF-8 content — connector limitation, needs a different push method if wanted): dompdf tests/fixtures/logo.png; excel tests/fixtures/big.xlsx, users.ods, users.xls, users.xlsx, xxe.xlsx, zip-slip.xlsx; simple-excel tests/fixtures/multi.ods, multi.xls, people.ods, people.xls. None were on GitHub before either. Everything else pushed.
- NOT pushed (by design): socialite (removed locally, excluded), the 18 removed crates (snapshot pushes cannot delete files — their old files remain on GitHub), Cargo.lock (deliberately uncommitted), target/ build outputs.

## Already on GitHub (do NOT re-push unless changed)
- medialibrary 0.2.0 — published and pushed, GitHub head 2c8a445b ("Snapshot: rupirate-medialibrary 0.2.0…"), sync record 30 entries.
- rupirate info crate 0.1.0 — published, never pushed (separate decision, not part of this program).

## Cargo.lock note (backup worker, 2026-12-08)
- The backup worker bumped serde_json 1.0.154 → 1.0.157 in the workspace Cargo.lock, clearing the 3 advisories (RUSTSEC-2026-0649/0650) flagged during the honeypot loop. The lockfile itself remains uncommitted per program convention.

## Phase 1 GitHub push attempt (blocked, now cancelled)
- Worker verified all per-crate diffs and built the passport manifest (/tmp/passport-manifest.txt, may be stale by final-push time — rebuild then).
- Push failed on egress approval timeout (~30 min wait, approval_id connector-attempt-2b9244867e… timed out). Nothing landed; head stayed 2c8a445b; sync record unchanged.
- Do NOT retry this as a standalone push. The final push at program end covers these five crates.

## Phase 2 progress
- crawler — loop complete (clean verdict, 61 tests), published 0.1.0. Awaiting GitHub push (final push).
- browsershot — loop complete (clean verdict, 51 tests), published 0.1.0 on 2026-12-08 ~04:34 UTC, commit a8f368d (README 80 lines after a one-line fix). Awaiting GitHub push (final push).
- pdf — loop complete (clean verdict, 61 tests), published 0.1.0 on 2026-12-08 ~04:52 UTC, commit 9863081 (README 106 lines, DOCUMENTATION.md 515 lines). Awaiting GitHub push (final push).
- db-dumper — loop complete (clean verdict, 44 tests), published 0.1.0 on 2026-12-08 ~05:08 UTC, commit cab087d (README 84 lines, DOCUMENTATION.md 690 lines). Awaiting GitHub push (final push).
- honeypot — loop complete (clean verdict, 41 tests), published 0.1.0 on 2026-12-08 ~05:29 UTC, commit 44fc3e2 (README 85 lines, DOCUMENTATION.md 357 lines). Awaiting GitHub push (final push).
- suspicious-login — loop complete (clean verdict, 79 tests), published 0.1.0 on 2026-12-08 ~06:03 UTC, commit e7cd9ae (README 108 lines, DOCUMENTATION.md 665 lines). Awaiting GitHub push (final push).
- response-cache — loop complete (clean verdict, 52 tests), published 0.1.0 on 2026-12-08 ~06:26 UTC, commits 67f1476 + 4d88ebc (README 98 lines, DOCUMENTATION.md 427 lines). Awaiting GitHub push (final push).
- site-search — loop complete (clean verdict, 53 tests), published 0.1.0 on 2026-12-08 ~06:47 UTC, commits de62727 + 22bf8b5 (README 83 lines, DOCUMENTATION.md 335 lines). Awaiting GitHub push (final push).
- settings — loop complete (clean verdict, 46 tests), published 0.1.0 on 2026-12-08 ~07:06 UTC, commit b967641 (README 102 lines, DOCUMENTATION.md 439 lines). Awaiting GitHub push (final push).
- excel — loop complete (clean verdict, 48 tests), published 0.1.0 on 2026-12-08 ~07:22 UTC, commit c02122c (README 94 lines, DOCUMENTATION.md 415 lines). Awaiting GitHub push (final push).
- simple-excel — loop complete (clean verdict, 68 tests), published 0.1.0 on 2026-12-08 ~07:37 UTC, commits 2e14279 + c93744c (README 81 lines, DOCUMENTATION.md 418 lines). Awaiting GitHub push (final push).
- spreadsheet-ods — loop complete (clean verdict, 31 tests), published 0.1.0 on 2026-12-08 ~07:49 UTC, commits 04da9b3 + 8fd85b8 (README 88 lines, DOCUMENTATION.md 335 lines). Awaiting GitHub push (final push).
- dompdf — loop complete (clean verdict, 37 tests), published 0.1.0 on 2026-12-08 ~08:12 UTC, commit 644def2 (README 82 lines, DOCUMENTATION.md 430 lines). Awaiting GitHub push (final push).
- pdf-to-text — loop complete (clean verdict, 31 tests), published 0.1.0 on 2026-12-08 ~08:25 UTC, commit 57d2e1b (README 80 lines, DOCUMENTATION.md 280 lines). Awaiting GitHub push (final push).
- image — loop complete (clean verdict, 50 tests), published 0.1.0 on 2026-12-08 ~08:57 UTC, commits 28a6f6b + 647e7e9 (README 85 lines, DOCUMENTATION.md 463 lines). Awaiting GitHub push (final push).
- spatie-image — loop complete (clean verdict, 56 tests), published 0.1.0 on 2026-12-08 ~09:09 UTC, commits f4be394 + 8c3b427 (README 89 lines, DOCUMENTATION.md 580 lines). Awaiting GitHub push (final push).
- image-optimizer — loop complete (clean verdict, 36 tests), published 0.1.0 on 2026-12-08 ~09:25 UTC, commits 0cd5f3c + 5a5335b (README 80 lines, DOCUMENTATION.md 395 lines). Awaiting GitHub push (final push).
- ssl-certificate — loop complete (clean verdict, 27 tests: 15 unit + 11 integration + 1 doctest, 1 ignored live example.com fetch), published 0.1.0 on 2026-12-08 ~09:39 UTC, commits 8977972 + 9161915 (README 82 lines, DOCUMENTATION.md 368 lines). Awaiting GitHub push (final push).
- feed — loop complete (clean verdict, 31 tests: 21 unit + 10 integration), published 0.1.0 on 2026-12-08 ~09:51 UTC, commit 584413c (README 82 lines, DOCUMENTATION.md 477 lines). Awaiting GitHub push (final push).
- sitemap — loop complete (clean verdict, 67 tests: 42 unit + 16 crawl integration + 7 package integration + 1 command/crawl integration + 1 doctest, 2 ignored), published 0.1.0 on 2026-12-08 ~10:19 UTC, commit 66dac10 (README 88 lines, DOCUMENTATION.md 579 lines). Awaiting GitHub push (final push).
- robots-txt — loop complete (clean verdict, 53 tests: 38 unit + 6 Robots integration + 8 file-loading integration + 1 doctest, 1 ignored live example.com check), published 0.1.0 on 2026-12-08 ~10:32 UTC, commits 7b8fa44 + c85bc2c (README 80 lines, DOCUMENTATION.md 452 lines). Awaiting GitHub push (final push).
- activitylog — loop complete (clean verdict, 32 tests: 12 unit + 16 integration + 4 red-team), published 0.1.0 on 2026-12-08 ~10:44 UTC, commits 4d0b972 + 58b15a4 (README 88 lines, DOCUMENTATION.md 486 lines). Awaiting GitHub push (final push).
- backup — loop complete (clean verdict, 68 tests: 54 unit + 14 integration, 1 ignored doctest), published 0.1.0 on 2026-12-08 ~11:08 UTC, commits bc98400 + 7419046 (README 98 lines, DOCUMENTATION.md 491 lines). Awaiting GitHub push (final push).
- analytics — loop complete (clean verdict, 47 tests: 19 unit + 1 live-HTTP + 20 integration + 7 red-team, 1 ignored doctest), published 0.1.0 on 2026-12-08 ~11:25 UTC, commits eec067c + 6a8aeeb (README 82 lines, DOCUMENTATION.md 414 lines). Awaiting GitHub push (final push).
- mailcoach-sdk — loop complete (clean verdict, 36 tests: 33 in tests/package.rs + 3 doctests, 2 ignored), published 0.1.0 on 2026-12-08 ~11:47 UTC, commit d4ae7bf (README 80 lines, DOCUMENTATION.md 480 lines). Awaiting GitHub push (final push).
- mailcoach-mailer — loop complete (clean verdict, 27 tests: 10 unit + 16 integration + 1 doctest, 3 ignored), published 0.1.0 on 2026-12-08 ~12:02 UTC, commits 92a1528 + 25eaaff (README 86 lines, DOCUMENTATION.md 341 lines). Awaiting GitHub push (final push).
- holidays — loop complete (clean verdict, 59 tests: 12 unit + 27 integration + 13 red-team + 6 doc-example + 1 doctest), published 0.1.0 on 2026-12-08 ~12:21 UTC, commit e570a8d (README 83 lines, DOCUMENTATION.md 516 lines). Awaiting GitHub push (final push).
- opening-hours — loop complete (clean verdict, 115 tests on fresh re-run: 32 unit + 35 doc-example + 30 integration + 16 red-team + 2 doctests; loop worker reported 117 — 2-test count difference, 0 failures either way), published 0.1.0 on 2026-12-08 ~12:41 UTC, commit ebe92c7 (README 82 lines, DOCUMENTATION.md 871 lines). Full upstream parity build (exceptions, filters, previous searches, diffs, timezones, JSON factory, structured data, optional holidays feature). Awaiting GitHub push (final push).
- period — loop complete (clean verdict, 74 tests: 51 unit + 10 integration + 12 red-team + 1 doctest), published 0.1.0 on 2026-12-08 ~12:55 UTC, commit 5169d44 (README 80 lines, DOCUMENTATION.md 586 lines). Full upstream parity build (precision, boundaries, subtract, symmetric difference, renew, collection, iteration, visualizer). Awaiting GitHub push (final push).
- scramble — loop complete (clean verdict, 41 tests: 20 unit + 2 no-docs + 9 integration + 10 red-team, 5 ignored doctests), published 0.1.0 on 2026-12-08 ~13:11 UTC, commits 16dc764 + 72aa3b1 (README 90 lines, DOCUMENTATION.md 412 lines). Live docs routes from a snapshot, query_params struct expansion, error-response helpers, auth-middleware inference, domain servers; validation-rule and return-type inference documented as framework-blocked. Awaiting GitHub push (final push).
- og-image — loop complete (clean verdict, 43 tests: 34 unit + 9 integration, 3 ignored doctests), published 0.1.0 on 2026-12-08 ~13:27 UTC, commits 541aec8 + e768150 (README 105 lines, DOCUMENTATION.md 377 lines). Awaiting GitHub push (final push).
- Remaining order: NONE. og-image was the last package (#31) and is now published — ALL 38 workspace members are on crates.io (37 program crates + info crate 0.1.0, excluding socialite). The program moves to the single final GitHub snapshot push of everything published.
- Excluded: socialite (removed locally, yank decision open), medialibrary (done), rupirate info crate (no loop).

## Final push checklist (at program end)
- Rebuild manifests fresh (diff base: local commit 0defdde "all crates standalone", equivalent of GitHub snapshot 0f5184a2; verify live head matches sync record first).
- Push all published-but-unpushed crates' changed files in one snapshot (or ~1.3 MiB batches if needed).
- Verify each crate's Cargo.toml on GitHub at the new head; append SHA(s) to the sync record.
