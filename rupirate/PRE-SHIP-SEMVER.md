# Pre-ship semver honesty pass (checklist item 3)

Date: 2026-12-17. Nothing was published or pushed. All edits are
uncommitted in the working tree.

## Method

- Live versions: read from crates.io through the connector helper
  (`check.py`, `default_version`) for all 37 existing crates, the
  facade, and socialite. Every live version matched the
  `PROGRAM-FINAL-REPORT.md` table exactly.
- Baseline source: git commit `655b61e` (the tree immediately before
  Phase A). Its Cargo.toml versions equal the published versions for
  all 37 existing crates and the facade, so it is the published-source
  baseline. It is not a downloaded `.crate` file; crates.io downloads
  are blocked on this VM and the connector only reads metadata. If
  the published `.crate` contents ever differed from that tree, the
  tool verdicts would need a re-run against the real artifacts.
- Tool: `cargo-semver-checks` 0.52.0, installed locally
  (`cargo install cargo-semver-checks --locked`). Run per crate as
  `cargo semver-checks check-release --release-type patch
  --baseline-root <baseline crate> --manifest-path <current crate>`.
  `--release-type patch` is deliberate: for 0.x crates the tool
  otherwise treats a minor bump as a major change and runs 0 checks.
  Forcing patch makes it enumerate every breaking change, which is
  the evidence below. Default feature heuristic (all features except
  unstable/nightly/bench/no_std) was used.
- First batch ran offline; crawler, robots-txt, site-search and
  og-image failed offline resolution (missing cached
  `system-configuration`, yanked `owned_ttf_parser`) and were re-run
  online, where all four completed. No crate is left tool-blocked
  except the facade (below) and socialite (no baseline source).
- Manual analysis on top of the tool: dependency-requirement diffs
  (Cargo.toml baseline vs current for every crate), public-API
  exposure checks for the two named suspects, changelog breaking
  notes, and a scratch-crate resolution proof.
- Mid-pass decisions incorporated: ship target moved to Laravel Rust
  0.4 (framework pin 0.3 -> 0.4 in framework-pinning crates), and
  socialite was removed from the facade and then put back as a local
  rebuild at 0.3.0 (69 wired packages, 69 local crates + facade =
  70 workspace members, 69 publishes). The laravel-rust pin lines and
  the socialite crate/facade wiring belong to other tracks; this pass
  owns only rupirate version numbers and version mentions.

## Headline findings

Eight prepared patch bumps were hiding breaking changes and were
raised to minor bumps by this pass:

| Crate | Was prepared | Now | Why |
|---|---|---|---|
| rupirate-backup | 0.2.2 | **0.3.0** | Tool major failure: `normalize_path`/`destination_display` now `#[doc(hidden)]`; `zip_entry_*` deprecated; db-dumper requirement 0.1 -> 0.2 |
| rupirate-dompdf | 0.2.2 | **0.3.0** | API-compatible per tool, but laravel-rust requirement 0.3 -> 0.4 (framework 0.3 apps cannot take it) |
| rupirate-feed | 0.2.2 | **0.3.0** | Tool major: `FeedError` gained 5 variants on an exhaustive enum; `escape` function removed from public API |
| rupirate-honeypot | 0.2.2 | **0.3.0** | API-compatible per tool, but laravel-rust 0.3 -> 0.4 |
| rupirate-pdf | 0.2.2 | **0.3.0** | Tool major: `PdfConfig` gained `max_html_bytes` field (exhaustively constructible struct) |
| rupirate-pdf-to-text | 0.1.6 | **0.2.0** | Tool major: `PdfToTextError` gained `LimitExceeded` variant |
| rupirate-settings | 0.2.2 | **0.3.0** | Tool major x4: `SettingsConfig` fields added, `SettingsError` variant added, `encrypted` helpers removed, auto-trait impl removed |
| rupirate-sitemap | 0.2.2 | **0.3.0** | API-compatible per tool, but laravel-rust 0.3 -> 0.4 |

Only two prepared patch bumps survive as patches, both
tool-verified compatible and neither pins laravel-rust:
`rupirate-browsershot` 0.1.6 and `rupirate-image-optimizer` 0.1.6.

