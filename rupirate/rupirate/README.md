# rupirate

[![crates.io](https://img.shields.io/crates/v/rupirate.svg)](https://crates.io/crates/rupirate)
[![downloads](https://img.shields.io/crates/d/rupirate.svg)](https://crates.io/crates/rupirate)
[![license](https://img.shields.io/crates/l/rupirate.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/LICENSE)
[![docs.rs](https://docs.rs/rupirate/badge.svg)](https://docs.rs/rupirate)

One dependency for the whole rupirate ecosystem: 56 native Rust packages for Laravel Rust, covering auth, billing, permissions, media, tenancy, PDFs, spreadsheets, and more.

rupirate is the front door to the rupirate packages. It re-exports every package as a module, so you write `rupirate::permission` instead of depending on `rupirate-permission` directly. Each package sits behind its own feature, so you only download and compile what you enable. A feature you do not enable is not downloaded, not compiled, and not in your binary. The facade is the recommended way to start a new app; the individual crates stay for apps that want the smallest possible dependency list.

## Features

- One dependency for all 56 rupirate packages, each behind its own feature.
- `rupirate::permission`, `rupirate::passport`, and the rest resolve to the real crates.
- Nothing enabled by default, so a bare dependency costs nothing.
- No `all` feature, so nothing can pull in the whole ecosystem by accident.
- Each package feature maps to exactly one crate, and the feature name is the package name with `-` turned into `_`. Forwarding features (`socialite_discord`, `pdf_printpdf`, `captcha_honeypot`, and the rest) enable a package plus one of its own opt-in drivers or engines.
- Version ranges, not pins: a patch release of a package flows in without a new facade release, while a minor bump needs one.
- Individual crates keep working directly, so existing code does not change.
- Docs.rs lists every module, so the whole ecosystem is discoverable in one place.
- A dependency manager ships in the crate: `cargo install rupirate --features cli`, then `cargo rupirate add permission`, `list`, `update`, `outdated`, `doctor`.

## Installation

Add the crate from crates.io, with the features you need. Nothing is enabled by default, and there is no `all` feature:

```toml
[dependencies]
rupirate = { version = "0.7.0", features = ["permission", "medialibrary"] }
```

## Quick Start

```toml
[dependencies]
rupirate = { version = "0.7.0", features = ["permission"] }
```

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

The `permission` module is `rupirate-permission` itself, re-exported, so its API and docs are the ones in that crate. Add another feature to use another package the same way.

## The Command

Manage packages with commands instead of editing `Cargo.toml` by hand:

```bash
cargo install rupirate --features cli
cargo rupirate add permission medialibrary
cargo rupirate list
cargo rupirate outdated
cargo rupirate doctor
```

`add`/`install`, `remove`/`uninstall`, `update`, `info`, `search`, and `init` round out the set; `--dry-run`, `--offline`, and `--json` apply where they make sense. Versions default to the latest lines, and you can set a chosen version manually: `cargo rupirate update permission` updates one package, `cargo rupirate update permission --to 0.5.1` pins or downgrades it, and `cargo rupirate add permission --version 0.5.1` installs at that version. The full command reference is in the documentation.

## Configuration

This crate has no configuration of its own: no config struct, no provider, no migrations. The command reads one env var:

| Env var | Default | Description |
|---|---|---|
| `RUPIRATE_OFFLINE` | _(unset)_ | Set to skip crates.io lookups, the same as `--offline` |

Each package keeps its own env vars, listed in that package's documentation, and they apply when you enable its feature.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/DOCUMENTATION.md) for the full guide: every module with its feature, crate, and version, forwarding features, the `cargo rupirate` command reference including manual version control, and the removed-name survivor pointers.

## Limitations

- No feature is enabled by default: a bare `rupirate = "0.7.0"` dependency gives you no package at all.
- There is no `all` feature: you enable each package by name.
- Social login is one module: `socialite` is the OAuth login API with redirect and callback routes (Google, GitHub, Microsoft from the framework, plus Facebook, which lives only there), and the extra drivers (Discord, GitLab, LinkedIn, Spotify, Twitch, Bitbucket) are forwarding features such as `socialite_discord`. One package for one purpose: the eleven crates that duplicated a survivor (dompdf, honeypot, horizon, image-optimizer, mailcoach-mailer, og-image, socialite-providers, spreadsheet-ods, translatable, webhook-client, webhook-server) were merged into their survivors and removed in 0.5.0; the migration table is in the documentation, and `cargo rupirate` names the survivor when you ask for a removed package. `sanctum` was removed in 0.7.0 for the same reason one level up: Laravel Rust 0.6+ framework personal access tokens and SPA session auth supersede `rupirate-sanctum`, whose 0.8.0 release is a final pointer deprecation with no API. Abilities become framework scopes, and stored tokens cannot migrate, so every holder must be reissued a framework token; `cargo rupirate add sanctum` and `doctor` point at that migration.
- The facade version (0.7.0) is not the version of the packages inside it: tenancy is 0.8.0, cashier, excel, image and permission are 0.7.0, mailcoach-sdk, medialibrary, passport, pdf and socialite are 0.6.0, ten packages are 0.5.0, and the rest are on their 0.4.x, 0.3.x or 0.2.x lines. The 47 framework-pinning packages require Laravel Rust 0.7. `fortify` is 0.4.0, the breaking thin-shrink: framework two-factor, password confirmation, and login throttling replace fortify's removed duplicates, enrolled users must re-enroll, and registration, one-time login codes, enumeration-safe reset/verification, distributed budgets, and fail-closed gates remain.
- Enabling a feature pulls in that package's own dependencies: enabling `cashier` also brings in the Stripe client.
- Docs.rs builds this crate with all features on, so its docs list every module.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/LICENSE).
