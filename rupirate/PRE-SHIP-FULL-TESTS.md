# Pre-ship full workspace tests

Status: RUN 1 COMPLETE (69 members, framework 0.3 for most of the run);
RUN 2 on laravel-rust 0.4 (70 members incl. rebuilt rupirate-socialite)
IN PROGRESS — this file will be updated with run 2 results. Do not ship
on run 1 alone.

## Method

- Per-crate `cargo test -p <crate> --offline -j 2` for every workspace
  member, so exact pass/fail/ignored counts per crate are captured even
  if one crate fails. Counts sum every test binary plus doctests
  (`test result:` lines). Environment for every command:
  `PATH="$HOME/.cargo/bin:$HOME/.laravel/bin:$PATH"`,
  `TMPDIR=/home/hatch/workspace/.tmpdir`, `CARGO_PROFILE_DEV_DEBUG=0`,
  `CARGO_INCREMENTAL=0`, `RUST_TEST_THREADS=2`.
- Crates with optional-feature code were run with `--all-features`:
  captcha, cashier, geoip, mailbox, newsletter, opening-hours,
  passport, push-notifications, settings, socialite-providers,
  tenancy. Facade primary run: `--features cli` (exercises CLI +
  registry). Facade `--all-features` is run as a supplementary job in
  run 2 (feasible: all-features check was clean in the program report;
  it compiles all package features together).
- Nothing was published or pushed. No code was edited by this track in
  run 1 (zero failures, so zero fixes). Logs: `.pre-ship-logs/<crate>.log`
  (run 1), `.pre-ship-logs/run2/<crate>.log` (run 2).

## Tree state / timing (run 1)

- Run 1 window: 2026-12-17T02:18:16Z to ~05:07Z, alphabetical per
  crate, in batches (the first long batch was SIGTERM-killed by the
  runtime at ~72 min during rupirate-image; remaining crates were
  resumed in smaller batches — no crate was skipped or double-counted
  in the table; rupirate-money also had an earlier smoke run, not
  counted).
- The tree moved during run 1 (concurrent tracks): permission,
  impersonate, version/docs, deny.toml, cashier sandbox harness,
  geoip maxmind, webhook DX (cashier/webhook-client/mailbox).
  Examples: geoip code edits landed 02:54Z, before its 03:24Z test;
  facade registry.rs changed 03:22Z, after the 02:18Z facade-cli run,
  so that row is stale w.r.t. registry and is superseded by run 2;
  webhook-client tested 04:59Z (22 passed, up from 18 in the program
  report, consistent with webhook DX edits having landed).
- Framework version: laravel-rust pins were `0.3` when run 1 started.
  The 0.4 pin bump landed mid-run at 2026-12-17T04:42:30Z (bulk
  Cargo.toml mtimes; Cargo.lock now resolves laravel-rust 0.4.0).
  Crates starting before 04:42Z therefore prove the 0.3 state;
  translatable (04:43Z), webhook-client (04:59Z) and webhook-server
  (05:05Z) already ran on 0.4; tenancy (04:41–04:43Z) straddled the
  bump. Socialite: removed-then-restored decision during the run;
  rupirate-socialite was rebuilt locally (0.3.0, laravel-rust 0.4) and
  the workspace became 70 members at ~04:54Z, after run 1's member
  list was fixed at 69 — socialite is NOT in run 1 and IS in run 2.
- Final integration rerun still required after all tracks land
  (facade CLI/registry at 69 rows, cashier/webhook-client/mailbox
  webhook DX, permission Postgres, impersonate), on framework 0.4.

## Run 1 results (69 crates)

Totals: **3110 passed, 0 failed, 190 ignored**, 69/69 crates exit 0.
No failures found; no fixes made by this track; no disk-quota failure
(50–58 GiB available throughout; `cargo clean` was NOT run).