Every other existing crate already had a minor bump prepared, which
is the breaking slot for 0.x caret requirements, so no other version
needed raising. `rupirate-og-image` is unchanged at its live 0.2.1
(tool: no semver update required; no publish needed — but see the
yanked-dependency note below).

After this pass, 34 of the 37 existing crates ship as minor bumps
(the breaking slot for 0.x), 2 as patches (browsershot,
image-optimizer), and og-image does not publish. The program
report's "15 breaking minors" understated it: eight more existing
crates are minor bumps than that table showed, five of them
(backup, feed, pdf, pdf-to-text, settings) because the tool found
API breakage the patch bump hid, three (dompdf, honeypot, sitemap)
because of the framework 0.4 pin. Socialite 0.3.0 and the facade
0.4.0 are also breaking minors. Publish count is 69 with socialite
back in; this pass changed no publish count on its own.

## The two named suspects

### rupirate-dompdf / printpdf 0.8 -> 0.13

- printpdf types do **not** appear in dompdf's public API. The only
  use is a private `use printpdf::{...}` in `src/dompdf.rs`; no
  re-export, no public field, no public signature mentions a printpdf
  type, and errors surface as `laravel::Result`. Public types are
  `Dompdf`, `Document`, `DocumentMetadata`, `DompdfConfig`,
  `PaperSize`, `Orientation`, `DompdfServiceProvider`.
- Tool verdict: **no semver update required** (patch-compatible API).
- Resolution proof: a scratch crate depending on the local dompdf
  plus `printpdf = "0.8"` resolves offline with printpdf 0.8.2 and
  0.13.2 coexisting in one lockfile. A downstream printpdf 0.8 user
  is not forced to upgrade.
- Behavior does change: `set_font_embedding`/`DOMPDF_FONT_EMBEDDING`
  are now accepted-but-ignored, `set_pdf_a` writes real PDF/A-3
  identification, metadata is UTF-16BE. That is documented in the
  changelog and is the security upgrade (RUSTSEC-2026-0187) doing its
  job; on its own it would have stayed a patch.
- It was still raised to **0.3.0**, solely because the laravel-rust
  requirement moved 0.3 -> 0.4 and framework types (`laravel::Result`,
  `Response`, config `Section`) are in the public API.

### rupirate-backup / rupirate-db-dumper 0.1 -> 0.2

- db-dumper types do **not** appear in backup's public API. The only
  use is a private `use rupirate_db_dumper::{Dumper, ...}` in
  `src/database.rs`; `DatabaseDump` and `dump_database` are backup's
  own types.
- Resolution proof: the same scratch crate with
  `rupirate-db-dumper = "0.1"` resolves offline with db-dumper 0.1.5
  and 0.2.0 coexisting. Downstream resolution does not break, and
  because the types are not exposed, the two copies cannot collide
  in backup's API.
- The bump to **0.3.0** rests on the tool verdict instead:
  `function_now_doc_hidden` (major) for `normalize_path` and
  `destination_display`, which were public functions in pub modules
  in 0.2.1 and are now `#[doc(hidden)]` (still callable by path, no
  longer public API), plus `function_marked_deprecated` (minor) for
  the three `zip_entry_*` free functions. A patch that hides public
  functions and deprecates others while also moving a sibling
  requirement to a breaking line is not a patch.

## Per-crate table

Method key: **tool** = cargo-semver-checks with `--release-type
patch` against the `655b61e` baseline; verdicts quote its summary.
"Breaking (covered)" means the tool found breaking changes and the
prepared minor bump is the correct slot. "Minor-only" means the tool
found only deprecation-level (minor) failures; the minor bump is
still correct because of the framework 0.4 pin and/or documented
behavior changes.

