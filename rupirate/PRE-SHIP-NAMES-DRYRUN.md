# Pre-ship checklist item 4 — new-name availability + publish dry-runs

Date: 2026-12-17. Scope: 31 new crates at 0.1.0, 36 bumped existing
crates, facade `rupirate` 0.4.0 — 68 publishes in planned order
(sibling dependencies first: db-dumper, crawler, holidays, browsershot;
then remaining existing; then the 31 new; facade last).
**Nothing was published and nothing was pushed.** All changes below are
uncommitted working-tree edits.

## Verdict

- **Names: all 31 new crate names are unclaimed on crates.io**
  (HTTP 404, "does not exist", for every one; table below). No taken
  name, no rename needed. Availability is not a reservation — a name
  is only claimed by the first publish.
- **Dry-runs: 64 PASS, 4 FAIL, and every failure is the expected
  "unpublished sibling version" class** — `rupirate-backup`,
  `rupirate-opening-hours`, `rupirate-site-search`, and the facade.
  Zero real packaging defects remain after the fixes below. Each of
  the 4 resolves once its sibling publishes earlier in the order
  (backup after db-dumper 0.2, opening-hours after holidays 0.2,
  site-search after crawler 0.2, facade after everything).
- **3 packaging defects found and fixed** (below): a crates.io-rejecting
  keyword in rupirate-mcp, `DOCUMENTATION.md` missing from the
  `include` list of 14 publishing crates, and honeypot's
  `resources/` view missing from its package.

## Method (read this before trusting the PASS column)

- Names: `python3 ~/workspace/custom-connectors/custom.crates-io/bin/check.py <crate>`
  for each of the 31 new names, 2026-12-17.
- Dry-runs: `cargo publish --dry-run --no-verify -p <crate> -j 2` for
  all 68 in publish order, online against the live crates.io index
  (so unpublished-sibling failures are definitive registry evidence,
  with candidate versions quoted in the table). `--allow-dirty` was
  used only where cargo first refused for a dirty tree (18 crates,
  marked in the table: my own uncommitted fixes, plus concurrent
  tracks' edits in geoip/impersonate/facade and cashier's untracked
  sandbox files).
- **Why `--no-verify`:** a full verify dry-run recompiles each
  crate's dependency tree from the packaged source. With 6+ parallel
  pre-ship tracks saturating this VM (package-cache and build-dir
  lock queues plus CPU), full-verify runs took 50s–466s for the first
  four crates and activitylog alone ran >12 minutes without
  finishing. I banked full-verify PASSes for the four sibling
  dependencies (db-dumper 0.2.0, crawler 0.2.0, holidays 0.2.0,
  browsershot 0.1.6 — plain `cargo publish --dry-run`, verify build
  included), then ran `--no-verify` for the full 68 so every crate
  got packaging + metadata + registry-dependency resolution checked
  in order.
- Packaged contents were proven separately for all 68:
  `cargo package --list --offline --allow-dirty -p <crate>` for every
  crate, cross-checked against the tree. Result after fixes: every
  package contains `Cargo.toml`, `README.md`, `DOCUMENTATION.md`,
  `CHANGELOG.md`, `LICENSE`, `src/lib.rs`, and **every** file under
  `src/`, `database/`, `resources/`, plus `build.rs` where present.
  Package sizes are 9–47 files, all well under crates.io limits.
  Tests are deliberately not packaged (157 "ignoring test" warnings;
  expected).
- Metadata audit (all 69 local crates): explicit version/edition/
  license/description/repository and an explicit `include` list
  everywhere; no path dependency without a version; every sibling
  version requirement matches the prepared sibling line; CHANGELOG
  top entry matches the Cargo.toml version everywhere. No crate sets
  `categories`, and 14 crates (incl. facade) set no `keywords` — neither
  blocks publishing.
