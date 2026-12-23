# rupirate-sluggable

[![crates.io](https://img.shields.io/crates/v/rupirate-sluggable.svg)](https://crates.io/crates/rupirate-sluggable)
[![downloads](https://img.shields.io/crates/d/rupirate-sluggable.svg)](https://crates.io/crates/rupirate-sluggable)
[![license](https://img.shields.io/crates/l/rupirate-sluggable.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sluggable/LICENSE)
[![docs.rs](https://docs.rs/rupirate-sluggable/badge.svg)](https://docs.rs/rupirate-sluggable)

Sluggable generates unique URL slugs from model fields when a model is saved. A model declares where its slug comes from and where it goes, and every create gets a unique slug: a post titled `Hello World` gets `hello-world`, and the next one gets `hello-world-2`. Updates keep the URL stable unless you switch regeneration on, so editing a title never breaks a link by surprise. Reserved route words such as `admin` and `login` are refused and suffixed, and accents are transliterated, so `café` becomes `cafe`.

## Features

- Slugs generated on create from one or more source columns, or from a callback over the pending values.
- Uniqueness with `-2`, `-3` suffixes, optionally scoped per tenant, category, or locale with `SlugScope`.
- Reserved route words (`admin`, `login`, `api`, and friends) refused and suffixed; add or allow your own.
- Regenerate-on-update, prevent-overwrite, do-not-generate-on-create, skip conditions, and duplicate slugs, per model.
- Accents transliterated, maximum length with the suffix counted inside the cap, and `-`, `_`, or `.` separators.
- A slug you set yourself is kept as typed and only made unique; clearing a slug regenerates it.
- `find_by_slug` lookups, route binding by slug with `{post:slug}`, and a `Slugs` service for previews and imports.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["sluggable"] }
```

```bash
cargo add rupirate --features sluggable
```

Or install the crate directly:

```toml
[dependencies]
rupirate-sluggable = "0.2.0"
```

Examples use the facade paths (`rupirate::sluggable::`). If you installed the crate directly, use `rupirate_sluggable::` instead.

Register the provider:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::sluggable::SluggableServiceProvider);
});
```

The provider registers the `Slugs` service. Models need no registration; their options run from their own hooks. Add a unique index on the slug column (and any scope columns) in your migration. Uniqueness is checked before the write, so the index is what turns a racing duplicate into an error instead of a second row with the same slug.

## Quick Start

Declare the model with `#[model(hooks)]`, implement `Sluggable` with its options, and call the options from `Hooks`:

```rust
use laravel::model::{model, Changes, Column, Draft, Hooks};
use rupirate::sluggable::{SlugOptions, Sluggable};

#[model(hooks)]
pub struct Post {
    pub id: i64,
    pub title: String,
    pub slug: String,
}

impl Sluggable for Post {
    type Destination = Column<Post, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Post::slug).generate_slugs_from(Post::title)
    }
}

impl Hooks for Post {
    async fn creating(post: &mut Draft<Self>) -> laravel::Result<()> {
        Post::slug_creating(post).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}
```

You create posts as usual, without mentioning the slug. A post titled `"Hello World"` gets the slug `"hello-world"`; the next one gets `"hello-world-2"`. Bind routes by slug with `route.get("/posts/{post:slug}", show_post)`, and an unknown slug answers 404 before your handler runs.

## Configuration

These settings build the injected `Slugs` service. A model's `SlugOptions` carry their own settings and do not read this configuration.

| Env var | Default | Description |
|---|---|---|
| `SLUGGABLE_SEPARATOR` | `-` | Separator joining slug words: `-`, `_`, or `.`. |
| `SLUGGABLE_MAX_LENGTH` | `250` | Maximum slug length in characters. `0` means the default cap (250), never unlimited. |
| `SLUGGABLE_TRANSLITERATE` | `true` | Transliterate accents to ASCII. |
| `SLUGGABLE_RESERVED_DEFAULTS` | `true` | Refuse the default reserved route words. |
| `SLUGGABLE_RESERVED` | empty | Extra reserved words, comma-separated. |

An invalid separator fails the boot with a clear message, instead of producing broken URLs at request time.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sluggable/DOCUMENTATION.md) for the full guide: source columns and callbacks, uniqueness scopes, reserved words, update rules, and route binding.

## Limitations

- Uniqueness is check-then-write. Two racing creates can pick the same candidate, so keep a unique index on the slug column; the loser then fails instead of duplicating, and a retry picks the next suffix.
- Writes through a query (`insert`, `upsert`, mass update) run no model hooks, so they generate no slugs. Use the `Slugs` service for those rows.
- There is no per-language transliteration option. One ASCII conversion serves every language.
- A custom slug you set yourself is kept as typed, so it can contain characters a generated slug never would. Validate it yourself when it comes from user input.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sluggable/LICENSE).