| Crate | Published | Prepared before | Prepared after | Method | Verdict | Evidence / changes made |
|---|---|---|---|---|---|---|
| rupirate-activitylog | 0.2.1 | 0.3.0 | 0.3.0 | tool | minor-only, covered | `type_method_marked_deprecated` only; concept-class split + framework pin justify minor |
| rupirate-analytics | 0.2.1 | 0.3.0 | 0.3.0 | tool | breaking, covered | `function_missing` |
| rupirate-backup | 0.2.1 | 0.2.2 | **0.3.0** | tool + manual | **breaking, was hidden in patch** | `function_now_doc_hidden` (major) + `function_marked_deprecated`; db-dumper req 0.1->0.2 (private, resolution proven). Version, changelog, docs, facade pin/registry, root README updated |
| rupirate-browsershot | 0.1.5 | 0.1.6 | 0.1.6 | tool | compatible patch | No semver update required; no laravel-rust pin; changelog: no API changes |
| rupirate-cashier | 0.4.1 | 0.5.0 | 0.5.0 | tool | breaking, covered | `constructible_struct_adds_field`, `method_parameter_count_changed`, deprecated |
| rupirate-crawler | 0.1.5 | 0.2.0 | 0.2.0 | tool (online re-run) | breaking, covered | `enum_marked_non_exhaustive` |
| rupirate-db-dumper | 0.1.5 | 0.2.0 | 0.2.0 | tool | breaking, covered | `enum_marked_non_exhaustive`, `enum_variant_added`, deprecated |
| rupirate-dompdf | 0.2.1 | 0.2.2 | **0.3.0** | tool + manual | API compatible; **breaking via framework pin** | Tool: no update required; printpdf private (see above); laravel-rust 0.3->0.4. Version/docs/facade/root updated |
| rupirate-excel | 0.2.1 | 0.3.0 | 0.3.0 | tool | breaking, covered | `constructible_struct_adds_field`, `enum_variant_added`; calamine 0.38->0.40 private |
| rupirate-feed | 0.2.1 | 0.2.2 | **0.3.0** | tool | **breaking, was hidden in patch** | `enum_variant_added` (5 variants), `function_missing` (`escape`). Version/docs/facade/root updated |
| rupirate-holidays | 0.1.5 | 0.2.0 | 0.2.0 | tool | breaking, covered | `enum_marked_non_exhaustive` |
| rupirate-honeypot | 0.2.1 | 0.2.2 | **0.3.0** | tool + manual | API compatible; **breaking via framework pin** | Tool: no update required (new panics only on invalid scope/secret); laravel-rust 0.3->0.4. Version/docs/facade/root updated |
| rupirate-image | 0.2.1 | 0.3.0 | 0.3.0 | tool | breaking, covered | `enum_variant_added`, discriminant changed, deprecated |
| rupirate-image-optimizer | 0.1.5 | 0.1.6 | 0.1.6 | tool | compatible patch | No semver update required; no laravel-rust pin; docs/tests only |
| rupirate-mailcoach-mailer | 0.2.1 | 0.3.0 | 0.3.0 | tool | minor-only, covered | `function_marked_deprecated` only; framework pin justifies minor |
| rupirate-mailcoach-sdk | 0.2.1 | 0.3.0 | 0.3.0 | tool | breaking, covered | `enum_tuple_variant_changed_kind` |
| rupirate-medialibrary | 0.3.1 | 0.4.0 | 0.4.0 | tool | minor-only, covered | `type_method_marked_deprecated` only; framework pin justifies minor |
| rupirate-og-image | 0.2.1 | 0.2.1 | 0.2.1 | tool (online re-run) | unchanged, compatible | No semver update required; tree identical to baseline; no publish. Yanked-dep note below |
| rupirate-opening-hours | 0.1.5 | 0.2.0 | 0.2.0 | tool | breaking, covered | `enum_marked_non_exhaustive`; holidays req 0.1->0.2 |
| rupirate-passport | 0.3.1 | 0.4.0 | 0.4.0 | tool | breaking, covered | `constructible_struct_adds_field`, deprecated; rsa 0.9->0.10 optional/private |
| rupirate-pdf | 0.2.1 | 0.2.2 | **0.3.0** | tool | **breaking, was hidden in patch** | `constructible_struct_adds_field` (`PdfConfig::max_html_bytes`). Version/docs/facade/root updated |
| rupirate-pdf-to-text | 0.1.5 | 0.1.6 | **0.2.0** | tool | **breaking, was hidden in patch** | `enum_variant_added` (`LimitExceeded`). Version/docs/facade/root updated |
| rupirate-period | 0.1.5 | 0.2.0 | 0.2.0 | tool | breaking, covered | `enum_marked_non_exhaustive`, `enum_variant_added` |
| rupirate-permission | 0.4.1 | 0.5.0 | 0.5.0 | tool | breaking, covered | `struct_missing`, `function_parameter_count_changed`, deprecated |
| rupirate-response-cache | 0.2.1 | 0.3.0 | 0.3.0 | tool | breaking, covered | `constructible_struct_adds_field` |
| rupirate-robots-txt | 0.1.5 | 0.2.0 | 0.2.0 | tool (online re-run) | minor-only, covered | `type_method_marked_deprecated` only; framework pin justifies minor |
| rupirate-sanctum | 0.4.1 | 0.5.0 | 0.5.0 | tool + manual | API compatible; behavior breaking, covered | Tool: no update required; CSRF failure 419 -> 403 + header is a documented behavior break; minor correct |
| rupirate-scramble | 0.2.1 | 0.3.0 | 0.3.0 | tool | breaking, covered | `constructible_struct_adds_field` |
| rupirate-settings | 0.2.1 | 0.2.2 | **0.3.0** | tool | **breaking, was hidden in patch** | 4 major: struct fields, enum variant, `function_missing`, `auto_trait_impl_removed`. Version/docs/facade/root updated |
| rupirate-simple-excel | 0.1.5 | 0.2.0 | 0.2.0 | tool | breaking, covered | `constructible_struct_adds_field`, `enum_variant_added`; calamine private |
| rupirate-site-search | 0.2.1 | 0.3.0 | 0.3.0 | tool (online re-run) | minor-only, covered | `type_method_marked_deprecated` only; crawler req 0.1->0.2 + framework pin justify minor |
| rupirate-sitemap | 0.2.1 | 0.2.2 | **0.3.0** | tool + manual | API compatible; **breaking via framework pin** | Tool: no update required; laravel-rust 0.3->0.4. Version/docs/facade/root updated |
| rupirate-spatie-image | 0.1.5 | 0.2.0 | 0.2.0 | tool | breaking, covered | `enum_marked_non_exhaustive`, `enum_variant_added` |
| rupirate-spreadsheet-ods | 0.1.6 | 0.2.0 | 0.2.0 | tool | breaking, covered | `constructible_struct_adds_field` |
| rupirate-ssl-certificate | 0.1.5 | 0.2.0 | 0.2.0 | tool | breaking, covered | `enum_variant_added` |
| rupirate-suspicious-login | 0.2.1 | 0.3.0 | 0.3.0 | tool | breaking, covered | `constructible_struct_adds_field` |
| rupirate-tenancy | 0.5.1 | 0.6.0 | 0.6.0 | tool | minor-only, covered | `type_method_marked_deprecated` only; concept split + framework pin justify minor |
| rupirate-socialite | 0.2.2 | 0.2.2 (frozen) | 0.3.0 (rebuild track) | manual, no baseline source | breaking, covered | Local rebuild on laravel-rust 0.4 after being frozen on the 0.1 line; minor is the correct slot. Not edited by this pass |
| rupirate (facade) | 0.3.1 | 0.4.0 | 0.4.0 | manual (tool-blocked, see below) | breaking, covered | Re-pins every module to its new line (incl. framework-0.4 crates), adds 31 modules + `cargo rupirate` CLI + registry; socialite back in as local 0.3.0. Minor is the correct slot |