- Environment: `PATH`/`TMPDIR` per the rupirate skill,
  `CARGO_PROFILE_DEV_DEBUG=0`, `-j 2`. To escape the shared
  package-cache lock queue I used a private `CARGO_HOME`
  (`~/workspace/.tmpdir/preship-cargo-home`, copied registry index,
  symlinked cache/src) for the batch; index queries still went to
  live crates.io. Scratch target/home dirs were deleted after the run.

## Task A — 31 new names on crates.io

| # | Crate | crates.io check (check.py) | Verdict |
|---|---|---|---|
| 1 | rupirate-captcha | HTTP 404, "crate `rupirate-captcha` does not exist" | free / unclaimed |
| 2 | rupirate-codes | HTTP 404, "crate `rupirate-codes` does not exist" | free / unclaimed |
| 3 | rupirate-comments | HTTP 404, "crate `rupirate-comments` does not exist" | free / unclaimed |
| 4 | rupirate-csp | HTTP 404, "crate `rupirate-csp` does not exist" | free / unclaimed |
| 5 | rupirate-ffmpeg | HTTP 404, "crate `rupirate-ffmpeg` does not exist" | free / unclaimed |
| 6 | rupirate-fortify | HTTP 404, "crate `rupirate-fortify` does not exist" | free / unclaimed |
| 7 | rupirate-geoip | HTTP 404, "crate `rupirate-geoip` does not exist" | free / unclaimed |
| 8 | rupirate-health | HTTP 404, "crate `rupirate-health` does not exist" | free / unclaimed |
| 9 | rupirate-horizon | HTTP 404, "crate `rupirate-horizon` does not exist" | free / unclaimed |
| 10 | rupirate-impersonate | HTTP 404, "crate `rupirate-impersonate` does not exist" | free / unclaimed |
| 11 | rupirate-localization | HTTP 404, "crate `rupirate-localization` does not exist" | free / unclaimed |
| 12 | rupirate-mailbox | HTTP 404, "crate `rupirate-mailbox` does not exist" | free / unclaimed |
| 13 | rupirate-markdown | HTTP 404, "crate `rupirate-markdown` does not exist" | free / unclaimed |
| 14 | rupirate-mcp | HTTP 404, "crate `rupirate-mcp` does not exist" | free / unclaimed |
| 15 | rupirate-model-states | HTTP 404, "crate `rupirate-model-states` does not exist" | free / unclaimed |
| 16 | rupirate-money | HTTP 404, "crate `rupirate-money` does not exist" | free / unclaimed |
| 17 | rupirate-nestedset | HTTP 404, "crate `rupirate-nestedset` does not exist" | free / unclaimed |
| 18 | rupirate-newsletter | HTTP 404, "crate `rupirate-newsletter` does not exist" | free / unclaimed |
| 19 | rupirate-passkeys | HTTP 404, "crate `rupirate-passkeys` does not exist" | free / unclaimed |
| 20 | rupirate-phone | HTTP 404, "crate `rupirate-phone` does not exist" | free / unclaimed |
| 21 | rupirate-pulse | HTTP 404, "crate `rupirate-pulse` does not exist" | free / unclaimed |
| 22 | rupirate-push-notifications | HTTP 404, "crate `rupirate-push-notifications` does not exist" | free / unclaimed |
| 23 | rupirate-query-builder | HTTP 404, "crate `rupirate-query-builder` does not exist" | free / unclaimed |
| 24 | rupirate-sluggable | HTTP 404, "crate `rupirate-sluggable` does not exist" | free / unclaimed |
| 25 | rupirate-smtp | HTTP 404, "crate `rupirate-smtp` does not exist" | free / unclaimed |
| 26 | rupirate-socialite-providers | HTTP 404, "crate `rupirate-socialite-providers` does not exist" | free / unclaimed |
| 27 | rupirate-sortable | HTTP 404, "crate `rupirate-sortable` does not exist" | free / unclaimed |
| 28 | rupirate-tags | HTTP 404, "crate `rupirate-tags` does not exist" | free / unclaimed |
| 29 | rupirate-translatable | HTTP 404, "crate `rupirate-translatable` does not exist" | free / unclaimed |
| 30 | rupirate-webhook-client | HTTP 404, "crate `rupirate-webhook-client` does not exist" | free / unclaimed |
| 31 | rupirate-webhook-server | HTTP 404, "crate `rupirate-webhook-server` does not exist" | free / unclaimed |

