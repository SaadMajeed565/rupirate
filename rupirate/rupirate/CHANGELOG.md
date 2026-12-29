# Changelog

## 0.7.0 — 2026-12-27

- Facade for Laravel Rust 0.7: 56 packages (was 57). The 47 framework-pinning packages move one minor line and pin `laravel-rust` 0.7; the 9 framework-free packages are unchanged.
- Breaking: the `sanctum` feature and module are removed. Laravel Rust 0.6 added framework personal access tokens and SPA session auth, superseding `rupirate-sanctum`, whose 0.8.0 release is a final pointer deprecation with no API. Migrate to framework tokens (`auth.tokens()`; abilities become scopes, with the strings unchanged); stored tokens cannot migrate and must be reissued. `cargo rupirate add sanctum` and `doctor` point at the framework migration instead of a surviving package.
- Breaking: `fortify` moves to `rupirate-fortify` 0.4.0, the thin-shrink onto Laravel Rust 0.7. The framework now ships login throttling, TOTP two-factor with recovery codes, and password confirmation, so fortify's duplicates are removed (TOTP types/storage, `complete_two_factor`, confirmation state/middleware, pair login throttle, and the `FORTIFY_ISSUER`/`FORTIFY_TWO_FACTOR_*`/`FORTIFY_RECOVERY_CODE_COUNT` settings); registration, one-time login codes, enumeration-safe reset/verification, distributed budgets, password policy extras, and fail-closed gates over the framework flows remain, with changed signatures (session arguments dropped, `LoginOutcome::TwoFactorRequired` now a unit variant). Enrolled two-factor users must re-enroll and old recovery codes stop working. The prepared fortify 0.3.0 was never published. Behavioral notes: default table-name inflection and login throttling (0.6), Traditional Chinese fallback (0.6), `ASSET_URL` asset serving and HTTP/2 HTTP client (0.7). Per-package changelogs carry specifics.

## 0.6.0 — 2026-12-23

- Security-hardening wave across the ecosystem: every package was attacked the way a hacker would (two audit waves, plus a reattack after the Laravel Rust 0.5 upgrade), holes were proven with failing tests before they were fixed, and regression tests stay. All 57 packages move one minor line and the facade re-pins every one of them; inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat the whole wave as breaking. Per-package changelogs carry the specific breaks (webhook signing scheme v2, scramble docs off by default, pdf Chrome sandbox on, mailbox DMARC `all_passed()`, tenancy `Option<JobId>`, db-dumper query URLs refused, sitemap same-origin crawling, among others).
- Packages move to Laravel Rust 0.5 (the framework-free packages stay framework-free).
- New features in the wave: backup restore (`backup:restore`), fortify one-time login codes, and pulse scheduled-task monitoring (`pulse_schedule`).
- New forwarding feature `opening_hours_holidays` (`opening_hours` plus closing on public holidays from `rupirate-holidays`), closing the one gap where a package opt-in had no facade forwarding feature. The `cargo rupirate` command recognises it in `doctor`, like every other forwarding feature.
- The `cargo rupirate` command itself was in the audit: manifest editing, crates.io lookups, and `doctor` checks were hardened with the rest.

## 0.5.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.5.0