## Facade tool status

`cargo semver-checks` on the facade itself did not complete in the
offline batch: all-features resolution pulls `rupirate-og-image`,
whose transitive `owned_ttf_parser 0.25.1` is yanked, so offline
`cargo update` fails before any check runs. An online re-run was
started but did not complete (all-features rustdoc build of 69
modules, interrupted by a VM restart). The facade
verdict above is manual: re-pinning re-exported modules to
semver-incompatible lines is breaking for feature users, and 0.4.0
is the correct slot regardless of what the tool enumerates. No tool
verdict is claimed for the facade.

## Docs-snippet sweep (version mentions)

- All 68 local crates' README.md and DOCUMENTATION.md facade install
  snippets said `rupirate = { version = "0.3", ... }`; updated to
  `"0.4"` in 136 files. This includes the flagged
  socialite-providers snippet.
- Hyphenated facade features in snippets fixed to the underscore
  canonical names: `model-states` -> `model_states`,
  `push-notifications` -> `push_notifications`,
  `socialite-providers` -> `socialite_providers`, and the forwarding
  examples `cashier-paddle`/`settings-redis`/`tenancy-redis` ->
  `cashier_paddle`/`settings_redis`/`tenancy_redis` (hyphenated
  spellings still work as legacy aliases).
- Direct-install snippets checked against every crate's Cargo.toml
  version: all match, except a few req-style snippets (`"0.2"`,
  `"0.1"`) that name the caret line rather than the exact version
  (crawler, db-dumper, geoip, holidays, opening-hours, passkeys,
  period) — left as-is, they resolve to the prepared release.
  One stale exact snippet fixed: passport verify-only example
  `0.3` -> `0.4.0` in its DOCUMENTATION.md.
