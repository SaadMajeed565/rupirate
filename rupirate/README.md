# rupirate — Laravel Rust packages

Every Laravel Rust package we make lives here, under the `rupirate` name.
One directory per package, one crate per package, all in a single Cargo
workspace so they build and test together.

## Format — locked 2026-12-02

Rust-native, NOT the PHP Laravel package layout. The PHP research
(breakdown page: how-php-laravel-packages-are-built) informs ideas only —
provider as the single entry point, config as the API surface, one package
= one feature, semver + changelog, per-package tests. It does NOT set the
file layout: PHP's vendor:publish file-copying has no Rust equivalent —
views are embedded at compile time, config is discovered, migrations are
registered in code. Install stays two steps: crate + `with_providers`.

## Layout

```
rupirate/
├── Cargo.toml            # workspace root (members + shared version/edition/license)
├── README.md             # this file
└── rupirate-<name>/      # one package
    ├── Cargo.toml        # lib crate; laravel-rust with default-features = false
    ├── README.md         # install / usage / config options
    ├── CHANGELOG.md      # semver history, one entry per release
    ├── build.rs          # only if it ships migrations
    ├── src/
    │   ├── lib.rs        # modules + public re-exports, nothing else
    │   ├── provider.rs   # <Name>ServiceProvider: config / register / boot — thin
    │   ├── config.rs     # #[derive(Section)] config, #[env(...)] fields
    │   ├── commands.rs   # #[command("...")] functions
    │   ├── http.rs       # handlers + routes
    │   ├── services/     # the real logic, framework-free
    │   └── models.rs     # only if it touches the database
    ├── resources/views/  # embedded templates (laravel::embed!), namespaced
    ├── database/migrations/  # if the package ships migrations (+ build.rs watcher)
    └── tests/package.rs  # integration tests on a minimal test app
```

## Packages

Planned (from the most-used-packages shortlist, 2026-12-02 — candidates,
not started; the user picks the order):
- **rupirate-excel** — spreadsheet import/export (maatwebsite/excel)
- **rupirate-passport** — full OAuth2 server (laravel/passport)
- **rupirate-cashier** — Stripe/Paddle subscriptions (laravel/cashier)
- **rupirate-image** — fluent image manipulation, framework-free core with an opt-in Laravel Rust provider (intervention/image and Spatie Image shapes in one crate)
- **rupirate-scramble** — auto OpenAPI docs (dedoc/scramble)
- **rupirate-tenancy** — multi-tenancy (stancl/tenancy)
- **rupirate-settings** — typed DB-backed settings (spatie/laravel-settings)

Also planned — Spatie's already-ported packages, rebuilt under rupirate
(our own implementations, alongside Spatie's official Rust crates):

Laravel Rust family:
- **rupirate-medialibrary** — attach files & image conversions to models (Spatie Media Library)
- **rupirate-permission** — roles & permissions (Spatie Permission)
- **rupirate-activitylog** — audit log of model changes (Spatie Activitylog)
- **rupirate-analytics** — analytics (Spatie Analytics)
- **rupirate-backup** — app + DB backup (Spatie Backup)
- **rupirate-feed** — RSS/Atom/JSON feeds (Spatie Feed)
- **rupirate-mailcoach-sdk** — Mailcoach API client (Spatie Mailcoach SDK)
- **rupirate-pdf** — PDF from HTML via Chrome or printpdf engine features (Spatie PDF + barryvdh/laravel-dompdf, merged)
- **rupirate-response-cache** — full-page response cache (Spatie Response Cache)
- **rupirate-site-search** — site search (Spatie Site Search)
- **rupirate-sitemap** — XML sitemaps (Spatie Sitemap)
- **rupirate-suspicious-login** — suspicious-login detection (Spatie Suspicious Login)

Framework-agnostic Rust crates (plain Rust libraries, not Laravel packages):
- **rupirate-browsershot**, **rupirate-crawler**, **rupirate-db-dumper**, **rupirate-holidays**, **rupirate-opening-hours**, **rupirate-pdf-to-text**, **rupirate-period**, **rupirate-robots-txt**, **rupirate-ssl-certificate**
- One package for one purpose (unified-merge program, facade 0.5.0): 56 packages + facade. The 11 merged-away crates (socialite-providers, mailcoach-mailer, spreadsheet-ods, webhook-client, webhook-server, dompdf, horizon, honeypot, translatable, image-optimizer, og-image) live under `deprecation/` as final deprecation releases, not workspace members; yank after the ~90-day grace window on the user's word. `rupirate-sanctum` was removed from the facade in 0.7.0, superseded by Laravel Rust 0.6+ framework personal access tokens and SPA session auth; its 0.8.0 release is a final pointer deprecation with the migration guide, yanked after the same grace window on the user's word.

## Rules (from the Laravel Rust docs)

- A package is a plain library crate depending on `laravel-rust` with
  **default features OFF** — otherwise it forces Inertia and MiniJinja
  onto every app that installs it. Enable `inertia` / `minijinja` /
  `database` only if the package actually uses them.
- The service provider is the entry point: `config` sets defaults,
  `register` binds services/routes/views/commands, `boot` validates at
  startup. Packages **cannot** register auth guards.
- Config: a public `Section` struct, loaded with
  `config.discover(env!("CARGO_CRATE_NAME"), env)`. Apps override it later.
- Views: embed with `laravel::embed!("resources/views")`, register under a
  namespace; apps override a view at `resources/views/vendor/<ns>/`.
- Migrations: register with `app.migrations().add(laravel::db::migrations!(...))`
  and add a `build.rs` with `cargo::rerun-if-changed=database/migrations`.
- Installing a package is two steps: add the crate to `Cargo.toml`
  **and** register its provider in `src/app.rs` via `with_providers`.
  Adding the crate alone wires in nothing.

## Rules (locked structure, 2026-12-02)

- **Provider stays thin.** It only wires things up. All real logic lives
  in services, so a package is testable without booting the framework.
- **One package, one job.** If it grows a second job, split it.
- **Config is the API surface.** Every knob goes in the Section struct
  with an env default, so the app can tune the package without touching
  its code.
- **Start flat, grow folders only when it hurts.** rupirate-period is flat and that's fine. A package earns a `services/` or `http/` folder when it
  has enough in it to need one.
- **Folders follow requirements.** `commands.rs`, `models.rs`, `http.rs`
  start as files. When a package has enough commands, models, or handlers
  to need it, they become `commands/`, `models/`, `http/` directories —
  same for anything else the package needs. Nothing is forced into folders
  up front, and nothing is forbidden from becoming one.
- **Every package ships tests, a README, and a CHANGELOG.** No exceptions.

## Adding a package

```bash
cargo new --lib rupirate-<name>
# add it to `members` in the workspace Cargo.toml
# copy src/provider.rs + src/config.rs from rupirate-period as a starting point
```

## Build & test

```bash
cargo build            # whole workspace
cargo test -p rupirate-period
cargo test             # everything
```

## Reference

Full framework reference: `~/workspace/laravel-rust/REFERENCE.md`
(3,667 lines, all 22 docs sections, read 2026-12-02).

PHP package-building breakdown: `how-php-laravel-packages-are-built`
(research only — ideas, not layout).