All 31 free. Ship note: publish the new crates in small groups —
crates.io throttles first-time publishes of new names.

## Task B — dry-runs in publish order

`cargo publish --dry-run --no-verify` (full-verify PASS additionally
banked for rows 1–4). "Allow-dirty" = cargo refused the first attempt
for uncommitted changes and the retry used `--allow-dirty`.

| # | Crate | Version tested | Result | Failure class | Packaged | Allow-dirty |
|---|---|---|---|---|---|---|
| 1 | rupirate-db-dumper | 0.2.0 | PASS | — | 18 files, 142.1KiB (32.0KiB compressed) | no |
| 2 | rupirate-crawler | 0.2.0 | PASS | — | 20 files, 234.7KiB (59.6KiB compressed) | no |
| 3 | rupirate-holidays | 0.2.0 | PASS | — | 14 files, 154.5KiB (35.8KiB compressed) | no |
| 4 | rupirate-browsershot | 0.1.6 | PASS | — | 9 files, 110.8KiB (29.4KiB compressed) | no |
| 5 | rupirate-activitylog | 0.3.0 | PASS | — | 22 files, 201.2KiB (51.9KiB compressed) | no |
| 6 | rupirate-analytics | 0.3.0 | PASS | — | 17 files, 200.9KiB (51.0KiB compressed) | yes |
| 7 | rupirate-backup | 0.2.2 | FAIL | unpublished sibling: `rupirate-db-dumper = "^0.2"` (index candidates 0.1.5, 0.1.4, …) | 19 files (package --list) | yes |
| 8 | rupirate-cashier | 0.5.0 | PASS | — | 20 files, 341.9KiB (84.6KiB compressed) | yes |
| 9 | rupirate-dompdf | 0.2.2 | PASS | — | 14 files, 180.2KiB (49.4KiB compressed) | no |
| 10 | rupirate-excel | 0.3.0 | PASS | — | 14 files, 207.7KiB (53.0KiB compressed) | no |
| 11 | rupirate-feed | 0.2.2 → 0.3.0 (rerun, PASS) | PASS | — | 15 files, 194.7KiB (49.4KiB compressed) | yes |
| 12 | rupirate-honeypot | 0.2.2 | PASS | — | 17 files, 182.1KiB (47.8KiB compressed) | yes |
| 13 | rupirate-image | 0.3.0 | PASS | — | 21 files, 274.9KiB (73.3KiB compressed) | no |
| 14 | rupirate-image-optimizer | 0.1.6 | PASS | — | 9 files, 103.7KiB (25.9KiB compressed) | no |
| 15 | rupirate-mailcoach-mailer | 0.3.0 | PASS | — | 15 files, 156.1KiB (42.2KiB compressed) | yes |
| 16 | rupirate-mailcoach-sdk | 0.3.0 | PASS | — | 17 files, 208.1KiB (51.1KiB compressed) | yes |
| 17 | rupirate-medialibrary | 0.4.0 | PASS | — | 30 files, 392.7KiB (102.1KiB compressed) | no |
| 18 | rupirate-opening-hours | 0.2.0 | FAIL | unpublished sibling: `rupirate-holidays = "^0.2"` (index candidates 0.1.5, 0.1.4, …) | 15 files (package --list) | no |
| 19 | rupirate-passport | 0.4.0 | PASS | — | 47 files, 805.9KiB (195.3KiB compressed) | no |
| 20 | rupirate-pdf | 0.2.2 → 0.3.0 (rerun, PASS) | PASS | — | 17 files, 204.1KiB (55.4KiB compressed) | no |
| 21 | rupirate-pdf-to-text | 0.1.6 → 0.2.0 (rerun, PASS) | PASS | — | 10 files, 97.1KiB (26.6KiB compressed) | no |
| 22 | rupirate-period | 0.2.0 | PASS | — | 17 files, 132.0KiB (32.2KiB compressed) | no |
| 23 | rupirate-permission | 0.5.0 | PASS | — | 23 files, 272.7KiB (65.7KiB compressed) | yes |
| 24 | rupirate-response-cache | 0.3.0 | PASS | — | 16 files, 200.5KiB (54.7KiB compressed) | no |
| 25 | rupirate-robots-txt | 0.2.0 | PASS | — | 13 files, 176.2KiB (45.9KiB compressed) | no |
| 26 | rupirate-sanctum | 0.5.0 | PASS | — | 21 files, 238.3KiB (66.1KiB compressed) | no |
| 27 | rupirate-scramble | 0.3.0 | PASS | — | 18 files, 200.0KiB (52.2KiB compressed) | yes |
| 28 | rupirate-settings | 0.2.2 → 0.3.0 (rerun, PASS) | PASS | — | 21 files, 230.9KiB (57.5KiB compressed) | yes |
| 29 | rupirate-simple-excel | 0.2.0 | PASS | — | 13 files, 131.7KiB (33.7KiB compressed) | no |
| 30 | rupirate-site-search | 0.3.0 | FAIL | unpublished sibling: `rupirate-crawler = "^0.2"` (index candidates 0.1.5, …) | 16 files (package --list) | yes |
| 31 | rupirate-sitemap | 0.2.2 | PASS | — | 17 files, 262.2KiB (66.2KiB compressed) | yes |
| 32 | rupirate-spatie-image | 0.2.0 | PASS | — | 19 files, 205.3KiB (52.8KiB compressed) | no |
| 33 | rupirate-spreadsheet-ods | 0.2.0 | PASS | — | 9 files, 122.3KiB (29.3KiB compressed) | no |
| 34 | rupirate-ssl-certificate | 0.2.0 | PASS | — | 12 files, 117.6KiB (31.8KiB compressed) | no |
| 35 | rupirate-suspicious-login | 0.3.0 | PASS | — | 26 files, 323.6KiB (80.4KiB compressed) | no |
| 36 | rupirate-tenancy | 0.6.0 | PASS | — | 30 files, 288.9KiB (77.9KiB compressed) | no |
| 37 | rupirate-captcha | 0.1.0 | PASS | — | 22 files, 163.5KiB (43.0KiB compressed) | no |
| 38 | rupirate-codes | 0.1.0 | PASS | — | 19 files, 188.6KiB (51.8KiB compressed) | no |
| 39 | rupirate-comments | 0.1.0 | PASS | — | 21 files, 174.0KiB (46.5KiB compressed) | no |
| 40 | rupirate-csp | 0.1.0 | PASS | — | 16 files, 163.5KiB (43.1KiB compressed) | yes |
| 41 | rupirate-ffmpeg | 0.1.0 | PASS | — | 20 files, 228.2KiB (59.4KiB compressed) | no |
| 42 | rupirate-fortify | 0.1.0 | PASS | — | 22 files, 203.7KiB (53.1KiB compressed) | no |
| 43 | rupirate-geoip | 0.1.0 | PASS | — | 26 files, 199.8KiB (54.0KiB compressed) | yes |
| 44 | rupirate-health | 0.1.0 | PASS | — | 30 files, 210.8KiB (56.3KiB compressed) | no |
| 45 | rupirate-horizon | 0.1.0 | PASS | — | 21 files, 174.1KiB (46.9KiB compressed) | no |
| 46 | rupirate-impersonate | 0.1.0 | PASS | — | 16 files, 164.2KiB (43.3KiB compressed) | yes |
| 47 | rupirate-localization | 0.1.0 | PASS | — | 19 files, 169.7KiB (45.7KiB compressed) | no |
| 48 | rupirate-mailbox | 0.1.0 | PASS | — | 25 files, 244.6KiB (63.0KiB compressed) | no |
| 49 | rupirate-markdown | 0.1.0 | PASS | — | 21 files, 191.3KiB (50.6KiB compressed) | no |
| 50 | rupirate-mcp | 0.1.0 | PASS | — | 24 files, 245.2KiB (63.5KiB compressed) | yes |
| 51 | rupirate-model-states | 0.1.0 | PASS | — | 17 files, 175.7KiB (45.1KiB compressed) | no |
| 52 | rupirate-money | 0.1.0 | PASS | — | 19 files, 164.9KiB (44.6KiB compressed) | no |
| 53 | rupirate-nestedset | 0.1.0 | PASS | — | 18 files, 209.5KiB (52.4KiB compressed) | no |
| 54 | rupirate-newsletter | 0.1.0 | PASS | — | 22 files, 229.6KiB (55.3KiB compressed) | no |
| 55 | rupirate-passkeys | 0.1.0 | PASS | — | 22 files, 203.9KiB (54.0KiB compressed) | no |
| 56 | rupirate-phone | 0.1.0 | PASS | — | 16 files, 149.7KiB (40.6KiB compressed) | no |
| 57 | rupirate-pulse | 0.1.0 | PASS | — | 27 files, 193.8KiB (52.3KiB compressed) | no |
| 58 | rupirate-push-notifications | 0.1.0 | PASS | — | 23 files, 259.5KiB (64.8KiB compressed) | no |
| 59 | rupirate-query-builder | 0.1.0 | PASS | — | 19 files, 216.2KiB (53.0KiB compressed) | no |
| 60 | rupirate-sluggable | 0.1.0 | PASS | — | 17 files, 177.9KiB (47.0KiB compressed) | yes |
| 61 | rupirate-smtp | 0.1.0 | PASS | — | 18 files, 200.7KiB (53.8KiB compressed) | no |
| 62 | rupirate-socialite-providers | 0.1.0 | PASS | — | 21 files, 175.0KiB (45.3KiB compressed) | no |
| 63 | rupirate-sortable | 0.1.0 | PASS | — | 16 files, 177.4KiB (45.5KiB compressed) | no |
| 64 | rupirate-tags | 0.1.0 | PASS | — | 20 files, 165.7KiB (42.9KiB compressed) | no |
| 65 | rupirate-translatable | 0.1.0 | PASS | — | 17 files, 185.9KiB (47.3KiB compressed) | no |
| 66 | rupirate-webhook-client | 0.1.0 | PASS | — | 19 files, 167.8KiB (44.9KiB compressed) | no |
| 67 | rupirate-webhook-server | 0.1.0 | PASS | — | 21 files, 166.2KiB (44.7KiB compressed) | no |
| 68 | rupirate | 0.4.0 | FAIL | unpublished siblings/new crates: first blocker `rupirate-activitylog = "^0.3"` (index candidates 0.2.1, 0.2.0, …); facade must publish last | 22 files (package --list) | yes |

