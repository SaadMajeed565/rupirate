# Phase 6 — Naming, License, Originality — working notes

QA worker, 2026-12-02 evening. I am NOT a lawyer; everything below is a
flag/recommendation for legal review, not legal advice.
Real workspace NEVER renamed; rename verified only in
`~/workspace/rupirate-rename-scratch/` (prefix `laroxide`).
Nothing published to crates.io or GitHub.

## 0. Inputs read
- `~/workspace/rupirate/EVALUATION-REPORT.md` (§2.4 brand unresolved, §6 gaps)
- `~/workspace/rupirate/BUILD-LOG.md` (54 packages + rupirate-inspire template)
- Workspace `Cargo.toml`: 55 members, `[workspace.package] license = "MIT"`,
  version 0.1.0, edition 2021. Git baseline 6321556.
- 55 crate dirs confirmed by `ls -d rupirate-*/`.

## 1. Trademark / name collisions

### 1.1 Policy pages read (full text via browser.open / search)
- Laravel Trademark Policy — https://laravel.com/legal/trademark
  (index at https://laravel.com/legal lists it "Last updated Nov 2024";
  fetched 2026-12-03 00:16 UTC). Key lines, quoted:
  - "Laravel owns trademarks containing in whole or part the word 'Laravel'."
  - "Any verbal mark starting with the letters 'Laravel' is sufficiently
    similar to one or more of the trademarks that permission will be needed
    in order to use it."
  - Permitted: using the mark to indicate intent ("System Management for
    Laravel", "Laravel Based Systems Management") provided no commercial
    intent, no suggestion of endorsement/affiliation, and the thing referred
    to is in fact Laravel.
  - "We would strongly discourage, and likely would consider to be
    problematic, a name such as LaravelMan, Laravel Management, LaraMan, etc."
  - "once a project has left the open source project phase or otherwise
    become a commercial project, this Policy does not authorise any use of
    the Trademarks in connection to that project."
  - Restricted (needs a trademark licence): any commercial use; use on/in
    relation to a software product built on a Laravel product if there is
    commercial intent; use in a domain name or URL.
- Spatie: no published trademark/brand policy found. Searched
  "Spatie trademark brand policy using Spatie name third party packages
  spatie.be" — top hits were Spatie's disclaimer
  (https://spatie.be/index.php/disclaimer) and general conditions
  (https://spatie.be/general-conditions), which assert IP in site content
  but contain no third-party naming policy. Spatie's open-source packages
  are MIT-licensed (per their READMEs, e.g. spatie/html-element:
  "The MIT License (MIT)"). No Spatie trademark policy located — NOT TESTED
  beyond this search; recommend asking Spatie / legal review before using
  their brand in a crate name.
- Laravel's own first-party product names that appear in our suffixes or
  candidate brands: Sail (Laravel Sail, Docker dev env), Blade (Blade
  templating), Sanctum, Passport, Scout, Socialite, Cashier, Horizon,
  Tinker, Forge, Vapor, Nova, Pennant, etc. These are product names, not
  all registered marks, but using them as the *brand* (prefix) is the risk;
  using a generic descriptive word as a *suffix* (e.g. `-sanctum`) is the
  normal ecosystem pattern (cf. Packagist `laravel/sanctum` vs community
  packages named `...-sanctum`).

### 1.2 Collision list (crate suffix vs existing product)
Severity = risk if published under a brand prefix (e.g. `<brand>-<suffix>`).
The suffix alone is usually descriptive; the danger is confusion about
origin/endorsement, especially where an official crate already exists.

| Crate (current) | Matches | Severity | Note |
|---|---|---|---|
| rupirate-spatie-image | Spatie trademark "Spatie" IN the crate name; official crate `spatie-image` 1.0.1 exists on crates.io | **Critical** | Only crate with another company's brand in its name. Rename suffix (e.g. `<brand>-image-pro` or fold into `<brand>-image`). Do not ship as-is. |
| rupirate-ray | Spatie Ray — commercial product (paid desktop app) | High | "Ray" is Spatie's commercial brand, not just an OSS package. Suffix `ray` + "Spatie Ray" protocol compat invites confusion. Recommend renaming suffix (e.g. `<brand>-ray-client` still evokes it; better a neutral name) or keeping only with clear "unofficial, not affiliated" wording + legal review. |
| rupirate-mailcoach-mailer, rupirate-mailcoach-sdk | Spatie Mailcoach — commercial product (paid, $249/$999 self-hosted) | High | "Mailcoach" is a Spatie commercial brand. Same treatment as Ray. |
| rupirate-passport | Laravel Passport (first-party OAuth2 server) | Medium | Descriptive suffix; official Rust equivalent does not exist, but name = Laravel's product. Acceptable as `<brand>-passport` with disclaimer; "inspired by Laravel Passport, not affiliated". |
| rupirate-sanctum | Laravel Sanctum (first-party API tokens) | Medium | Same as Passport. |
| rupirate-scout | Laravel Scout (first-party search) | Medium | Same. |
| rupirate-socialite | Laravel Socialite (first-party OAuth) | Medium | Same. |
| rupirate-cashier | Laravel Cashier (first-party billing) | Medium | Same; note Cashier is Stripe/Paddle billing — no confusion with official Rust crate (none exists). |
| rupirate-horizon | — not built — | n/a | No horizon crate in workspace. |
| rupirate-medialibrary, -permission, -activitylog, -analytics, -backup, -feed, -health, -honeypot, -markdown, -missing-page-redirector, -tags, -translatable, -query-builder, -site-search, -sitemap, -suspicious-login, -schedule-monitor, -response-cache, -og-image, -package-tools, -pdf | Spatie PHP packages `spatie/laravel-*` (MIT) AND official Spatie Rust crates `spatie-laravel-*` on crates.io (see §1.3) | Medium | Suffixes mirror Spatie's names 1:1. As `<brand>-<suffix>` they are distinguishable from `spatie-laravel-*`, but the 1:1 mapping plus "A port of spatie/..." READMEs make the derivation obvious. Keep suffixes, but add per-README "unofficial reimplementation, not affiliated with or endorsed by Spatie" + keep "port of" attribution honest (see §4). |
| rupirate-dompdf | dompdf (dompdf/dompdf, PHP, LGPL-2.1) | Medium | "dompdf" is a third-party project's name. Our crate is a new implementation (printpdf), not a port of dompdf code, but the name borrows the brand. Recommend renaming suffix (e.g. `<brand>-pdf-html`) or legal review. Also note barryvdh/laravel-dompdf is the Laravel wrapper. |
| rupirate-scramble | Scramble (dedoc/scramble, Laravel API docs) | Medium | Third-party project name. Same treatment as dompdf. |
| rupirate-tenancy | Stancl Tenancy (stancl/tenancy) | Low–Medium | "tenancy" is generic; the PHP package is "tenancy for Laravel". Suffix is descriptive. Low risk, keep. |
| rupirate-excel | Maatwebsite Excel (maatwebsite/excel) | Low–Medium | "excel" is generic (a file format). Keep. |
| rupirate-image | Intervention Image (intervention/image) | Low | "image" is generic. Keep. Note: Spatie Image already ported officially as `spatie-image`; our two image crates (`-image`, `-spatie-image`) overlap each other — product question, not legal. |
| rupirate-settings, -data, -simple-excel, -spreadsheet-ods, -browsershot, -calendar-links, -crawler, -db-dumper, -holidays, -image-optimizer, -lighthouse, -opening-hours, -pdf, -pdf-to-text, -period, -robots-txt, -schema-org, -ssl-certificate, -temporary-directory, -url-signer | Spatie PHP/Rust originals exist for most (see §1.3) | Low–Medium | Generic/descriptive suffixes. The collision is with Spatie's *Rust* crates of the same function (`spatie-*`), mitigated by our distinct brand prefix. |
| rupirate-inspire | Laravel's `inspire` artisan command / `laravel/inspire` | Low | Template package, not for publication as a product. Fine. |

No crate name contains the word "laravel" (verified: `ls -d rupirate-* | grep -i laravel` → none). Good — that is the one hard line in Laravel's policy.

### 1.3 Official Spatie Rust crates already on crates.io (competitive/confusion context)
`curl https://crates.io/api/v1/crates?q=spatie&per_page=100` → 78 total hits.
Official `spatie-*` crates (versions fetched 2026-12-02): spatie-image 1.0.1,
spatie-ray 1.0.3, spatie-period 2.0.1, spatie-robots-txt 1.0.3,
spatie-calendar-links 1.0.1, spatie-opening-hours 1.0.3, spatie-holidays 1.0.3,
spatie-schema-org 1.0.2, spatie-url-signer 1.0.1, spatie-ssl-certificate 1.1.2,
spatie-browsershot 1.0.2, spatie-lighthouse 1.0.1, spatie-crawler 0.2.3,
spatie-db-dumper 1.0.3, spatie-image-optimizer 1.0.3, spatie-pdf-to-text 1.0.1,
spatie-temporary-directory 1.0.2, spatie-simple-excel 1.0.2,
spatie-spreadsheet-ods 1.0.2, spatie-laravel-permission 0.1.1,
spatie-laravel-medialibrary 0.1.2, spatie-laravel-activitylog 0.2.0,
spatie-laravel-query-builder 0.1.0, spatie-laravel-tags 0.1.1,
spatie-laravel-translatable 0.1.2, spatie-laravel-site-search 0.1.2,
spatie-laravel-analytics 0.1.2, spatie-laravel-backup 0.1.2,
spatie-laravel-feed 0.1.2, spatie-laravel-health 0.1.2,
spatie-laravel-honeypot 0.1.1, spatie-laravel-markdown 0.1.1,
spatie-laravel-missing-page-redirector 0.1.1, spatie-laravel-mailcoach-sdk 0.1.2,
spatie-laravel-mailcoach-mailer 0.1.1, spatie-laravel-og-image 0.1.2,
spatie-laravel-package-tools 0.1.3, spatie-laravel-pdf 0.1.2,
spatie-laravel-responsecache 0.1.1, spatie-laravel-schedule-monitor 0.1.2,
spatie-laravel-sitemap 0.1.1, spatie-laravel-suspicious-login 0.1.1,
spatie-laravel-webhook-client 0.1.1, spatie-laravel-webhook-server 0.1.1,
spatie-laravel-stripe-webhooks 0.1.1, spatie-laravel-csp 0.1.0.
Also on crates.io: third-party unofficial ports named `laravel-<suffix>`
(e.g. laravel-permission 0.1.1, laravel-data 0.1.0, laravel-query-builder 0.2.1,
laravel-medialibrary 0.2.1, laravel-settings 0.1.1, laravel-pdf 0.2.0,
laravel-backup 0.1.2, laravel-tags 0.1.0, laravel-health 0.2.1, etc.) —
the `laravel-*` namespace is already crowded with unofficial ports, which is
another reason to use a distinct brand prefix rather than `laravel-*`.

### 1.4 README wording (evidence)
- No README claims official status / affiliation / endorsement:
  `grep -rniE "official|affiliated|endorsed by|by Spatie|by Laravel|Laravel's official|the official" rupirate-*/README.md` → zero hits.
- 12 READMEs say "A port of `spatie/...`" (activitylog, analytics, backup,
  feed, health, honeypot, mailcoach-mailer, mailcoach-sdk, markdown,
  medialibrary, missing-page-redirector, permission — full list in §4).
- Doc comments: "in the shape of Spatie X" / "Mirrors Spatie's Y" in 51
  files under `rupirate-*/src/` (`grep -rci spatie` → 51 files with hits);
  "laravel" appears in 197 files under `src/` (mostly `laravel-rust` /
  `laravel::` API paths — normal).
- `rupirate-spatie-image/README.md:3`: "Image manipulation with a
  Spatie-style fluent API." + `[rupirate](https://github.com/)` placeholder
  link (broken/placeholder — same placeholder in 10+ agnostic READMEs).

### 1.5 Recommended naming scheme
1. Brand prefix: one distinct word, NOT starting with "laravel"/"lara",
   NOT containing "spatie", "blade", "sail", "mailcoach", "ray", "dompdf",
   "scramble". (Of the candidates, `rustfield` is cleanest on this axis;
   `laroxide`/`larustic` start with "lar-" and need legal review — see §2.)
2. Crate names: `<brand>-<descriptive-suffix>` only. Never put another
   company's brand in a crate name → rename `rupirate-spatie-image`
   (Critical), and reconsider `ray` / `mailcoach-*` / `dompdf` / `scramble`
   suffixes before publishing.
3. Never use "Laravel" in a crate name, lib name, or GitHub org/repo name
   that implies the product *is* Laravel. Descriptive phrases in READMEs
   ("for Laravel Rust", "inspired by Laravel Passport") are the
   policy-permitted pattern, with an explicit non-affiliation line.
4. Every README gets a one-line disclaimer + attribution, e.g.:
   "Unofficial reimplementation inspired by spatie/laravel-permission
   (MIT). Not affiliated with or endorsed by Spatie or Laravel."
   Replace bare "A port of X" with "Inspired by X" where the code is an
   original reimplementation (which §4 finds it is) — "port" overstates
   derivation and invites a licence-attribution argument.
5. Do not use Laravel/Spatie logos, and do not register a domain containing
   "laravel" (policy: use in a domain/URL needs a licence).

## 2. Availability (independently re-verified 2026-12-02 ~19:30 EST)
Method: `curl https://crates.io/api/v1/crates/<name>` (200 = TAKEN,
404 = FREE) + `curl https://api.github.com/users/<name>` (200 = TAKEN,
404 = FREE). Corroborated: `browser.open https://crates.io/crates/laroxide`
returned HTTP 404 (not found = free); GitHub user lookups confirmed
`laracraft` = user "LaraCraft", `rustwing` = user "RustWing",
`rupirate` = user "RuPirate" (baseline claim confirmed).
Raw data: /tmp/avail.csv (118 rows). Note: GitHub check covers the bare
user/org name only; per-repo names (`<brand>/<brand>-settings`) were NOT
checked — a repo of that name could exist under another user. crates.io
prefix checks are the binding ones for publishing.

### 2.1 Bare brand
| brand | crates.io | GitHub | verdict |
|---|---|---|---|
| laroxide | FREE | FREE | clear on both registries |
| rustsail | FREE | FREE | clear, BUT "Sail" is a Laravel first-party product (Laravel Sail) — brand-level confusion risk, see §1.5 |
| rustfield | FREE | FREE | clear; no Laravel/Spatie product collision |
| bladerust | FREE | FREE | clear, BUT "Blade" is Laravel's templating engine — brand-level risk |
| larustic | FREE | FREE | clear; "lar-" evokes Laravel (cf. policy's "LaraMan" example) |
| laracraft (new idea) | FREE | TAKEN (user LaraCraft) | not clean |
| rustwing (new idea) | TAKEN | TAKEN (user RustWing) | dead |

### 2.2 Flagship-8 prefix pattern (settings, excel, socialite, passport, scout, cashier, image, data)
All 8 FREE on crates.io for every candidate: laroxide, rustsail, rustfield,
bladerust, larustic, laracraft, rustwing (7 brands × 8 = 56 checks, 0 taken).

### 2.3 All 54 for the leading candidate (laroxide)
All 54 `laroxide-<suffix>` names FREE on crates.io (checked from
/tmp/pkgs.txt, inspire excluded). This CONFIRMS the earlier claim; the
earlier claim is now independently verified, not trusted.
Note: the 54 include `laroxide-spatie-image` — free on crates.io does not
make it safe (see §1.2 Critical).

### 2.4 Typosquatting-adjacent flags
- `laroxide`, `larustic`, `laracraft`: "lar-"/"lara-" prefix evokes Laravel.
  Laravel's policy explicitly names "LaraMan" as problematic; "laroxide"
  does not literally start with "Laravel", so it is not squarely in the
  policy's permission-required sentence, but it is close enough that a
  lawyer should clear it before the user invests in the brand. Medium.
- `rustsail`: contains "Sail" (Laravel Sail). `bladerust`: contains "Blade"
  (Laravel Blade). Both are Laravel first-party product names used as the
  brand's distinctive element — higher confusion risk than laroxide. Recommend
  against both unless cleared.
- `rustfield`: no Laravel/Spatie/third-party product collision found.
  Cleanest of the five on trademark grounds; weakest on "sounds like
  Laravel" (which the user may or may not want).
- None of the candidates is confusable with `spatie-*` or `laravel-rust`
  itself. `rustwing`/`laracraft` are out on availability alone.

## 3. Licenses

### 3.1 Tools
- `cargo-license` 0.7.0 installed 2026-12-02 (`cargo install cargo-license
  --locked`); `cargo-license -t` run with network (metadata needs it):
  exit 0, 757 lines (756 deps + header). Output: /tmp/cargo-license-out.txt.
- `cargo-deny` 0.22.2 installed 2026-12-02 (`cargo install cargo-deny
  --locked`). Config /tmp/deny-work/deny.toml (allow-list incl. MPL-2.0,
  used via explicit `--config` — NOTE: running `cargo deny check` from
  another cwd with `--manifest-path` did NOT pick up ./deny.toml; the
  first run failed 735 crates spuriously. Always pass `--config` explicitly.)
  Results: `licenses ok`, `bans ok`, `sources ok`, `advisories FAILED`
  (see §3.3). Full logs: /tmp/deny-licenses.log, /tmp/deny-advisories.log.

### 3.2 Dependency licence picture (cargo-license TSV, 756 deps)
- 0 deps with empty/unknown licence. 0 GPL, 0 AGPL.
- Only LGPL mention: `r-efi` 5.3.0 + 6.0.0, licence
  "Apache-2.0 OR LGPL-2.1-or-later OR MIT" — LGPL is one *option* in an OR;
  choosing MIT/Apache-2.0 avoids it entirely. No incompatibility. Low/Info.
- MPL-2.0 (weak file-level copyleft, NOT viral across the work): 9 crates —
  azul-core, azul-css, azul-layout, azul-simplecss, cssparser,
  cssparser-macros, dtoa-short, selectors, thin-slice. All reach the
  workspace ONLY via `printpdf 0.8.2` / `kuchiki 0.8.1` → only
  `rupirate-dompdf` (verified: `cargo tree -i azul-core/cssparser/
  selectors/dtoa-short` → printpdf/kuchiki → rupirate-dompdf only).
  MPL-2.0 is compatible with distributing an MIT-licensed crate that
  depends on it, but the MPL-2.0 files must keep their notices, and any
  *modification* of those files would need to stay MPL-2.0. Since we do not
  modify them, the obligation is disclosure/notice only. Medium (disclosure).
  Recommend: add a "Third-party licences" note to rupirate-dompdf's README.
- Other non-MIT/Apache licences, all permissive: Unicode-3.0 (22, ICU
  crates), BSD-2/3-Clause (17), ISC (2 + combos), Zlib (3 + combos),
  Unlicense/MIT (19), CC0-1.0 / MIT-0 (4), 0BSD (1), BSL-1.0 (2, ryu/whoami),
  NCSA (1, libfuzzer-sys), CDLA-Permissive-2.0 (2, webpki-roots*),
  bzip2-1.0.6 (1, libbz2-rs-sys), Apache-2.0 WITH LLVM-exception (14+).
  No incompatibility with the workspace's MIT licence. Info.
- 5 locked packages were not resolvable from the local registry src
  (platform-specific: core-foundation 0.9.4, system-configuration 0.7.0,
  system-configuration-sys 0.6.0, wasip2 1.0.4, windows-registry 0.6.1) —
  but cargo-license (757 lines) and cargo-deny both covered the full graph,
  so this is NOT a gap in the final picture. Their licences are standard
  permissive (NOT independently re-verified here — the registry-src script
  could not see them; cargo-deny's licence check passed on the full graph).

### 3.3 cargo-deny advisories — FAILED (21 error blocks + 1 yanked warning)
Distinct advisories (crate → advisory → our crates reached):
- zip 2.2.3: RUSTSEC-2025-0168 (path canonicalisation → arbitrary file
  write on extraction), RUSTSEC-2026-0367 (SUID/SGID bits), 0368 (symlink
  escape), 0369 (permissions through symlinks), 0429 (abort on large
  symlink), 0545 (AES entries without auth-code check), 0548
  (ZipStreamReader local-header names). Reached from: rupirate-simple-excel,
  rupirate-spreadsheet-ods.
- zip 4.6.1: RUSTSEC-2026-0367, 0368, 0369, 0429, 0545, 0548 (same six).
  Reached from: rupirate-backup, rupirate-excel, rupirate-simple-excel.
  (Two zip majors in the tree — also a duplicate-version warning from the
  bans check: zune-jpeg 0.4.21 + 0.5.15.)
- quick-xml 0.37.5 + 0.38.4: RUSTSEC-2026-0194 (quadratic dup-attr check),
  0195 (NsReader unbounded allocation → DoS). Reached from:
  rupirate-excel, rupirate-simple-excel (0.37.5, via calamine),
  rupirate-spreadsheet-ods (0.38.4).
- calamine 0.28.0 + 0.30.1: RUSTSEC-2026-0436 (CFB/OLE2 parser panic /
  unbounded allocation on malformed input). Reached from:
  rupirate-simple-excel (0.28.0), rupirate-excel (0.30.1).
  NOTE: the CFB crate itself is also in the graph via
  cfb ← infer ← laravel-rust-http ← laravel-rust (all 37 framework crates),
  but the advisory is filed against calamine, not cfb. Exposure outside
  excel/simple-excel is only if framework file-type sniffing is fed a
  crafted OLE2 file — narrow, but real.
- lopdf 0.35.0: RUSTSEC-2026-0187 (stack overflow on deeply nested PDF
  objects). Reached from: rupirate-dompdf (via printpdf), rupirate-pdf-to-text.
- chrono 0.4.45: RUSTSEC-2026-0543 [unmaintained] — "chrono is unmaintained;
  all versions affected", alternatives jiff/time. Reached from 9 crates:
  rupirate-analytics, -backup, -calendar-links, -dompdf, -feed, -holidays,
  -opening-hours, -pdf-to-text, -period.
- Yanked (warning, not error): pin-project-lite 0.2.18 — `cargo update -p
  pin-project-lite` suggested by cargo-deny.
Severity: High for the zip extraction advisories in excel/simple-excel/
spreadsheet-ods/backup (these crates parse user-supplied archives — Zip Slip
is the exact threat); Medium for quick-xml/calamine/lopdf DoS (malformed
input → panic/OOM/stack overflow); Low–Medium for chrono-unmaintained
(no CVE, but the ecosystem is moving off it — plan migration to jiff/time).
These are dependency advisories, not flaws in our code, but they block a
"clean" release claim until patched (update zip/quick-xml/calamine/lopdf,
or pin fixed versions once available). Recommend legal/security review, not
silent shipment. (Phase 4 owns security; this is recorded here because
cargo-deny surfaced it in the licence run.)

### 3.4 Per-crate publishing-readiness gaps (all 55)
Method: parsed every `rupirate-*/Cargo.toml` (tomllib) + checked files on disk.
- licence field: ALL 55 = `license.workspace = true` → MIT inherited from
  `[workspace.package] license = "MIT"`. OK in form.
- LICENSE file: MISSING in ALL 55 crates AND at workspace root
  (`ls ~/workspace/rupirate/LICENSE*` → none). crates.io accepts a bare
  SPDX `license = "MIT"` without a file, but a LICENSE file is the norm,
  and `license-file` users / downstream audits expect one. Medium — add one
  MIT LICENSE file at the workspace root (inherited by all crates) before
  publishing.
- repository field: MISSING in ALL 55 crates (`grep -L repository` → 55).
  crates.io shows no source link without it; `cargo publish` warns.
  Medium — set `repository.workspace = true` + a workspace `repository`
  URL once the GitHub org exists (blocked on the brand decision).
- description: MISSING in 2 crates — rupirate-data, rupirate-image
  (all other 53 have one). crates.io *requires* a description. High for
  those two — add before publishing.
- authors: 0/55 have `authors`. homepage: 0/55. (Optional, but
  `authors` is conventional; add a workspace authors entry.)
- README.md: present in 54/55. MISSING only in rupirate-inspire (template —
  also missing CHANGELOG.md; it is the template, not a shippable package,
  but if it is ever published it needs both). Low.
- CHANGELOG.md: present in 54/55 (same single gap: inspire).
- keywords: present in the sampled Cargo.toml (settings has
  keywords = ["laravel", "laravel-rust", "settings"]) — not audited for all
  55; NOT TESTED crate-by-crate.
- versions: all 0.1.0 via workspace inheritance. Fine for first publish.
Full gap table (crate: LICENSE-file / repository / description / README / CHANGELOG):
  - 52 crates: LICENSE-file ✗, repository ✗, description ✓, README ✓, CHANGELOG ✓
  - rupirate-data, rupirate-image: as above + description ✗
  - rupirate-inspire: as above + README ✗, CHANGELOG ✗
  - workspace root: LICENSE file ✗, repository field n/a (virtual manifest)

## 4. Originality
Coverage statement (exact): compared 17 (ours ↔ official Spatie Rust crate)
pairs and 5 (ours ↔ Spatie PHP original) pairs. Method: downloaded the
official Spatie Rust `.crate` files from static.crates.io (16 crates, 21 MB,
in /tmp/spatie-orig/) and shallow-cloned 5 PHP repos from GitHub
(25 MB, /tmp/php-orig/). Automated comparison per pair: shared string
literals ≥12 chars, shared doc-comment lines ≥25 chars, shared public
identifiers (fn/struct/enum/trait/test names). Scripts: /tmp/compare.py,
/tmp/compare_php.py; outputs: /tmp/compare-out.txt, inline below.
NOT compared: the other 38 crates (no Spatie Rust counterpart or no PHP
original in scope — e.g. cashier, passport, sanctum, scout, socialite,
excel, tenancy, scramble, dompdf, settings, image-optimizer, etc. were NOT
checked against their PHP originals). Be honest about that: coverage is the
17 + 5 pairs listed, not the whole workspace.

### 4.1 vs Spatie's official Rust crates — result: NO copied expression found
- Shared doc-comment lines (≥25 chars): **0 in all 17 pairs.**
- Shared string literals: only trivial/functional items, per pair:
  - permission: 'permission:cache-reset', 'permission:create-permission',
    'permission:create-role' (artisan command names — dictated by the PHP
    package's CLI surface).
  - medialibrary: 'CARGO_MANIFEST_DIR', 'sqlite::memory:' (test scaffolding).
  - activitylog: 'activitylog:clean', 'sqlite::memory:'.
  - query-builder: two fragments of the laravel-rust test assertion API,
    e.g. `, 1)\n .assert_json_path(` — ours at
    rupirate-query-builder/tests/package.rs:76-88; these are calls to the
    framework's own test API with ordinary pagination values, not copied
    content.
  - site-search: a fragment of `.assert_output_contains(` test scaffolding
    (rupirate-site-search/tests/package.rs:79) + 'CARGO_MANIFEST_DIR'.
  - tags, spreadsheet-ods, simple-excel, robots-txt, period,
    opening-hours, spatie-image, image, ray, browsershot: 0 shared strings.
  - translatable: 'CARGO_MANIFEST_DIR' only.
  - calendar-links: 3 fragments of `.replace(',',` / `.replace(';',` /
    `format!(` — generic ICS-escaping code shape, not distinctive text.
- Shared identifiers: only the public API names the domain dictates
  (Permission/Role/has_role/sync_permissions; AllowedFilter/AllowedSort/
  exact/partial; HasTags/attach_names/with_all_tags; Translations/
  get_translation/set_translation; Period/contains/intersect/gap/union;
  Browsershot/screenshot/pdf/window_size; etc.). No shared *test* names
  (zero `test:`-prefixed identifiers in the shared sets).
- Scale check: ours are much smaller than theirs in every pair (e.g.
  permission 21 KiB ours vs 155 KiB theirs; medialibrary 19 vs 276 KiB;
  spreadsheet-ods 17 vs 1132 KiB; robots-txt 13 vs 38 KiB), consistent
  with independent reimplementation, not copying.
- Verdict: no attribution/rewrite needed on code-expression grounds for
  these 17 pairs. API-name overlap is expected for a compatible
  reimplementation and is not copyrightable expression; the READMEs should
  still carry the attribution/disclaimer in §1.5.

### 4.2 vs Spatie PHP originals — result: NO copied expression found
Pairs: permission (42 PHP files), data (354), medialibrary (100),
activitylog (24), query-builder (49).
- PHP string literals ≥20 chars, verbatim in ours: permission 3/367,
  data 0/576, medialibrary 0/574, activitylog 0/85, query-builder 1/113.
  The 4 hits are functional identifiers, not prose:
  'model_has_permissions' + 'role_has_permissions' (DB table names from
  the PHP package's schema — any compatible implementation must use them),
  'permission:cache-reset' (artisan command name),
  'laravel-query-builder' (appears in ours only as a doc comment,
  rupirate-query-builder/src/lib.rs:3: "Spatie `spatie/laravel-query-builder`
  style, for collections:").
- PHP exception messages, verbatim in ours: 0 in all 5 pairs
  (permission 0/1, data 0/15, medialibrary 0/2, activitylog 0/0,
  query-builder 0/3).
- Verdict: no copied code/prose found in these 5 pairs. Same README
  attribution recommendation as §4.1.

### 4.3 Caveats
- Identifier-level similarity is inherent: a compatible API must use the
  same method names. That is a trademark/API-compat question (§1), not a
  copyright one.
- The builders were told to mirror the PHP packages' public APIs; the
  comparison above shows they reimplemented rather than translated the
  code. A line-by-line human review was NOT done for any crate.
- 12 READMEs say "A port of spatie/..." — the word "port" is inaccurate
  for an original reimplementation and should become "Inspired by ..." with
  the non-affiliation line (§1.5). No licence text from Spatie's MIT
  packages was found copied into ours (no LICENCE files exist at all — §3.4).

## 5. Rename script
- Location: ~/workspace/rupirate/rename.sh (executable).
- Usage: `./rename.sh <new-prefix> [--dry-run]` — dry-run is the DEFAULT.
  `./rename.sh <new-prefix> --run` performs it.
- Covers: 55 package dirs, Cargo.toml package + lib names, `use` paths
  (`rupirate_foo::`), docs (README.md/CHANGELOG.md, workspace README.md,
  BUILD-LOG.md, scripts/), workspace members, bare "rupirate" prose
  (incl. Rupirate/RUPIRATE variants).
- Deliberately NOT touched: EVALUATION-REPORT.md (historical),
  QA-LOG.md / qa-phase6-notes.md (logs), Cargo.lock (regenerated by cargo),
  .git/, target/, .tmpdir/, itself.
- Guards: refuses prefixes starting with "laravel" or containing "spatie";
  refuses non-lowercase/hyphenated prefixes; refuses a real run inside
  ~/workspace/rupirate unless RENAME_CONFIRM_REAL=1.
- Dry-run on the REAL workspace (2026-12-02): `./rename.sh laroxide
  --dry-run` → 55 dirs, 297 files, 1732 occurrences listed; exit 0;
  `git status` unchanged afterwards (only pre-existing QA-LOG.md
  modification + untracked files from other phases). Full dry-run output:
  /tmp/rename-dryrun.txt (356 lines).
- Guard tests (all passed): `laravel-foo` → refused with trademark
  citation; `spatie-x` → refused; `Laroxide` → refused (case);
  `laroxide --run` in real workspace → refused without RENAME_CONFIRM_REAL.
- BUG FOUND AND FIXED during verification: v1 of the script collected dirs
  with `find $ROOT -maxdepth 1 -type d -name "rupirate-*"` (matched the
  scratch root itself, whose basename is `rupirate-rename-scratch`) and
  recomputed file paths with a global path replace (which also rewrote the
  root path). First scratch run renamed the 55 dirs but skipped every file
  edit (297 files still mentioned rupirate; warnings for 3 files shown).
  Fixed: `-mindepth 1` on the find, and new-path computation touches only
  the first path component. Re-ran from a fresh copy — see §5.1.
- Scratch copy: `rsync -a --exclude target/ --exclude .tmpdir/
  --exclude qa-phase0/ --exclude qa-phase0-notes.md
  ~/workspace/rupirate/ ~/workspace/rupirate-rename-scratch/`
  (target/ alone is 103 GB in the real workspace; qa-phase0/* is another
  phase's working files, excluded from the verification copy only).
  Second run: `./rename.sh laroxide --run` → exit 0, "Files still
  mentioning 'rupirate' in scope: 0 (expect 0)". Spot checks:
  laroxide-settings/Cargo.toml name = "laroxide-settings", lib
  "laroxide_settings"; lib.rs `use laroxide_settings::Settings`; workspace
  Cargo.toml 32× "laroxide-"; 0× "rupirate"; 55 laroxide-* dirs, 0
  rupirate-* dirs. Full run log: /tmp/rename-run2.txt.

### 5.1 Scratch-copy build/test verification
- `cargo build --offline` (TMPDIR on disk, cold build, target/ excluded):
  **exit 0** — "Finished `dev` profile [unoptimized + debuginfo] target(s)
  in 35m 51s". 55 laroxide-* crates compiled. Warnings: exactly the 2
  known pre-existing ones (laroxide-spreadsheet-ods src/lib.rs:334 unused
  `in_table` assignment; laroxide-honeypot src/honeypot.rs:140 deprecated
  `as_slice`) — no new warnings from the rename.
- Cargo.lock regenerated by the build: contains `laroxide-*` names,
  **0 occurrences of "rupirate"** (`grep -c rupirate Cargo.lock` → 0).
- `cargo metadata --offline --no-deps`: 55 members, all `laroxide-*`,
  0 `rupirate`.
- `cargo test --workspace --offline` (TMPDIR on disk): **exit 0 — 159
  test-result binaries, 548 passed, 0 failed, 91 ignored** — exactly the
  baseline figures (548/0/91). Rename fully verified: same code, new names,
  same results.

## 6. Open items / recommendations for the parent
1. Legal review before publishing: brand choice (laroxide vs rustfield),
   the Critical `spatie-image` crate name, Ray/Mailcoach/dompdf/scramble
   suffixes, and the Laravel-policy "commercial use" line (once the project
   is commercial, the policy's open-source permission no longer applies).
2. Add workspace-root MIT LICENSE file; add `repository` (needs GitHub org
   → needs brand); add descriptions to rupirate-data + rupirate-image;
   add README/CHANGELOG to inspire if it ships.
3. Patch the cargo-deny advisories (zip/quick-xml/calamine/lopdf updates;
   chrono migration plan; pin-project-lite update) — owned by Phase 4, but
   it blocks a clean release.
4. Add the README disclaimer/attribution line to all 54 crates; change
   "A port of" → "Inspired by" in the 12 READMEs.
5. Originality coverage is 17+5 pairs, not the whole workspace — a human
   spot-check of the remaining high-profile crates (cashier, passport,
   sanctum, scout, socialite, excel, settings) against their PHP originals
   is still open if the parent wants it.