- Facade registry (`src/registry.rs`, 69 rows), facade Cargo.toml
  pins, facade DOCUMENTATION.md module table, and root
  `~/workspace/README.md` rows were verified programmatically
  against every crate's Cargo.toml version after the bumps: no
  mismatches. Eighteen packages are now on 0.3.0 (including
  socialite); facade README/DOCUMENTATION/CHANGELOG counts updated
  accordingly (the socialite track landed the final count).

## Caveats and unresolved items

- Baseline is the `655b61e` git tree, not downloaded `.crate`
  artifacts (see Method). Tool verdicts are only as good as that
  equivalence.
- The tool checks API shape, not behavior. Behavior breaks that keep
  signatures (sanctum 419->403, honeypot panics on invalid config,
  dompdf font-embedding no-op, backup hardening refusals) were
  judged manually from changelogs; all sit in minor bumps now except
  browsershot/image-optimizer, which have no behavior change.
- `rupirate-og-image` 0.2.1 is unchanged and needs no publish, but
  its transitive `owned_ttf_parser 0.25.1` is yanked: fresh offline
  resolution of og-image (and of the facade with `og_image` enabled)
  fails, while online resolution and the workspace lockfile work.
  Whether og-image needs a dependency-refresh release for fresh
  downstream installs is a ship decision this pass did not take,
  because og-image was scoped as unchanged.
- Framework-pin verdicts for dompdf/honeypot/sitemap assume the move
  track's laravel-rust 0.4 pins land as observed in the tree
  (`version = "0.4"` already present in all three). Browsershot and
  image-optimizer have no laravel-rust dependency and stay patches.
- `PROGRAM-FINAL-REPORT.md` still carries the pre-pass version table
  (backup/dompdf/feed/honeypot/pdf/settings/sitemap 0.2.2,
  pdf-to-text 0.1.6, socialite frozen). It is a historical record;
  this file supersedes its version table.
- Cargo.lock in the working tree is modified by several tracks
  (including these version bumps); it will need a refresh before
  ship so the locked versions match the new Cargo.toml versions.

## Changed files (this pass)

Version bumps (backup, dompdf, feed, honeypot, pdf, settings,
sitemap -> 0.3.0; pdf-to-text -> 0.2.0), each in:
`rupirate-<crate>/Cargo.toml`, `CHANGELOG.md` (heading renamed +
breaking note added), `README.md`, `DOCUMENTATION.md`.

Facade/root version mentions: `rupirate/Cargo.toml` (pins for the
eight bumped crates), `rupirate/src/registry.rs`,
`rupirate/DOCUMENTATION.md`, `rupirate/README.md`,
`rupirate/CHANGELOG.md`, `~/workspace/README.md`.

Facade snippet sweep: `README.md` + `DOCUMENTATION.md` in all 68
local crates (facade version 0.3 -> 0.4; hyphenated features in
model-states, push-notifications, socialite-providers, cashier,
settings, tenancy docs). Plus `rupirate-passport/DOCUMENTATION.md`
verify-only snippet. Plus this report.

Other tracks' uncommitted changes are interleaved in the same tree
(framework pins, socialite rebuild, include lists, deny.toml, etc.);
the list above is only this pass's edits. Nothing committed,
published, or pushed.