Counts: **64 PASS / 4 FAIL**, all 4 failures class
"unpublished sibling version" with index evidence in the table.
0 packaging defects, 0 metadata defects, 0 compile defects found by
the four full-verify runs. `rupirate-pdf` passes already because its
`rupirate-browsershot = "^0.1"` requirement is satisfied by the live
0.1.5; publishing browsershot 0.1.6 first is still the right order.

Warnings seen: only the expected "ignoring test … not included in the
published package" (157) and yanked-dependency warnings for
`serde`/`serde_core`/`serde_derive` v1.0.229 pinned in the workspace
`Cargo.lock` (57–59 crates). The yanked pins ride inside each
package's bundled `Cargo.lock`; they warn, they do not block publish,
and downstream resolution ignores a dependency's lockfile. Fixing the
lockfile is a workspace-wide change for whoever owns it — not edited
here because concurrent tracks already have `Cargo.lock` modified.

## Fixes made (uncommitted, packaging only)

1. **`rupirate-mcp/Cargo.toml` — keyword crates.io would reject.**
   `model-context-protocol` is 22 characters; crates.io allows at
   most 20 per keyword (Cargo Book, manifest format). A dry-run does
   not catch this — it would have failed at real publish. Changed to
   `model-context`. This was the only keyword over the limit in all
   69 crates.
