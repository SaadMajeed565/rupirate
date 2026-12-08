# rupirate

## Contents

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Enabling Features](#enabling-features)
  - [One Feature per Package](#one-feature-per-package)
  - [Nothing Enabled by Default](#nothing-enabled-by-default)
  - [No All Feature](#no-all-feature)
- [The Modules](#the-modules)
- [Using a Module](#using-a-module)
- [Using Individual Crates Instead](#using-individual-crates-instead)
- [Versioning](#versioning)
- [What Is Not Included](#what-is-not-included)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate` is the front door to the rupirate packages. You add one dependency, enable the features you need, and use each package as a module: `rupirate::sanctum`, `rupirate::passport`, `rupirate::medialibrary`. The code lives in `src/lib.rs`; the feature list lives in `Cargo.toml`.

The core concepts are short:

- A module is one package, re-exported. `rupirate::sanctum` is the `rupirate-sanctum` crate itself, so its API and docs are the ones in that crate.
- A feature is the switch for one module. The feature name is the package name with `-` turned into `_`, such as `mailcoach_sdk` for `rupirate-mailcoach-sdk`.
- Nothing is enabled by default. A feature you do not enable is not downloaded, not compiled, and not in your binary.

The running example in this guide is an app that issues API tokens and attaches images to posts. It enables `sanctum` for the tokens and `medialibrary` for the images. Every section uses the same two features, so you can follow one app from install to use.

## Installation

Install the crate from crates.io, with the features you need:

```toml
[dependencies]
rupirate = { version = "0.2", features = ["sanctum", "medialibrary"] }
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate = { path = "../rupirate", features = ["sanctum", "medialibrary"] }
```

## Getting Started

Add the dependency with the features for your app, then import from the modules:

```rust
use rupirate::sanctum::{Sanctum, SanctumConfig};
use rupirate::medialibrary::MediaLibrary;
```

You now use each package exactly as its own documentation describes. The facade adds no new API of its own: it only re-exports. When a package needs a provider registered or a migration run, you do that in the same way the package's own docs describe.

## Enabling Features

### One Feature per Package

Each feature enables exactly one module. The table in [The Modules](#the-modules) lists every feature, its module, its crate, and its version. You write the feature name in `Cargo.toml` and the module path in code:

```toml
[dependencies]
rupirate = { version = "0.2", features = ["sanctum"] }
```

```rust
use rupirate::sanctum::Sanctum;
```

The result is the real `rupirate-sanctum` crate, reachable as `rupirate::sanctum`. If you misspell a feature, Cargo fails the build and names the unknown feature, so a typo is a loud error, not a silent miss.

### Nothing Enabled by Default

The default feature set is empty. A bare dependency enables no package at all:

```toml
[dependencies]
rupirate = "0.2"
```

This compiles, and the crate contains no modules. Any `use rupirate::sanctum` in your code then fails to compile, which tells you the feature is missing. You add the feature and the module appears.

### No All Feature

There is deliberately no `all` feature. You cannot pull in the whole ecosystem with one word. This is a design choice, not an omission: the ecosystem is 37 packages, and a single switch for all of them would let one line download Stripe, image libraries, Excel, PDF tools, and everything else for an app that only wanted tokens.

Feature unification still applies the way Cargo always applies it. If one crate in your dependency tree enables `sanctum` and another enables `passport`, your build gets both. Unification only combines features somebody already requested. It never switches on a feature nobody asked for.

## The Modules

Every module, its feature, its crate, and its current version:

| Feature | Module | Crate | Version | What it does |
|---|---|---|---|---|
| `activitylog` | `activitylog` | `rupirate-activitylog` | 0.1.0 | Audit log of model changes with diffs |
| `analytics` | `analytics` | `rupirate-analytics` | 0.1.0 | Google Analytics 4 reporting |
| `backup` | `backup` | `rupirate-backup` | 0.1.0 | App and database backups to local disk |
| `browsershot` | `browsershot` | `rupirate-browsershot` | 0.1.0 | Headless-Chrome screenshots and PDFs via the Chrome CLI |
| `cashier` | `cashier` | `rupirate-cashier` | 0.3.0 | Subscriptions and billing over the Stripe HTTP API, plus verified Stripe webhooks |
| `crawler` | `crawler` | `rupirate-crawler` | 0.1.0 | A small web crawler: fetch pages, follow links, observe responses |
| `db_dumper` | `db_dumper` | `rupirate-db-dumper` | 0.1.0 | Dump MySQL, PostgreSQL, SQLite and MongoDB databases via their CLI tools |
| `dompdf` | `dompdf` | `rupirate-dompdf` | 0.1.0 | PDFs from HTML, rendered with printpdf, no browser and no Chrome |
| `excel` | `excel` | `rupirate-excel` | 0.1.0 | Spreadsheet import/export: XLSX/XLS/ODS/CSV/TSV read, XLSX/CSV/TSV write |
| `feed` | `feed` | `rupirate-feed` | 0.1.0 | RSS, Atom and JSON feeds |
| `holidays` | `holidays` | `rupirate-holidays` | 0.1.0 | Holiday calendars: country and year to holiday dates, regions, business days |
| `honeypot` | `honeypot` | `rupirate-honeypot` | 0.1.0 | Spam protection for forms with a honeypot field and a time check |
| `image` | `image` | `rupirate-image` | 0.1.0 | Image manipulation: read an image, chain operations, encode it |
| `image_optimizer` | `image_optimizer` | `rupirate-image-optimizer` | 0.1.0 | Optimize images via CLI tools (jpegoptim, pngquant, gifsicle, svgo) |
| `mailcoach_mailer` | `mailcoach_mailer` | `rupirate-mailcoach-mailer` | 0.1.0 | Transactional mail through Mailcoach |
| `mailcoach_sdk` | `mailcoach_sdk` | `rupirate-mailcoach-sdk` | 0.1.0 | Mailcoach API client |
| `medialibrary` | `medialibrary` | `rupirate-medialibrary` | 0.2.0 | Attach files and image conversions to models |
| `og_image` | `og_image` | `rupirate-og-image` | 0.1.0 | Open Graph images: 1200x630 social-share images, PNG or SVG |
| `opening_hours` | `opening_hours` | `rupirate-opening-hours` | 0.1.0 | Business opening-hours logic: is it open now, when does it open next |
| `passport` | `passport` | `rupirate-passport` | 0.2.0 | A full OAuth2 server: authorization codes (+PKCE), client credentials, refresh tokens, personal access tokens |
| `pdf` | `pdf` | `rupirate-pdf` | 0.1.0 | PDF from HTML, a view, or a URL via headless Chrome |
| `pdf_to_text` | `pdf_to_text` | `rupirate-pdf-to-text` | 0.1.0 | Extract plain text from PDF files |
| `period` | `period` | `rupirate-period` | 0.1.0 | Date periods and intervals: overlap, contains, boundaries |
| `permission` | `permission` | `rupirate-permission` | 0.3.0 | Database-backed roles and permissions with checks, route middleware, and audit logging |
| `response_cache` | `response_cache` | `rupirate-response-cache` | 0.1.0 | Full-page response caching for GET/HEAD responses |
| `robots_txt` | `robots_txt` | `rupirate-robots-txt` | 0.1.0 | Parse robots.txt, robots meta tags and X-Robots-Tag headers |
| `sanctum` | `sanctum` | `rupirate-sanctum` | 0.3.0 | API-token authentication: personal access tokens with abilities and expiry |
| `scramble` | `scramble` | `rupirate-scramble` | 0.1.0 | Auto-generated OpenAPI documentation from the route table |
| `settings` | `settings` | `rupirate-settings` | 0.1.0 | Typed, cached key-value settings backed by the database |
| `simple_excel` | `simple_excel` | `rupirate-simple-excel` | 0.1.0 | Simple spreadsheet read/write: CSV, XLSX, XLS, and ODS |
| `site_search` | `site_search` | `rupirate-site-search` | 0.1.0 | Site search: index pages and models in an in-memory inverted index |
| `sitemap` | `sitemap` | `rupirate-sitemap` | 0.1.0 | XML sitemaps: urlsets and sitemap indexes by hand or by crawling |
| `spatie_image` | `spatie_image` | `rupirate-spatie-image` | 0.1.0 | Image manipulation with a Spatie-style fluent API |
| `spreadsheet_ods` | `spreadsheet_ods` | `rupirate-spreadsheet-ods` | 0.1.0 | ODS spreadsheet read/write |
| `ssl_certificate` | `ssl_certificate` | `rupirate-ssl-certificate` | 0.1.0 | Fetch and validate SSL certificates for a host |
| `suspicious_login` | `suspicious_login` | `rupirate-suspicious-login` | 0.1.0 | Detect logins from new devices or locations |
| `tenancy` | `tenancy` | `rupirate-tenancy` | 0.4.0 | Multi-tenancy: tenant identification, per-tenant databases, cache/storage/queue scoping |

## Using a Module

You use a module the way the package's own documentation describes. The running example issues a token with sanctum. The config below is the same literal construction the sanctum crate's own tests use:

```rust
use rupirate::sanctum::{Sanctum, SanctumConfig};

let config = SanctumConfig {
    expiration_minutes: 0,
    refresh_last_used_at: true,
    stateful_domains: vec![],
    token_prefix: String::new(),
    routes: true,
    prefix: "sanctum".to_owned(),
    app_url: "https://app.example".to_owned(),
};
let sanctum = Sanctum::new(config);
assert_eq!(sanctum.config().prefix, "sanctum");
```

The result is a working `Sanctum` instance, built from the re-exported crate. The medialibrary half of the running example works the same way: enable the `medialibrary` feature, import from `rupirate::medialibrary`, and follow that crate's docs for attaching files to the post.

## Using Individual Crates Instead

You do not have to use the facade. Every package is still its own crate on crates.io, and you can depend on it directly:

```toml
[dependencies]
rupirate-sanctum = "0.3"
```

```rust
use rupirate_sanctum::Sanctum;
```

The result is the same code, reached by the direct path. Use the facade when you want one dependency for several packages. Use the individual crate when you want the smallest possible dependency list, or when you only need one package and prefer the shorter name. Both paths keep working, and you can mix them: when you depend on the facade from crates.io, the facade's dependency on a package and your direct dependency on the same package resolve to the same crate version, so there is no duplicate build. From a local path checkout this does not hold, because Cargo treats a path dependency and a registry dependency as different sources even at the same version.

## Versioning

The facade version is not the version of the packages inside it. The facade is 0.2.0. Inside it, sanctum is 0.3.0, tenancy is 0.4.0, passport and medialibrary are 0.2.0, and the rest are 0.1.0. The table in [The Modules](#the-modules) lists the current version of each one.

The facade depends on each package with a version range, not a pin. A patch release of a package (0.3.0 to 0.3.1) flows in without a new facade release, because the range accepts it. A minor bump (0.3.0 to 0.4.0) needs a new facade release, because the range no longer matches. When the facade ships a new version, its changelog lists which package versions it picks up.

## What Is Not Included

`rupirate-socialite` is not a module here. It was removed from the workspace because core OAuth login for Google, GitHub, and Microsoft is framework-provided, and the crate is not part of the kept set. It stays published as 0.2.2 on crates.io for existing users, but the facade does not re-export it. If you need it, depend on `rupirate-socialite` directly.

## Configuration

This crate has no configuration of its own and reads no env vars. Each package keeps its own env vars, listed in that package's documentation, and they apply when you enable its feature. There is nothing to configure on the facade itself: it has no config struct, no provider, and no migrations.

## Limitations

- No feature is enabled by default. A bare `rupirate = "0.2"` dependency gives you no package at all, and any `use rupirate::sanctum` fails to compile until you add the feature.
- There is no `all` feature. You enable each package by name.
- The facade adds no API of its own. Anything you cannot do through a package's own API, you cannot do through the facade either.
- Enabling a feature pulls in that package's own dependencies. Enabling `sanctum` also brings in the database backend it stores tokens in, and enabling `cashier` brings in the Stripe client.
- Docs.rs builds this crate with all features on, so its docs list every module. That build happens on docs.rs servers, not on your machine.
- The facade has never run in a real app. Its proofs are the per-feature compile checks and the doctest in `src/lib.rs`.

## License

MIT. See [LICENSE](LICENSE).
