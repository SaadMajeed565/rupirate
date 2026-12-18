# rupirate-sluggable

Unique URL slugs generated from model fields on save, for Laravel Rust.

A model declares where its slug comes from and where it goes, and every create gets a unique slug (`hello-world`, `hello-world-2`, ...). Updates keep the URL stable unless you switch regeneration on. It is a port of `spatie/laravel-sluggable` for Laravel PHP, rebuilt natively in Rust on Laravel Rust's model hooks. It is not affiliated with Spatie or Laravel.

## Features

- Slugs generated on create from one or more source columns, or from a callback over the pending values.
- Uniqueness with `-2`, `-3` suffixes, optionally scoped per tenant, category, or locale with `SlugScope`.
- Reserved route words (`admin`, `login`, `api`, ...) are refused and suffixed; add or allow your own.
- Regenerate-on-update, prevent-overwrite, do-not-generate-on-create, skip conditions, and duplicate slugs, per model.
- Accents transliterated (`café` becomes `cafe`), maximum length with the suffix counted inside the cap, `-`, `_`, or `.` separators.
- A slug you set yourself is kept as typed and only made unique; clearing a slug regenerates it.
- `find_by_slug` lookups, route binding by slug with `{post:slug}`, and a `Slugs` service for previews and imports.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["sluggable"] }
```

```bash
# Or with cargo:
cargo add rupirate --features sluggable
```

Examples use the facade paths (`rupirate::sluggable::`). If you installed the crate directly, use `rupirate_sluggable::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-sluggable = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-sluggable = { path = "../rupirate-sluggable" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::sluggable::SluggableServiceProvider);
})
```

Add a unique index on the slug column (and any scope columns) in your migration. Uniqueness is checked before the write, so the index is what turns a racing duplicate into an error instead of a second row with the same slug.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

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

// Creating a post titled "Hello World" gives it the slug
// "hello-world"; the next one gets "hello-world-2".
// Bind routes by slug: route.get("/posts/{post:slug}", show);
```

## Configuration

These settings build the injected `Slugs` service. A model's `SlugOptions` carry their own settings and do not read this configuration.

| Env | Default | Meaning |
|---|---|---|
| `SLUGGABLE_SEPARATOR` | `-` | Separator joining slug words: `-`, `_`, or `.` |
| `SLUGGABLE_MAX_LENGTH` | `250` | Maximum slug length in characters (`0` means no cap) |
| `SLUGGABLE_TRANSLITERATE` | `true` | Transliterate accents to ASCII |
| `SLUGGABLE_RESERVED_DEFAULTS` | `true` | Refuse the default reserved route words |
| `SLUGGABLE_RESERVED` | _(empty)_ | Extra reserved words, comma-separated |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sluggable/DOCUMENTATION.md) for the full guide: source columns and callbacks, uniqueness scopes, reserved words, update rules, and route binding.

## Limitations

- Uniqueness is check-then-write. Two racing creates can pick the same candidate, so keep a unique index on the slug column; the loser then fails instead of duplicating.
- Writes through a query (`insert`, `upsert`, mass update) run no model hooks in Laravel Rust, so they generate no slugs. Use the `Slugs` service for those rows.
- There is no per-language transliteration option. Transliteration uses the framework's ASCII conversion for every language.
- Slugs are unique per table (or per scope). Two models sharing one table need one slug space, which the table already gives them.

## License

MIT