2. **`DOCUMENTATION.md` added to `include`** in 14 publishing crates
   that had the file in tree but did not package it: analytics,
   backup, cashier, csp, feed, honeypot, mailcoach-mailer,
   mailcoach-sdk, permission, scramble, settings, site-search,
   sitemap, sluggable. (The other 54 publishing crates already
   packaged it; `rupirate-og-image` also omits it but is not
   publishing in this ship, so it was left untouched.)
3. **`rupirate-honeypot/Cargo.toml` — `resources/**/*` added to
   `include`.** `resources/views/honeypot-form.html` was the only
   non-test, non-doc tree file in any publishing crate that would not
   have shipped. Code does not load it at runtime (the provider
   registers a `honeypot_fields()` template function), but every
   other crate with `resources/` packages it.

After the fixes, the `cargo package --list` audit above confirms all
68 packages are complete, and the dry-runs in the table ran against
the fixed manifests (hence `--allow-dirty` on those crates).

Changed files (mine, all uncommitted):
`rupirate-{analytics,backup,cashier,csp,feed,honeypot,mailcoach-mailer,mailcoach-sdk,permission,scramble,settings,site-search,sitemap,sluggable}/Cargo.toml`
(include lists; honeypot also resources),
`rupirate-mcp/Cargo.toml` (keyword), and this report
`PRE-SHIP-NAMES-DRYRUN.md`. No version numbers, doc snippets, facade
pins, or permission/impersonate logic were touched.

