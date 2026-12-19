# rupirate

[![crates.io](https://img.shields.io/crates/v/rupirate.svg)](https://crates.io/crates/rupirate)
[![downloads](https://img.shields.io/crates/d/rupirate.svg)](https://crates.io/crates/rupirate)
[![license](https://img.shields.io/crates/l/rupirate.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/LICENSE)
[![docs.rs](https://docs.rs/rupirate/badge.svg)](https://docs.rs/rupirate)

One dependency for the whole rupirate ecosystem: 57 native Rust packages for Laravel Rust, covering auth, billing, permissions, media, tenancy, PDFs, spreadsheets, and more.

rupirate is the front door to the rupirate packages. It re-exports every package as a module, so you write `rupirate::sanctum` instead of depending on `rupirate-sanctum` directly. Each package sits behind its own feature, so you only download and compile what you enable. A feature you do not enable is not downloaded, not compiled, and not in your binary. The facade is the recommended way to start a new app; the individual crates stay for apps that want the smallest possible dependency list.

## Features

- One dependency for all 57 rupirate packages, each behind its own feature.
- `rupirate::sanctum`, `rupirate::passport`, and the rest resolve to the real crates.
- Nothing enabled by default, so a bare dependency costs nothing.
- No `all` feature, so nothing can pull in the whole ecosystem by accident.
- Each package feature maps to exactly one crate, and the feature name is the package name with `-` turned into `_`. Forwarding features (`socialite_discord`, `pdf_printpdf`, `captcha_honeypot`, and the rest) enable a package plus one of its own opt-in drivers or engines.
- Version ranges, not pins: a patch release of a package flows in without a new facade release, while a minor bump needs one.
- Individual crates keep working directly, so existing code does not change.
- Docs.rs lists every module, so the whole ecosystem is discoverable in one place.
- A dependency manager ships in the crate: `cargo install rupirate --features cli`, then `cargo rupirate add sanctum`, `list`, `update`, `outdated`, `doctor`.

## Installation

Add the crate from crates.io, with the features you need. Nothing is enabled by default, and there is no `all` feature:

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["sanctum", "medialibrary"] }
```

## Quick Start

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["sanctum"] }
```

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
```

The `sanctum` module is `rupirate-sanctum` itself, re-exported, so its API and docs are the ones in that crate. Add another feature to use another package the same way.

## The Command

Manage packages with commands instead of editing `Cargo.toml` by hand:

```bash
cargo install rupirate --features cli
cargo rupirate add sanctum medialibrary
cargo rupirate list
cargo rupirate outdated
cargo rupirate doctor
```

`add`/`install`, `remove`/`uninstall`, `update`, `info`, `search`, and `init` round out the set; `--dry-run`, `--offline`, and `--json` apply where they make sense. Versions default to the latest lines, and you can set a chosen version manually: `cargo rupirate update sanctum` updates one package, `cargo rupirate update sanctum --to 0.3.1` pins or downgrades it, and `cargo rupirate add sanctum --version 0.3.1` installs at that version. The full command reference is in the documentation.

## Configuration

This crate has no configuration of its own: no config struct, no provider, no migrations. The command reads one env var:

| Env var | Default | Description |
|---|---|---|
| `RUPIRATE_OFFLINE` | _(unset)_ | Set to skip crates.io lookups, the same as `--offline` |

Each package keeps its own env vars, listed in that package's documentation, and they apply when you enable its feature.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/DOCUMENTATION.md) for the full guide: every module with its feature, crate, and version, forwarding features, the `cargo rupirate` command reference including manual version control, and the removed-name survivor pointers.

## Limitations

- No feature is enabled by default: a bare `rupirate = "0.5.1"` dependency gives you no package at all.
- There is no `all` feature: you enable each package by name.
- Social login is one module: `socialite` is the OAuth login API with redirect and callback routes (Google, GitHub, Microsoft from the framework, plus Facebook, which lives only there), and the extra drivers (Discord, GitLab, LinkedIn, Spotify, Twitch, Bitbucket) are forwarding features such as `socialite_discord`. One package for one purpose: the eleven crates that duplicated a survivor (dompdf, honeypot, horizon, image-optimizer, mailcoach-mailer, og-image, socialite-providers, spreadsheet-ods, translatable, webhook-client, webhook-server) were merged into their survivors and removed in 0.5.0; the migration table is in the documentation, and `cargo rupirate` names the survivor when you ask for a removed package.
- The facade version (0.5.0) is not the version of the packages inside it: tenancy is 0.6.0, cashier, excel, image, permission and sanctum are 0.5.0, mailcoach-sdk, medialibrary, passport, pdf and socialite are 0.4.0, ten packages are 0.3.0, and the rest are on their 0.2.x or 0.1.x lines.
- Enabling a feature pulls in that package's own dependencies: enabling `sanctum` also brings in the database backend it stores tokens in.
- Docs.rs builds this crate with all features on, so its docs list every module.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/LICENSE).
