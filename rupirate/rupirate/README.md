# rupirate

One dependency for the whole rupirate ecosystem: native Rust ports of the Laravel PHP packages for Laravel Rust.

## What it is

rupirate is the front door to the rupirate packages. It re-exports every package as a module, so you write `rupirate::sanctum` instead of depending on `rupirate-sanctum` directly. Each package sits behind its own feature, so you only download and compile what you enable. A feature you do not enable is not downloaded, not compiled, and not in your binary. The facade is the recommended way to start a new app; the individual crates stay for apps that want the smallest possible dependency list. This crate is not affiliated with Laravel or Taylor Otwell.

## Features

- One dependency for all 38 rupirate packages, each behind its own feature.
- `rupirate::sanctum`, `rupirate::passport`, and the rest resolve to the real crates.
- Nothing enabled by default, so a bare dependency costs nothing.
- No `all` feature, so nothing can pull in the whole ecosystem by accident.
- Each feature maps to exactly one crate, so the feature name is the package name with `-` turned into `_`.
- Version ranges, not pins: a patch release of a package flows in without a new facade release, while a minor bump needs one.
- Individual crates keep working directly, so existing code does not change.
- Docs.rs lists every module, so the whole ecosystem is discoverable in one place.

## Installation

Add the crate from crates.io, with the features you need:

```toml
[dependencies]
rupirate = { version = "0.3.1", features = ["sanctum", "medialibrary"] }
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate = { path = "../rupirate", features = ["sanctum"] }
```

## Quick Start

```toml
[dependencies]
rupirate = { version = "0.3.1", features = ["sanctum"] }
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

## Configuration

This crate has no configuration of its own and reads no env vars. Each package keeps its own env vars, listed in that package's documentation, and they apply when you enable its feature.

## Documentation

Full guide: [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/DOCUMENTATION.md)

The guide lists every module, its feature, its crate, and its version.

## Limitations

- No feature is enabled by default: a bare `rupirate = "0.3.1"` dependency gives you no package at all.
- There is no `all` feature: you enable each package by name.
- The `socialite` feature resolves from crates.io (`rupirate-socialite` 0.2.2), not from the workspace checkout, so a path checkout of the repo still fetches it from the registry.
- The facade version (0.3.1) is not the version of the packages inside it: sanctum, cashier and permission are 0.4.1, tenancy is 0.5.1, passport and medialibrary are 0.3.1, socialite is 0.2.2, eighteen packages are 0.2.1, and the rest are 0.1.5 (spreadsheet-ods is 0.1.6).
- Enabling a feature pulls in that package's own dependencies: enabling `sanctum` also brings in the database backend it stores tokens in.
- Docs.rs builds this crate with all features on, so its docs list every module.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate/LICENSE).