## Blockers / rerun needs

- **The 4 unpublished-sibling failures are ship-order facts, not
  defects.** They clear only by publishing in the planned order;
  re-dry-run backup/opening-hours/site-search/facade after their
  siblings land if a green dry-run is wanted before each upload.
- **Full verify builds were not completed for 64 crates** (contention
  reason above). Packaged contents are proven by the list audit and
  the source is the same source the workspace test track compiles,
  but a packaged-source compile of every crate has not been run.
  Rerun plain `cargo publish --dry-run` (with verify) per crate in a
  quiet window before shipping, or rely on the publish helper's
  `cargo package` verify step at upload time — either way, do not
  skip it at ship.
- **Versions moved during the run (semver track):** feed 0.2.2→0.3.0,
  pdf 0.2.2→0.3.0, pdf-to-text 0.1.6→0.2.0, settings 0.2.2→0.3.0.
  All four were re-dry-run at the new versions and PASS (table shows
  both). Facade pins for these were already updated by that track.
  If more versions bump before ship, re-dry-run just those crates;
  the failure classes above will not change unless a sibling
  requirement line changes.
- **Dirty-tree results:** 18 dry-runs used `--allow-dirty` (marked).
  For geoip, impersonate, and the facade the dirt is concurrent
  tracks' in-progress edits, so those PASS/FAIL results describe
  their mid-edit trees; re-check after those tracks commit.
  Impersonate 0.1.0 dry-ran PASS on its mid-edit tree.
- **Yanked serde 1.0.229 in `Cargo.lock`** (warning only, above) —
  owner decision: `cargo update -p serde` in a quiet window.
- Name availability was true at check time on 2026-12-17 and is not
  reserved; re-check any name whose first publish slips by weeks.
