# rupirate

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Enabling Features](#enabling-features)
  - [One Feature per Package](#one-feature-per-package)
  - [Nothing Enabled by Default](#nothing-enabled-by-default)
  - [No All Feature](#no-all-feature)
  - [Forwarding Features](#forwarding-features)
- [The Modules](#the-modules)
- [Using a Module](#using-a-module)
- [The Command Line](#the-command-line)
  - [Installing the Command](#installing-the-command)
  - [Commands](#commands)
- [Migrating from 0.4](#migrating-from-04)
- [Using Individual Crates Instead](#using-individual-crates-instead)
- [Versioning](#versioning)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate` is the front door to the rupirate packages. You add one dependency, enable the features you need, and use each package as a module: `rupirate::permission`, `rupirate::passport`, `rupirate::medialibrary`. The code lives in `src/lib.rs`; the feature list lives in `Cargo.toml`.

The core concepts are short:

- A module is one package, re-exported. `rupirate::permission` is the `rupirate-permission` crate itself, so its API and docs are the ones in that crate.
- A feature is the switch for one module. The feature name is the package name with `-` turned into `_`, such as `mailcoach_sdk` for `rupirate-mailcoach-sdk`.
- Nothing is enabled by default. A feature you do not enable is not downloaded, not compiled, and not in your binary.

The running example in this guide is an app that checks roles and permissions and attaches images to posts. It enables `permission` for the roles and `medialibrary` for the images. Every section uses the same two features, so you can follow one app from install to use.

## Installation

Install the crate from crates.io, with the features you need:

```toml
[dependencies]
rupirate = { version = "0.7.0", features = ["permission", "medialibrary"] }
```

## Getting Started

Add the dependency with the features for your app, then import from the modules:

```rust
use rupirate::permission::{Permissions, Roles};
use rupirate::medialibrary::MediaLibrary;
```

You now use each package exactly as its own documentation describes. The facade adds no new API of its own: it only re-exports. When a package needs a provider registered or a migration run, you do that in the same way the package's own docs describe.

## Enabling Features

### One Feature per Package

Each feature enables exactly one module. The table in [The Modules](#the-modules) lists every feature, its module, its crate, and its version. You write the feature name in `Cargo.toml` and the module path in code:

```toml
[dependencies]
rupirate = { version = "0.7.0", features = ["permission"] }
```

```rust
use rupirate::permission::Roles;
```

The result is the real `rupirate-permission` crate, reachable as `rupirate::permission`. If you misspell a feature, Cargo fails the build and names the unknown feature, so a typo is a loud error, not a silent miss.

### Nothing Enabled by Default

The default feature set is empty. A bare dependency enables no package at all:

```toml
[dependencies]
rupirate = "0.7.0"
```

This compiles, and the crate contains no modules. Any `use rupirate::permission` in your code then fails to compile, which tells you the feature is missing. You add the feature and the module appears.

### No All Feature

There is deliberately no `all` feature. You cannot pull in the whole ecosystem with one word. This is a design choice, not an omission: the ecosystem is 56 packages, and a single switch for all of them would let one line download Stripe, image libraries, Excel, PDF tools, and everything else for an app that only wanted roles.

Feature unification still applies the way Cargo always applies it. If one crate in your dependency tree enables `permission` and another enables `passport`, your build gets both. Unification only combines features somebody already requested. It never switches on a feature nobody asked for.

### Forwarding Features

Some packages carry opt-in drivers, engines, or strategies behind their own Cargo features. A forwarding feature enables the package plus one of those, so you never name the inner crate:

| Forwarding feature | Enables |
|---|---|
| `cashier_paddle` | `cashier` plus the Paddle driver |
| `settings_redis` | `settings` plus its Redis store |
| `tenancy_redis` | `tenancy` plus `TenantRedis` commands |
| `socialite_facebook`, `socialite_discord`, `socialite_gitlab`, `socialite_linkedin`, `socialite_spotify`, `socialite_twitch`, `socialite_bitbucket` | `socialite` plus that OAuth driver |
| `pdf_chrome` | `pdf` (the Chrome engine is in the base `pdf` feature) |
| `pdf_printpdf` | `pdf` plus the printpdf engine |
| `captcha_honeypot` | `captcha` plus the self-hosted honeypot strategy |
| `opening_hours_holidays` | `opening_hours` plus closing on public holidays from `rupirate-holidays` |
| `localization_translatable` | `localization` plus per-locale model attributes |
| `pulse_queues` | `pulse` plus queue operations |
| `pulse_schedule` | `pulse` plus scheduled-task monitoring |
| `mailcoach_sdk_mailer` | `mailcoach_sdk` plus its mail transport |
| `image_text` / `image_og` | `image` plus text drawing / Open Graph rendering |
| `image_optimize` | Only the optimizer half of `rupirate-image`, without manipulation or Laravel Rust, so it stays light |

The hyphenated spellings (`cashier-paddle`, `settings-redis`, `tenancy-redis`) predate the underscore convention and stay for compatibility. Use the underscore spellings in new code. Three package features also switch on the package's Laravel Rust integration for you: `excel`, `image`, and `pdf` enable their `laravel` feature, and `webhook` enables both directions plus `laravel`.

## The Modules

Every module, its feature, its crate, and its current version:

| Feature | Module | Crate | Version | What it does |
|---|---|---|---|---|
| `activitylog` | `activitylog` | `rupirate-activitylog` | 0.5.0 | Audit log of model changes with diffs |
| `analytics` | `analytics` | `rupirate-analytics` | 0.5.0 | Google Analytics 4 reporting |
| `backup` | `backup` | `rupirate-backup` | 0.5.0 | App and database backups to local disk |
| `browsershot` | `browsershot` | `rupirate-browsershot` | 0.2.0 | Headless-Chrome screenshots and PDFs via the Chrome CLI |
| `captcha` | `captcha` | `rupirate-captcha` | 0.4.0 | reCAPTCHA, Turnstile and hCaptcha bot checks plus a self-hosted honeypot strategy, with validation rules and middleware |
| `cashier` | `cashier` | `rupirate-cashier` | 0.7.0 | Subscriptions and billing over Stripe and Paddle, plus verified webhooks |
| `codes` | `codes` | `rupirate-codes` | 0.3.0 | QR codes and 1D barcodes as SVG and PNG, with signed image URLs |
| `comments` | `comments` | `rupirate-comments` | 0.3.0 | Polymorphic comments: threaded replies, moderation, reactions, spam hooks |
| `crawler` | `crawler` | `rupirate-crawler` | 0.3.0 | A small web crawler: fetch pages, follow links, observe responses |
| `csp` | `csp` | `rupirate-csp` | 0.3.0 | Content-Security-Policy headers with nonces, report-only mode and violation reporting |
| `db_dumper` | `db_dumper` | `rupirate-db-dumper` | 0.3.0 | Dump MySQL, PostgreSQL, SQLite and MongoDB via their CLI tools |
| `excel` | `excel` | `rupirate-excel` | 0.7.0 | Spreadsheet import/export: one typed API, XLSX/XLS/ODS/CSV/TSV read, XLSX/ODS/CSV/TSV write, fluent builders |
| `feed` | `feed` | `rupirate-feed` | 0.5.0 | RSS, Atom and JSON feeds |
| `ffmpeg` | `ffmpeg` | `rupirate-ffmpeg` | 0.3.0 | Video and audio transcoding through FFmpeg and FFprobe |
| `fortify` | `fortify` | `rupirate-fortify` | 0.4.0 | Headless auth flows Laravel Rust does not ship: registration, one-time login codes, enumeration-safe password reset/verification, distributed login budgets, gates over framework two-factor/password confirmation |
| `geoip` | `geoip` | `rupirate-geoip` | 0.3.0 | IP geolocation over MaxMind, IP-API, IPinfo and ipapi.co drivers |
| `health` | `health` | `rupirate-health` | 0.3.0 | Health checks with timeouts, stored results, alerting and a status endpoint |
| `holidays` | `holidays` | `rupirate-holidays` | 0.3.0 | Holiday calendars: country and year to dates, regions, business days |
| `image` | `image` | `rupirate-image` | 0.7.0 | One image package: manipulate, optimize, draw text, and render Open Graph images |
| `impersonate` | `impersonate` | `rupirate-impersonate` | 0.3.0 | Admin impersonation with session safety and audit events |
| `localization` | `localization` | `rupirate-localization` | 0.4.0 | Message catalogs, pluralization, locale negotiation, localized URLs, per-locale model attributes |
| `mailbox` | `mailbox` | `rupirate-mailbox` | 0.3.0 | Inbound email via Mailgun, Postmark, SendGrid, SES and Resend webhooks |
| `mailcoach_sdk` | `mailcoach_sdk` | `rupirate-mailcoach-sdk` | 0.6.0 | Mailcoach API client and mail transport |
| `markdown` | `markdown` | `rupirate-markdown` | 0.3.0 | Markdown to safe HTML with anchors, front matter and a .md view engine |
| `mcp` | `mcp` | `rupirate-mcp` | 0.3.0 | Model Context Protocol servers over stdio and Streamable HTTP |
| `medialibrary` | `medialibrary` | `rupirate-medialibrary` | 0.6.0 | Attach files and image conversions to models |
| `model_states` | `model_states` | `rupirate-model-states` | 0.3.0 | Typed state machines: allowed transitions, guards, hooks |
| `money` | `money` | `rupirate-money` | 0.3.0 | Currency-safe money: minor units, checked arithmetic, exchange rates |
| `nestedset` | `nestedset` | `rupirate-nestedset` | 0.3.0 | Nested-set trees: range queries, transactional moves, repair |
| `newsletter` | `newsletter` | `rupirate-newsletter` | 0.3.0 | Mailing lists over Mailchimp, MailerLite, Brevo and Mailcoach |
| `opening_hours` | `opening_hours` | `rupirate-opening-hours` | 0.3.0 | Business opening-hours logic: open now, opens next |
| `passkeys` | `passkeys` | `rupirate-passkeys` | 0.3.0 | Passkeys (WebAuthn) registration and passwordless authentication |
| `passport` | `passport` | `rupirate-passport` | 0.6.0 | A full OAuth2 server: codes + PKCE, client credentials, refresh, PATs |
| `pdf` | `pdf` | `rupirate-pdf` | 0.6.0 | PDF generation from HTML, a view, a file, or a URL: Chrome or printpdf engine |
| `pdf_to_text` | `pdf_to_text` | `rupirate-pdf-to-text` | 0.3.0 | Extract plain text from PDF files |
| `period` | `period` | `rupirate-period` | 0.3.0 | Date periods and intervals: overlap, contains, boundaries |
| `permission` | `permission` | `rupirate-permission` | 0.7.0 | Database-backed roles and permissions with middleware |
| `phone` | `phone` | `rupirate-phone` | 0.3.0 | Phone parsing, validation and formatting (E.164, national, international) |
| `pulse` | `pulse` | `rupirate-pulse` | 0.4.0 | Performance and queue-operations dashboard: slow routes, queries and jobs, exceptions, usage, failed jobs |
| `push_notifications` | `push_notifications` | `rupirate-push-notifications` | 0.3.0 | Push notifications over FCM, APNs and Web Push (VAPID) |
| `query_builder` | `query_builder` | `rupirate-query-builder` | 0.3.0 | Allow-listed filter, sort, include and fields query parameters |
| `response_cache` | `response_cache` | `rupirate-response-cache` | 0.5.0 | Full-page response caching for GET/HEAD responses |
| `robots_txt` | `robots_txt` | `rupirate-robots-txt` | 0.3.0 | Parse robots.txt, robots meta tags and X-Robots-Tag headers |
| `scramble` | `scramble` | `rupirate-scramble` | 0.5.0 | Auto-generated OpenAPI documentation from the route table |
| `settings` | `settings` | `rupirate-settings` | 0.5.0 | Typed, cached key-value settings backed by the database |
| `site_search` | `site_search` | `rupirate-site-search` | 0.5.0 | Site search over an in-memory inverted index |
| `sitemap` | `sitemap` | `rupirate-sitemap` | 0.5.0 | XML sitemaps: urlsets and sitemap indexes by hand or by crawling |
| `sluggable` | `sluggable` | `rupirate-sluggable` | 0.3.0 | Unique URL slugs generated from model fields on save |
| `smtp` | `smtp` | `rupirate-smtp` | 0.3.0 | SMTP mail transport with STARTTLS, implicit TLS and AUTH mechanisms |
| `socialite` | `socialite` | `rupirate-socialite` | 0.6.0 | OAuth login: Google, GitHub, Microsoft built in, Facebook and extra drivers feature-gated, redirect and callback routes |
| `sortable` | `sortable` | `rupirate-sortable` | 0.3.0 | Ordered models: order column, move up/down/to position, reorder API |
| `ssl_certificate` | `ssl_certificate` | `rupirate-ssl-certificate` | 0.3.0 | Fetch and validate SSL certificates for a host |
| `suspicious_login` | `suspicious_login` | `rupirate-suspicious-login` | 0.5.0 | Detect logins from new devices or locations |
| `tags` | `tags` | `rupirate-tags` | 0.3.0 | Typed, ordered tags for any model: attach, detach, sync, query |
| `tenancy` | `tenancy` | `rupirate-tenancy` | 0.8.0 | Multi-tenancy: identification, per-tenant databases, scoping |
| `webhook` | `webhook` | `rupirate-webhook` | 0.3.0 | Send and receive signed webhooks: one HMAC-SHA256 scheme, retries, SSRF policy, dedup |

## Using a Module

You use a module the way the package's own documentation describes. The running example checks roles with permission. The config below is the literal construction of the fields its provider reads from the environment:

```rust
use rupirate::permission::PermissionConfig;

let config = PermissionConfig {
    default_guard: "web".to_owned(),
    create_on_assign: false,
    enable_wildcard: false,
    cache_ttl_seconds: 3600,
    enable_teams: false,
};
assert_eq!(config.default_guard, "web");
```

The result is the permission package's own config type, reached through the re-exported crate; role and permission work itself goes through its `Roles` and `Permissions` services, as that crate's documentation describes. The medialibrary half of the running example works the same way: enable the `medialibrary` feature, import from `rupirate::medialibrary`, and follow that crate's docs for attaching files to the post.

## The Command Line

The crate ships a dependency manager, so you manage packages with commands instead of editing `Cargo.toml` by hand. The package table in [The Modules](#the-modules) is the same table the command reads, so the two never disagree.

### Installing the Command

Install the binary once, with the `cli` feature:

```bash
cargo install rupirate --features cli
```

That installs a `cargo-rupirate` binary, which Cargo runs as a subcommand. Every command then reads `cargo rupirate ...` inside any project. The binary also works directly as `cargo-rupirate ...`. Library users who never enable `cli` never compile the command code or its dependencies.

### Commands

| Command | What it does |
|---|---|
| `cargo rupirate list [--installed]` | Every package: module, feature, crate, version, and whether it is installed here |
| `cargo rupirate add <package>... [--direct] [--version <v>]` | Install packages by enabling facade features, or as standalone crates with `--direct` (alias `install`); `--version` installs one package at a chosen version instead of the latest |
| `cargo rupirate remove <package>... [--direct]` | Disable facade features, or remove standalone crates with `--direct` (alias `uninstall`) |
| `cargo rupirate update [package] [--to <v>]` | Bump the facade and direct rupirate requirements to the latest compatible lines; with a package, update only that one; with `--to`, set it to a chosen version line (pin or downgrade) |
| `cargo rupirate outdated` | Show installed rupirate dependencies behind the latest version |
| `cargo rupirate info <package>` | Everything about one package, including both install forms |
| `cargo rupirate search <term>` | Search packages by name or description |
| `cargo rupirate doctor` | Check for drift: unknown features, duplicate installs, stale requirements |
| `cargo rupirate init [package...]` | Add the facade to the project, creating a minimal `Cargo.toml` first when there is none |

The running example adds its two packages with one command:

```bash
cargo rupirate add permission medialibrary
```

The result is the same dependency the [Installation](#installation) section writes by hand, with the rest of your `Cargo.toml`, including comments, left untouched. A mistyped name fails with a suggestion: `cargo rupirate add permisson` answers `did you mean `permission`?`.

By default every install and update takes the latest version line. When you need a specific version instead, set it manually:

```bash
cargo rupirate update permission              # update one package to the latest line
cargo rupirate update permission --to 0.5.1   # pin or downgrade to a chosen version
cargo rupirate add permission --version 0.5.1 # install at a chosen version
cargo rupirate add money --direct --version 0.0.9
```

A package installed through the facade versions with the facade, so updating or pinning it moves the `rupirate` requirement and the command says so; a direct crate moves on its own. A chosen version is checked against crates.io before anything is written, and a version that does not exist is refused. With `--offline` the version is applied with a warning that existence was not verified.

Three global flags apply to every command. `--dry-run` shows what a mutating command would write and writes nothing. `--offline` skips the crates.io lookup in `update` and `outdated` and uses the built-in registry versions instead; when crates.io is unreachable the same fallback happens and the command says so. `--json` makes the read-only commands (`list`, `info`, `search`, `outdated`, `doctor`) print machine-readable output. `--manifest-path <path>` points at a specific `Cargo.toml` instead of searching upward from the current directory. In a workspace root with no package, edits land in `[workspace.dependencies]`.

Exit codes are stable: `0` success, `1` a problem you can fix (unknown package, malformed manifest, doctor findings), `2` usage errors.

## Migrating from 0.4

0.5.0 is one breaking wave: one package for one purpose. Eleven
crates that duplicated a survivor were merged into it and removed,
so their facade features and modules are gone. Each removed crate
got one final deprecation release pointing at its survivor. Naming
a removed package to `cargo rupirate add`, `update`, or `info`
answers with its survivor, and `doctor` flags removed features and
direct dependencies with the same pointer.

| Removed in 0.5.0 | Use instead |
|---|---|
| `dompdf` feature/module, `rupirate-dompdf` | `pdf_printpdf` (the printpdf engine in `rupirate-pdf`) |
| `honeypot`, `rupirate-honeypot` | `captcha_honeypot` (the honeypot strategy in `rupirate-captcha`) |
| `horizon`, `rupirate-horizon` | `pulse_queues` (queue operations in `rupirate-pulse`) |
| `image_optimizer`, `rupirate-image-optimizer` | `image_optimize` (light: no manipulation, no Laravel Rust) |
| `mailcoach_mailer`, `rupirate-mailcoach-mailer` | `mailcoach_sdk_mailer` (the `mailer` feature of `rupirate-mailcoach-sdk`) |
| `og_image`, `rupirate-og-image` | `image_og` (the `og` feature of `rupirate-image`) |
| `socialite_providers` (+ `socialite_providers_<driver>`), `rupirate-socialite-providers` | `socialite_<driver>`, e.g. `socialite_discord` |
| `spreadsheet_ods`, `rupirate-spreadsheet-ods` | `excel`; ODS read/write is always on in `rupirate-excel` |
| `translatable`, `rupirate-translatable` | `localization_translatable` (the `translatable` feature of `rupirate-localization`) |
| `webhook_client`, `rupirate-webhook-client` | `webhook` (receiving is its `receive` side) |
| `webhook_server`, `rupirate-webhook-server` | `webhook` (sending is its `send` side) |

One later removal follows the same rule one level up. The
`sanctum` feature and module were removed in 0.7.0, because Laravel
Rust 0.6 added framework personal access tokens and SPA session
authentication, superseding `rupirate-sanctum`; its 0.8.0 release is
a final pointer deprecation with no API, and its documentation is
the migration guide. Abilities become framework scopes (the strings
can stay identical), but stored tokens cannot migrate — the schemas
and hashes differ — so rename or drop the old
`personal_access_tokens` table and reissue every holder a framework
token. Naming `sanctum` to `cargo rupirate add`, `update`, or
`info`, or leaving the feature in a manifest for `doctor` to find,
answers with that framework migration instead of a surviving
package.

The survivors moved in the same wave: socialite 0.4.0,
mailcoach-sdk 0.4.0, excel 0.5.0, the new webhook 0.1.0, pdf
0.4.0, pulse 0.2.0, captcha 0.2.0, localization 0.2.0 and image
0.5.0. Their own changelogs carry the per-package breaking
inventory (unified vocabularies, renamed calls); this facade only
rewires features, modules and the registry around them.

## Using Individual Crates Instead

You do not have to use the facade. Every package is still its own crate on crates.io, and you can depend on it directly:

```toml
[dependencies]
rupirate-permission = "0.7.0"
```

```rust
use rupirate_permission::Roles;
```

The result is the same code, reached by the direct path. Use the facade when you want one dependency for several packages. Use the individual crate when you want the smallest possible dependency list, or when you only need one package and prefer the shorter name. Both paths keep working, and you can mix them: when you depend on the facade from crates.io, the facade's dependency on a package and your direct dependency on the same package resolve to the same crate version, so there is no duplicate build. From a local path checkout this does not hold, because Cargo treats a path dependency and a registry dependency as different sources even at the same version.

## Versioning

The facade version is not the version of the packages inside it. The facade is 0.7.0. Inside it, tenancy is 0.8.0, cashier, excel, image and permission are 0.7.0, mailcoach-sdk, medialibrary, passport, pdf and socialite are 0.6.0, activitylog, analytics, backup, feed, response-cache, scramble, settings, site-search, sitemap and suspicious-login are 0.5.0, and the rest are on their 0.4.x, 0.3.x or 0.2.x lines. The 47 framework-pinning packages require Laravel Rust 0.7. Fortify 0.4.0 is the breaking thin-shrink onto the framework: Laravel Rust 0.6 added two-factor authentication, password confirmation, and default login throttling, so fortify deleted its duplicates (its TOTP two-factor, confirmation state/middleware, and pair login throttle) and kept registration, one-time login codes, enumeration-safe reset/verification, distributed login budgets, password policy extras, and fail-closed gates over the framework flows. Enrolled two-factor users must re-enroll; old recovery codes stop working. Its changelog and guide carry the migration. Sanctum is gone in this release: framework personal access tokens and SPA session auth supersede it, as [Migrating from 0.4](#migrating-from-04) describes. The table in [The Modules](#the-modules) lists the current version of each one, and `cargo rupirate list` prints the same table from the built-in registry.

The facade depends on each package with a version range, not a pin. A patch release of a package (0.6.0 to 0.6.1) flows in without a new facade release, because the range accepts it. A minor bump (0.6.0 to 0.7.0) needs a new facade release, because the range no longer matches. When the facade ships a new version, its changelog lists which package versions it picks up. `cargo rupirate outdated` and `cargo rupirate update` keep your own requirements on the latest lines, and `cargo rupirate update <package> --to <version>` moves one package to a version you choose instead.

## Configuration

This crate has no configuration of its own: no config struct, no provider, and no migrations. The command reads one env var:

| Env var | Default | Description |
|---|---|---|
| `RUPIRATE_OFFLINE` | _(unset)_ | Set to skip crates.io lookups, the same as `--offline` |

Each package keeps its own env vars, listed in that package's documentation, and they apply when you enable its feature.

## Limitations

- No feature is enabled by default. A bare `rupirate = "0.7.0"` dependency gives you no package at all, and any `use rupirate::permission` fails to compile until you add the feature.
- Forwarding features (`<package>_<subfeature>`, such as `socialite_discord`, `pdf_printpdf`, `captcha_honeypot`, `opening_hours_holidays`, `image_og`) enable a package plus one of its own opt-in features. `image_optimize` is the exception: it enables only the optimizer half of `rupirate-image`, without manipulation or Laravel Rust, so it stays light. The `pdf` feature enables the Chrome engine and Laravel Rust integration, and `webhook` enables both directions plus Laravel Rust; the printpdf engine is `pdf_printpdf`.
- There is no `all` feature. You enable each package by name.
- The facade adds no API of its own. Anything you cannot do through a package's own API, you cannot do through the facade either.
- Enabling a feature pulls in that package's own dependencies. Enabling `cashier`, for example, also brings in the Stripe client.
- Docs.rs builds this crate with all features on, so its docs list every module. That build happens on docs.rs servers, not on your machine.
- The command edits `[dependencies]` (or `[workspace.dependencies]` in a workspace root). Target-specific dependencies are reported by `doctor` but never edited.
- The facade has never run in a real app. Its proofs are the per-feature compile checks, the doctests in `src/lib.rs`, and the CLI test suite.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/LICENSE).
