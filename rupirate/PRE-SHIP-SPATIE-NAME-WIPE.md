# Pre-ship spatie name-branding wipe — PARTIAL, ON HOLD

Date: 2026-12-17. **Nothing published, pushed, or yanked. All edits
uncommitted.**

## HOLD state (read first)

The user's hold (naming/overlap audit Phase 1 read-only before publish;
merging spatie-image into image is on the table instead of renaming)
arrived **after** the rename edits below were already made. Per the hold
instruction they were **not reverted** and no held crate has been touched
since. A `cargo test -p rupirate-image-manipulation` verification run was
in progress when the hold landed; it was killed before completion, so
**no test/check/clippy/fmt verification of the rename exists yet**.

Exact state of the held crates right now:

- Directory `rupirate-spatie-image/` no longer exists; it is
  `rupirate-image-manipulation/` (crate `rupirate-image-manipulation`
  0.2.0, lib `rupirate_image_manipulation`). Inside it, Cargo.toml
  name/description/lib name, README.md and DOCUMENTATION.md (title,
  feature, crate name, paths, absolute GitHub links, one-line tagline),
  `src/lib.rs` (tagline, doctest import, temp prefix), `src/encode.rs`
  (temp prefix), `tests/manipulate.rs` (imports, temp prefix), and
  CHANGELOG.md (rename note under 0.2.0, footer name) were mechanically
  updated. Attribution prose ("inspired by Spatie `spatie/image` v3",
  "upstream Spatie's …") was left untouched everywhere.