Breaking, one wave: one package for one purpose. The facade now wires 57 packages (was 67). Eleven crates that duplicated a survivor were merged into it and removed; their facade features, modules and registry rows are gone, and each removed crate got one final deprecation release pointing at its survivor (yank after a ~90-day grace window, on the maintainer's word; crates.io names cannot be deleted).

- Removed features/modules and their replacements: `dompdf` -> `pdf_printpdf`; `honeypot` -> `captcha_honeypot`; `horizon` -> `pulse_queues`; `image_optimizer` -> `image_optimize`; `mailcoach_mailer` -> `mailcoach_sdk_mailer`; `og_image` -> `image_og`; `socialite_providers` and `socialite_providers_<driver>` -> `socialite_<driver>`; `spreadsheet_ods` -> `excel` (ODS always on); `translatable` -> `localization_translatable`; `webhook_client` and `webhook_server` -> `webhook` (new `rupirate-webhook` 0.1.0, `send`/`receive` sides).
- Forwarding features follow one naming rule, `<package>_<subfeature>`: `socialite_facebook`/`discord`/`gitlab`/`linkedin`/`spotify`/`twitch`/`bitbucket`, `pdf_chrome`, `pdf_printpdf`, `captcha_honeypot`, `localization_translatable`, `pulse_queues`, `mailcoach_sdk_mailer`, `image_optimize`, `image_text`, `image_og` (plus the existing `cashier_paddle`, `settings_redis`, `tenancy_redis` and their hyphenated spellings). `image_optimize` alone stays light (optimizer only, no manipulation, no Laravel Rust) and still gives the `rupirate::image` module.
- Package features that turn on upstream opt-ins: `excel` and `image` enable their crates' `laravel` feature (as before); `pdf` enables the Chrome engine plus `laravel` (the engine it always shipped; printpdf is `pdf_printpdf`); `webhook` enables `send`, `receive` and `laravel`.
- Survivors re-pinned: socialite 0.4, mailcoach-sdk 0.4, excel 0.5, webhook 0.1 (new), pdf 0.4, pulse 0.2, captcha 0.2, localization 0.2, image 0.5. Their changelogs carry the per-package breaking inventory.
- The CLI knows the removed names: `add`/`update`/`info`/`search` on a removed package answer with its survivor and the forwarding feature instead of "unknown package", and `doctor` flags removed facade features (problem) and removed direct dependencies (warning) with the same pointer. The registry carries the removed table (`registry::REMOVED`) next to the 57 wired packages.


## 0.4.0

- Merged: `rupirate-image` 0.4.0 now carries the whole fluent image API, including everything `rupirate-spatie-image` had; the `spatie_image` module and feature are gone, use `image`. `rupirate-excel` 0.4.0 now carries the simple rows-of-strings API as its `simple` module (`rupirate::excel::simple`); the `simple_excel` module and feature are gone. Final deprecation releases of `rupirate-spatie-image` and `rupirate-simple-excel` re-export the merged crates.
- Facebook login lives only in `socialite` now. `socialite_providers` carries Discord, GitLab, LinkedIn, Spotify, Twitch and Bitbucket, has no default driver, and the `socialite_providers_facebook` forwarding feature is gone; enable a driver with a forwarding feature such as `socialite_providers_discord`. The bare `socialite_providers` feature registers no driver and its provider refuses to boot, and `cargo rupirate add`/`doctor` say so.
- The facade now wires 67 packages: 36 carried over from 0.3.1 (the two merged-away crates above no longer count separately) plus 31 new ones (captcha, codes, comments, csp, ffmpeg, fortify, geoip, health, horizon, impersonate, localization, mailbox, markdown, mcp, model-states, money, nestedset, newsletter, passkeys, phone, pulse, push-notifications, query-builder, sluggable, smtp, socialite-providers, sortable, tags, translatable, webhook-client, webhook-server), each behind its own underscore-named feature. Existing packages re-pinned to their current lines (tenancy 0.6, sanctum/cashier/permission 0.5, excel/image/medialibrary/passport 0.4, seventeen packages 0.3 (backup, dompdf, feed, honeypot, og-image, pdf, settings and sitemap joined that line in the pre-ship semver pass, pdf-to-text moved to 0.2, and socialite was rebuilt as 0.3.0 on laravel-rust 0.4 after being frozen at 0.2.2 on the 0.1 line)). The `excel` and `image` features also enable their crates' `laravel` feature, because framework integration is opt-in in those crates and the facade is the Laravel Rust front door. Underscore aliases added for the forwarding features (`cashier_paddle`, `settings_redis`, `tenancy_redis`) plus per-provider `socialite_providers_*` forwarding; the hyphenated spellings keep working.
- New: the `cargo rupirate` dependency manager behind the `cli` feature. `cargo install rupirate --features cli` installs the `cargo-rupirate` binary; commands are `list`, `add`/`install`, `remove`/`uninstall`, `update`, `outdated`, `info`, `search`, `doctor`, and `init`, with `--dry-run`, `--offline`, `--json`, and `--manifest-path`. Manifest edits preserve comments and formatting; latest-version lookups use crates.io with a reported registry fallback. Versions default to the latest lines, with manual control when needed: `update <package>` updates one package, `update <package> --to <version>` pins or downgrades it, and `add <package> --version <version>` installs at a chosen version; a chosen version is verified against crates.io before writing (applied with a warning under `--offline`).
- New: `rupirate::registry`, the package table both the facade wiring and the command read. A drift test fails when `Cargo.toml`, `src/lib.rs`, or the documentation table disagrees with it.

## 0.3.1

- Docs links fixed: the README and DOCUMENTATION.md now link to the real GitHub files with absolute URLs instead of relative links, which 404 on crates.io. Module version table and version lists updated to the current patch versions (sanctum, cashier and permission 0.4.1, tenancy 0.5.1, passport and medialibrary 0.3.1, eighteen packages 0.2.1, the rest 0.1.5, spreadsheet-ods 0.1.6).

## 0.3.0

- Facade for the laravel-rust 0.3 line. All 38 modules re-pinned: sanctum, cashier and permission to 0.4, tenancy to 0.5, passport and medialibrary to 0.3, eighteen packages to 0.2, and the rest to 0.1.4 (spreadsheet-ods 0.1.5); socialite unchanged at 0.2.2.

## 0.2.1

- Added `socialite` as the 38th module: the facade now re-exports `rupirate-socialite` 0.2.2 as `rupirate::socialite` behind the `socialite` feature. Socialite is not a workspace member, so this feature resolves from crates.io rather than from a local path.

## 0.2.0

- The crate is now the facade for the whole ecosystem: it re-exports all 37 rupirate packages as modules (`rupirate::sanctum`, `rupirate::passport`, and so on), each behind its own feature. Nothing is enabled by default and there is no `all` feature.

## 0.1.0

- Initial info crate reserving the `rupirate` name on crates.io. It contains no code; it describes the rupirate ecosystem and points at the real packages.
