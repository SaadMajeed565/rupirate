# rupirate-tags

[![crates.io](https://img.shields.io/crates/v/rupirate-tags.svg)](https://crates.io/crates/rupirate-tags)
[![downloads](https://img.shields.io/crates/d/rupirate-tags.svg)](https://crates.io/crates/rupirate-tags)
[![license](https://img.shields.io/crates/l/rupirate-tags.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tags/LICENSE)
[![docs.rs](https://docs.rs/rupirate-tags/badge.svg)](https://docs.rs/rupirate-tags)

Typed, ordered tags for any model in Laravel Rust. Attach tags to any model by name, in type namespaces (`category`, `skill`) that never leak into each other, and query subjects by tag. A tag's identity is its slug within its type, so `Rust Lang` and `rust-lang` are one tag.

## Features

- Attach, detach, sync, and toggle tags by name; tags are created on first use and attaching twice is a no-op.
- Type namespaces: the same slug in two types is two tags, and syncing one type leaves the others untouched.
- Position order per subject and type, so a post's tags render in the order you attached or synced them.
- Subject lookup by tag: `ids_with_any` and `ids_with_all` return ids for your own model query.
- Normalization with accent folding (`café` is `cafe`), strict type tokens, and caps on name length and tags per subject.
- Namespace administration: list types with counts, rename or delete a whole type, rename and reorder tags.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["tags"] }
```

```bash
# Or with cargo:
cargo add rupirate --features tags
```

Examples use the facade paths (`rupirate::tags::`). If you installed the crate directly, use `rupirate_tags::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-tags = "0.1.1"
```


Register the provider, then run the migrations:

```rust
use laravel::Application;
use rupirate::tags::TagsServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(TagsServiceProvider);
});
```

```bash
laravel migrate
```

## Quick Start

Attach tags to a post by name, read them back in position order, and find every post carrying a tag:

```rust
use rupirate::tags::{Subject, Tags, TaggedQuery, TagsResult};

async fn tag_post(post_id: i64) -> TagsResult<Vec<i64>> {
    let tags = Tags::new();
    let post = Subject::new("post", post_id)?;

    tags.attach(&post, &["Rust", "Laravel Rust"], None).await?;
    tags.sync(&post, &["Rust"], Some("category")).await?;

    let held = tags.tags_for(&post, None).await?; // [Rust, Laravel Rust]
    assert_eq!(held.len(), 2);

    let rusty = TaggedQuery::new("post")?
        .ids_with_any(&["rust"], None)
        .await?;
    Ok(rusty)
}
```

A model can implement `Taggable` (one method naming its subject) and call `post.attach_tags(&["rust"], None).await?` instead.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `TAGS_MAX_NAME_CHARS` | `100` | Longest tag name accepted, in characters. Clamped to `1..=255`. |
| `TAGS_MAX_PER_SUBJECT` | `100` | Most tags of one type one subject may hold. Clamped to `1..=1000`. |
| `TAGS_DEFAULT_TYPE` | (empty) | Type used when a call names no type. Empty means the untyped namespace. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tags/DOCUMENTATION.md) for the full guide: names and slugs, types, ordering, querying by tag, and namespace administration.

## Limitations

- Tag names are plain text. Per-locale tag names are a translatable field on your own model, not this package.
- Subject ids are integers. A model with UUID keys needs an integer surrogate in its `Subject`.
- Lookup returns subject ids, not models, and cannot enumerate untagged rows: it does not know your model table.
- The per-subject cap is checked before writing; two attaches racing at the cap can both land on databases without serializable isolation.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tags/LICENSE).