- `rupirate-image` cross-references updated to the new sibling name in
  README.md, DOCUMENTATION.md, and `src/lib.rs` (including "The Spatie
  sibling" → "The image-manipulation sibling"). Its historical
  CHANGELOG entries still say `rupirate-spatie-image`.
- Facade wiring already switched: workspace member, facade dep
  (`rupirate-image-manipulation = { version = "0.2", … }`), feature
  `image_manipulation`, module `rupirate::image_manipulation`, registry
  row, DOCUMENTATION.md table row, facade CHANGELOG rename bullet, root
  `~/workspace/README.md` table row, and the `rupirate/README.md`
  bullet. Rows were moved to alphabetical position (after `image`,
  before `image-optimizer`).
- One held-group description outside the image pair was also already
  rewritten before the hold: `rupirate-pdf` (dompdf/pdf/browsershot
  group). No other held-group crate was touched: socialite,
  socialite-providers, excel, simple-excel, spreadsheet-ods, dompdf,
  and browsershot Cargo.toml files are unchanged by this track (none of
  them had a spatie description anyway).

If the audit decides merge-into-image, the rename above is the thing to
unwind; if it decides rename, verification (renamed-crate tests, facade
`cargo check --all-features`, facade CLI tests, clippy/fmt) still has
to run. Either way the description scrub outside the held groups below
stands on its own.

## Chosen name and concept distinction (pre-hold work)

- `rupirate-spatie-image` → **`rupirate-image-manipulation`**
  (feature/module `image_manipulation`, lib `rupirate_image_manipulation`).
- Concept distinction, from reading both crates: the renamed crate is
  the **framework-free** one — load an image, chain transformations,
  save it; no service provider, no config, no `laravel-rust`
  dependency. `rupirate-image` is the **framework-integrated** sibling:
  Intervention-shaped read/chain/encode API plus `ImageManager`,
  `ImageConfig`, and `ImageServiceProvider` for Laravel Rust apps.
  "image-manipulation" names what the framework-free crate does
  directly and distinguishes it from the integrated `rupirate-image`.
- Availability proof: `check.py rupirate-image-manipulation` →
  HTTP 404, "crate `rupirate-image-manipulation` does not exist"
  (2026-12-17, via the crates-io connector helper). Free, not reserved.
  Old name confirmed live: `rupirate-spatie-image` HTTP 200,
  default/max version 0.1.5, 6 versions — it stays frozen there,
  not yanked.
- Prepared version: **0.2.0 carried over**, not a fresh 0.1.0. The
  0.2.0 changes break the published 0.1.x API (semver pass flagged
  breaking enum changes); restarting at 0.1.0 under the new name would
  present breaking code as the same minor line users already have.
  First publish under the new name would be 0.2.0; facade pin stays
  `version = "0.2"`. Changelog records the rename and the frozen old
  name.

## Description scrub (done, outside held groups)

29 Cargo.toml descriptions contained spatie branding; all 29 rewritten
as direct descriptions of what the package does, no spatie name.
27 are outside the held groups and final; 2 are inside held groups and
were edited before the hold landed (renamed crate, pdf) — see HOLD
state above.

Rewritten (27 outside held groups): activitylog, analytics, backup,
comments, csp, feed, health, honeypot, mailcoach-mailer, mailcoach-sdk,
markdown, medialibrary, model-states, og-image, permission,
query-builder, response-cache, settings, site-search, sitemap,
sluggable, sortable, suspicious-login, tags, translatable,
webhook-client, webhook-server.

Pattern: the direct description was already present in each; the
"A port of spatie/laravel-X" / "Spatie X style" / "Inspired by …" tail
was dropped (settings' parenthetical and og-image's ", Spatie OG Image
style" likewise). No other wording changed.

Held-group, pre-hold: `rupirate-image-manipulation` description is now
"Framework-free fluent image manipulation: load an image, chain
transformations, and save it."; `rupirate-pdf` is now "PDF generation
for Laravel Rust: render HTML, a view, or a URL to PDF via headless
Chrome." (also dropped "Browsershot-style").

Facade description had no spatie. No crate has a spatie keyword; no
crate sets categories. The one spatie mention in a Cargo.toml comment
(renamed crate's base64 comment) was removed, so the grep below is
zero across names, descriptions, keywords, and comments.

README.md / DOCUMENTATION.md attribution mentions were not scrubbed,
per the user ("if using in readme then no worries"), beyond the
mechanical rename updates listed in the HOLD state.

## Verification (partial, hold-limited)

- `rg -ni spatie -g 'Cargo.toml' .` in `~/workspace/rupirate` →
  **zero hits** (all crate names, descriptions, keywords, comments).
- `rg -n 'spatie_image|spatie-image' -g '*.rs' -g '*.toml' .` →
  zero hits in living code/manifests.
- laravel-rust in tree at this point: **0.4** (every pin read
  `version = "0.4"`, including `rupirate-image`).
- NOT run (hold): renamed-crate tests (killed mid-run), facade
  `cargo check --all-features`, facade CLI tests, clippy, fmt.
  `Cargo.lock` may have been partially updated by the killed test run.

## Counts impact (if rename stands)

- Publishes unchanged in total: 68 (facade last).
- New-name throttle count: **31 → 32** (image-manipulation joins the
  new names; bumped-existing drops 36 → 35). Publish it in the
  small-groups new-name stage, not with existing crates.
- Description rewrites ride the already-prepared version bumps; no
  extra publishes. No version numbers changed by this track except
  none at all — the renamed crate kept its prepared 0.2.0.

## Leftovers

- Historical mentions deliberately untouched: root reports/logs
  (QA-REPORT, PRE-SHIP-*, PROGRAM-FINAL-REPORT, etc.),
  `rupirate-image/CHANGELOG.md` old entries, renamed crate's
  pre-0.2.0 changelog entries, facade CHANGELOG rename bullet (names
  the old module on purpose).
- `rupirate/README.md` and root README still carry spatie attribution
  in prose for other packages — allowed per user, untouched except
  the renamed bullet/row.
- Verification suite above, pending the audit decision.
- If merge-into-image wins: unwind list is the HOLD-state section;
  description scrub outside held groups does not need unwinding.

## Changed files (summary, uncommitted)

- Renamed dir `rupirate-spatie-image/` → `rupirate-image-manipulation/`
  (Cargo.toml, README.md, DOCUMENTATION.md, CHANGELOG.md, src/lib.rs,
  src/encode.rs, tests/manipulate.rs edited inside).
- Workspace `Cargo.toml`; facade `rupirate/Cargo.toml`,
  `rupirate/src/lib.rs`, `rupirate/src/registry.rs`,
  `rupirate/DOCUMENTATION.md`, `rupirate/CHANGELOG.md`.
- `rupirate-image/{README.md,DOCUMENTATION.md,src/lib.rs}`.
- `~/workspace/README.md`, `~/workspace/rupirate/README.md`.
- Description line only in 28 other crates' Cargo.toml (27 outside
  held groups + rupirate-pdf).
- This report.