| Crate | Passed | Failed | Ignored | Command | Started (UTC) |
|---|---:|---:|---:|---|---|
| rupirate | 28 | 0 | 1 | `cargo test -p rupirate --offline -j 2 --features cli` | 2026-12-17T02:18:16+0000 |
| rupirate-activitylog | 38 | 0 | 3 | `cargo test -p rupirate-activitylog --offline -j 2` | 2026-12-17T02:18:52+0000 |
| rupirate-analytics | 51 | 0 | 1 | `cargo test -p rupirate-analytics --offline -j 2` | 2026-12-17T02:19:58+0000 |
| rupirate-backup | 78 | 0 | 1 | `cargo test -p rupirate-backup --offline -j 2` | 2026-12-17T02:23:38+0000 |
| rupirate-browsershot | 52 | 0 | 0 | `cargo test -p rupirate-browsershot --offline -j 2` | 2026-12-17T02:34:35+0000 |
| rupirate-captcha | 15 | 0 | 3 | `cargo test -p rupirate-captcha --offline -j 2 --all-features` | 2026-12-17T02:36:43+0000 |
| rupirate-cashier | 90 | 0 | 6 | `cargo test -p rupirate-cashier --offline -j 2 --all-features` | 2026-12-17T02:37:41+0000 |
| rupirate-codes | 21 | 0 | 4 | `cargo test -p rupirate-codes --offline -j 2` | 2026-12-17T02:47:40+0000 |
| rupirate-comments | 18 | 0 | 2 | `cargo test -p rupirate-comments --offline -j 2` | 2026-12-17T02:48:37+0000 |
| rupirate-crawler | 70 | 0 | 0 | `cargo test -p rupirate-crawler --offline -j 2` | 2026-12-17T02:49:22+0000 |
| rupirate-csp | 26 | 0 | 4 | `cargo test -p rupirate-csp --offline -j 2` | 2026-12-17T02:53:26+0000 |
| rupirate-db-dumper | 52 | 0 | 0 | `cargo test -p rupirate-db-dumper --offline -j 2` | 2026-12-17T02:55:23+0000 |
| rupirate-dompdf | 42 | 0 | 4 | `cargo test -p rupirate-dompdf --offline -j 2` | 2026-12-17T02:56:57+0000 |
| rupirate-excel | 53 | 0 | 4 | `cargo test -p rupirate-excel --offline -j 2` | 2026-12-17T03:19:16+0000 |
| rupirate-feed | 42 | 0 | 3 | `cargo test -p rupirate-feed --offline -j 2` | 2026-12-17T03:22:49+0000 |
| rupirate-ffmpeg | 22 | 0 | 3 | `cargo test -p rupirate-ffmpeg --offline -j 2` | 2026-12-17T03:23:13+0000 |
| rupirate-fortify | 24 | 0 | 5 | `cargo test -p rupirate-fortify --offline -j 2` | 2026-12-17T03:23:59+0000 |
| rupirate-geoip | 14 | 0 | 2 | `cargo test -p rupirate-geoip --offline -j 2 --all-features` | 2026-12-17T03:24:36+0000 |
| rupirate-health | 31 | 0 | 2 | `cargo test -p rupirate-health --offline -j 2` | 2026-12-17T03:25:07+0000 |
| rupirate-holidays | 62 | 0 | 0 | `cargo test -p rupirate-holidays --offline -j 2` | 2026-12-17T03:25:41+0000 |
| rupirate-honeypot | 50 | 0 | 5 | `cargo test -p rupirate-honeypot --offline -j 2` | 2026-12-17T03:26:23+0000 |
| rupirate-horizon | 19 | 0 | 2 | `cargo test -p rupirate-horizon --offline -j 2` | 2026-12-17T03:29:02+0000 |
| rupirate-image | 81 | 0 | 1 | `cargo test -p rupirate-image --offline -j 2` | 2026-12-17T03:30:52+0000 |
| rupirate-image-optimizer | 36 | 0 | 0 | `cargo test -p rupirate-image-optimizer --offline -j 2` | 2026-12-17T03:32:09+0000 |
| rupirate-impersonate | 23 | 0 | 7 | `cargo test -p rupirate-impersonate --offline -j 2` | 2026-12-17T03:32:29+0000 |
| rupirate-localization | 16 | 0 | 3 | `cargo test -p rupirate-localization --offline -j 2` | 2026-12-17T03:33:00+0000 |
| rupirate-mailbox | 19 | 0 | 2 | `cargo test -p rupirate-mailbox --offline -j 2 --all-features` | 2026-12-17T03:33:19+0000 |
| rupirate-mailcoach-mailer | 29 | 0 | 3 | `cargo test -p rupirate-mailcoach-mailer --offline -j 2` | 2026-12-17T03:33:47+0000 |
| rupirate-mailcoach-sdk | 37 | 0 | 2 | `cargo test -p rupirate-mailcoach-sdk --offline -j 2` | 2026-12-17T03:34:13+0000 |
| rupirate-markdown | 33 | 0 | 3 | `cargo test -p rupirate-markdown --offline -j 2` | 2026-12-17T03:34:51+0000 |
| rupirate-mcp | 25 | 0 | 3 | `cargo test -p rupirate-mcp --offline -j 2` | 2026-12-17T03:35:11+0000 |
| rupirate-medialibrary | 102 | 0 | 1 | `cargo test -p rupirate-medialibrary --offline -j 2` | 2026-12-17T03:35:36+0000 |
| rupirate-model-states | 21 | 0 | 7 | `cargo test -p rupirate-model-states --offline -j 2` | 2026-12-17T03:42:23+0000 |
| rupirate-money | 18 | 0 | 2 | `cargo test -p rupirate-money --offline -j 2` | 2026-12-17T03:43:26+0000 |
| rupirate-nestedset | 23 | 0 | 5 | `cargo test -p rupirate-nestedset --offline -j 2` | 2026-12-17T03:43:48+0000 |
| rupirate-newsletter | 19 | 0 | 2 | `cargo test -p rupirate-newsletter --offline -j 2 --all-features` | 2026-12-17T03:44:42+0000 |
| rupirate-og-image | 43 | 0 | 3 | `cargo test -p rupirate-og-image --offline -j 2` | 2026-12-17T03:45:19+0000 |
| rupirate-opening-hours | 122 | 0 | 0 | `cargo test -p rupirate-opening-hours --offline -j 2 --all-features` | 2026-12-17T03:46:10+0000 |
| rupirate-passkeys | 19 | 0 | 3 | `cargo test -p rupirate-passkeys --offline -j 2` | 2026-12-17T03:47:23+0000 |
| rupirate-passport | 181 | 0 | 3 | `cargo test -p rupirate-passport --offline -j 2 --all-features` | 2026-12-17T03:48:04+0000 |
| rupirate-pdf | 65 | 0 | 3 | `cargo test -p rupirate-pdf --offline -j 2` | 2026-12-17T03:56:49+0000 |
| rupirate-pdf-to-text | 32 | 0 | 0 | `cargo test -p rupirate-pdf-to-text --offline -j 2` | 2026-12-17T04:00:25+0000 |
| rupirate-period | 79 | 0 | 0 | `cargo test -p rupirate-period --offline -j 2` | 2026-12-17T04:02:07+0000 |
| rupirate-permission | 102 | 0 | 0 | `cargo test -p rupirate-permission --offline -j 2` | 2026-12-17T04:02:34+0000 |
| rupirate-phone | 26 | 0 | 2 | `cargo test -p rupirate-phone --offline -j 2` | 2026-12-17T04:04:49+0000 |
| rupirate-pulse | 27 | 0 | 2 | `cargo test -p rupirate-pulse --offline -j 2` | 2026-12-17T04:05:30+0000 |
| rupirate-push-notifications | 21 | 0 | 4 | `cargo test -p rupirate-push-notifications --offline -j 2 --all-features` | 2026-12-17T04:06:11+0000 |
| rupirate-query-builder | 33 | 0 | 8 | `cargo test -p rupirate-query-builder --offline -j 2` | 2026-12-17T04:06:39+0000 |
| rupirate-response-cache | 59 | 0 | 6 | `cargo test -p rupirate-response-cache --offline -j 2` | 2026-12-17T04:07:23+0000 |
| rupirate-robots-txt | 68 | 0 | 1 | `cargo test -p rupirate-robots-txt --offline -j 2` | 2026-12-17T04:10:50+0000 |
| rupirate-sanctum | 61 | 0 | 0 | `cargo test -p rupirate-sanctum --offline -j 2` | 2026-12-17T04:11:40+0000 |
| rupirate-scramble | 44 | 0 | 5 | `cargo test -p rupirate-scramble --offline -j 2` | 2026-12-17T04:12:45+0000 |
| rupirate-settings | 53 | 0 | 0 | `cargo test -p rupirate-settings --offline -j 2 --all-features` | 2026-12-17T04:16:04+0000 |
| rupirate-simple-excel | 73 | 0 | 0 | `cargo test -p rupirate-simple-excel --offline -j 2` | 2026-12-17T04:20:26+0000 |
| rupirate-site-search | 53 | 0 | 1 | `cargo test -p rupirate-site-search --offline -j 2` | 2026-12-17T04:21:55+0000 |
| rupirate-sitemap | 67 | 0 | 2 | `cargo test -p rupirate-sitemap --offline -j 2` | 2026-12-17T04:25:51+0000 |
| rupirate-sluggable | 26 | 0 | 5 | `cargo test -p rupirate-sluggable --offline -j 2` | 2026-12-17T04:26:32+0000 |
| rupirate-smtp | 36 | 0 | 5 | `cargo test -p rupirate-smtp --offline -j 2` | 2026-12-17T04:27:17+0000 |
| rupirate-socialite-providers | 29 | 0 | 3 | `cargo test -p rupirate-socialite-providers --offline -j 2 --all-features` | 2026-12-17T04:29:17+0000 |
| rupirate-sortable | 31 | 0 | 5 | `cargo test -p rupirate-sortable --offline -j 2` | 2026-12-17T04:29:42+0000 |
| rupirate-spatie-image | 73 | 0 | 0 | `cargo test -p rupirate-spatie-image --offline -j 2` | 2026-12-17T04:30:47+0000 |
| rupirate-spreadsheet-ods | 37 | 0 | 0 | `cargo test -p rupirate-spreadsheet-ods --offline -j 2` | 2026-12-17T04:32:30+0000 |
| rupirate-ssl-certificate | 32 | 0 | 1 | `cargo test -p rupirate-ssl-certificate --offline -j 2` | 2026-12-17T04:33:28+0000 |
| rupirate-suspicious-login | 87 | 0 | 3 | `cargo test -p rupirate-suspicious-login --offline -j 2` | 2026-12-17T04:36:20+0000 |
| rupirate-tags | 15 | 0 | 2 | `cargo test -p rupirate-tags --offline -j 2` | 2026-12-17T04:38:53+0000 |
| rupirate-tenancy | 78 | 0 | 15 | `cargo test -p rupirate-tenancy --offline -j 2 --all-features` | 2026-12-17T04:41:15+0000 |
| rupirate-translatable | 22 | 0 | 5 | `cargo test -p rupirate-translatable --offline -j 2` | 2026-12-17T04:43:22+0000 |
| rupirate-webhook-client | 22 | 0 | 3 | `cargo test -p rupirate-webhook-client --offline -j 2` | 2026-12-17T04:59:46+0000 |
| rupirate-webhook-server | 14 | 0 | 4 | `cargo test -p rupirate-webhook-server --offline -j 2` | 2026-12-17T05:05:28+0000 |

## Run 2 (laravel-rust 0.4, 70 members)

In progress. Results will replace/extend this section.
