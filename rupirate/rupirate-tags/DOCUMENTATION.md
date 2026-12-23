# rupirate-tags

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Names and Slugs](#names-and-slugs)
- [Tag Types](#tag-types)
- [Ordering](#ordering)
- [Querying by Tag](#querying-by-tag)
- [Managing Tags and Types](#managing-tags-and-types)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Tags](#tags)
  - [Query, Types, and Helpers](#query-types-and-helpers)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Tags gives any model typed, ordered tags: a post tagged `rust` and `laravel-rust` under no type, and `tutorial` under the `category` type. Tags attach polymorphically, so posts, videos, and users share one pair of tables.

The core pieces are `Tags` (attach, detach, sync, and read), `Subject` (what a tag attaches to), `TaggedQuery` (subject lookup by tag), and `TagTypes` (namespace administration). The `Taggable` trait puts the same operations on your model.

The running example is a blog post. Every section uses it.

Examples use the facade paths (`rupirate::tags::`). If you installed the crate directly, swap the prefix for `rupirate_tags::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["tags"] }
```

```bash
# Or with cargo:
cargo add rupirate --features tags
```

Examples use the facade paths (`rupirate::tags::`). If you installed the crate directly, use `rupirate_tags::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-tags = "0.2.0"
```


Register the provider in your application, then run the migrations:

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

The provider registers the `Tags`, `TagTypes`, and `TaggedQuery` services and adds the `tags` and `taggables` tables to your migrations. It registers no routes: tag endpoints, and who may call them, belong to your application.

## Getting Started

`src/tags.rs` holds the `Tags` service, and `src/tag.rs` holds `Subject`, what a tag attaches to. Build the subject from server-side data (the model being shown), never from a type name the request supplied:

```rust
use rupirate::tags::{Subject, Tags};

let tags = Tags::new();
let post = Subject::new("post", post_id)?;

tags.attach(&post, &["Rust", "Laravel Rust"], None).await?;
let held = tags.tags_for(&post, None).await?;
```

Attaching creates tags that do not exist yet. Attaching a tag the post already holds is a no-op, and its position does not move.

Replace, remove, and toggle:

```rust
tags.sync(&post, &["Rust"], None).await?;      // exactly this set, in this order
tags.detach(&post, &["Rust", "missing"], None).await?; // missing names are ignored
tags.toggle(&post, "rust", None).await?;       // attach when absent, detach when held
tags.has(&post, "rust", None).await?;
```

A model can carry the same operations through the `Taggable` trait in `src/taggable.rs`. Implement one method naming its subject:

```rust
impl Taggable for Post {
    fn tag_subject(&self) -> TagsResult<Subject> {
        Subject::new("post", self.id)
    }
}

post.attach_tags(&["rust"], None).await?;
post.sync_tags(&["rust"], Some("category")).await?;
let held = post.tags(None).await?;
```

The trait methods use a default `Tags` service. Inject `Tags` when you need configured caps or a configured default type.

A comma-separated field value parses into attachable names with `parse_tag_list`:

```rust
let names = parse_tag_list("rust, Laravel Rust,, rust", 100, 100)?;
```

## Names and Slugs

A tag's identity is its slug within its type. Names are trimmed, whitespace collapses to one space, accents fold, and the slug comes from the framework's own slug conversion:

```rust
tags.attach(&post, &["Rust Lang"], None).await?;
tags.attach(&post, &["rust-lang"], None).await?; // the same tag
tags.attach(&post, &["café"], None).await?;
tags.attach(&post, &["cafe"], None).await?;      // also the same tag
```

The first display name written wins, so the post above shows `Rust Lang` and `café`. A name that slugifies to nothing (punctuation or emoji only), carries control characters, or passes the name cap is refused with a typed error, and a batch with one bad name attaches nothing.

**Note:** Slug identity means names that differ only in punctuation merge: `C++` and `C` are one tag. That is why renaming into a taken slug is refused rather than merged silently.

## Tag Types

`src/types.rs` holds `TagTypes`, the namespace side. Every `Tags` method takes an optional type: `None` means the configured default type, `Some("")` means the untyped namespace explicitly, and `Some("category")` names a namespace.

```rust
tags.attach(&post, &["Rust"], Some("category")).await?;
tags.attach(&post, &["Rust"], Some("skill")).await?;
tags.sync(&post, &["Go"], Some("skill")).await?; // category is untouched
```

The same slug in two types is two tags. Syncing, detaching, counting, and querying one type never touch another, so a request that can name a type still cannot reach across namespaces it was not given.

A type is a short lowercase token such as `category` or `skill-level`. Input is trimmed and lowercased; anything else is refused before it reaches a query.

List the namespaces and how much each holds:

```rust
let types = TagTypes::new();
for summary in types.list().await? {
    // summary.tag_type, summary.tags, summary.attachments
}
```

## Ordering

Tags carry a position per subject and type. Attach appends after the current tags of that type, sync renumbers from 1 in the order given, and `tags_for` returns position order:

```rust
tags.sync(&post, &["beta", "alpha"], None).await?;
let held = tags.tags_for(&post, None).await?; // [beta, alpha]
```

`all_tags_for` returns every type at once, ordered by type, then position. Separately, each tag has an `order_column` for display order among its type, used by `Tags::all` and `TagTypes::tags`:

```rust
tags.set_order(tag_id, -1).await?;
let cloud = tags.all(None, 100, 0).await?; // order_column, then slug
```

## Querying by Tag

`src/query.rs` holds `TaggedQuery`, subject lookup by tag. Name the subject type once, from server-side data, then ask by tag names:

```rust
let query = TaggedQuery::new("post")?;
let any = query.ids_with_any(&["rust", "php"], None).await?;
let all = query.ids_with_all(&["rust", "databases"], None).await?;
let tagged = query.ids_tagged(Some("category")).await?;
```

| Method | Returns |
| --- | --- |
| `ids_with_any(names, type)` | Ids carrying any of the tags |
| `ids_with_all(names, type)` | Ids carrying every one of the tags |
| `ids_tagged(type)` | Ids carrying at least one tag of the type |
| `count_with_any(names, type)` | How many ids `ids_with_any` would return |

Ids come back ascending, at most 10,000 per call, ready to feed into your own model query. Names naming no tag match nothing and are never created by a lookup. An empty name list is refused, because it would match nothing and almost certainly means a caller bug.

**Warning:** Lookup cannot enumerate untagged rows. This package does not know your model table, so an untagged queue is your listing minus `ids_tagged`.

## Managing Tags and Types

Find, create, rename, and delete individual tags:

```rust
let tag = tags.find_or_create("rust", Some("skill")).await?;
tags.rename(tag.id, "Rust Lang").await?; // slug follows; subjects keep the tag
tags.delete(tag.id).await?;              // pivots go with it
```

Renaming into a slug another tag of the same type holds is refused with `SlugTaken`. Merge explicitly: attach the target tag to the source tag's subjects, then delete the source.

Rename or delete a whole namespace:

```rust
types.rename_type("skill", "expertise").await?;
types.delete_type("expertise").await?;
```

Renaming a type is refused when a slug exists in both types, because the rename would collide two tags into one identity. Deleting a type deletes its tags and every pivot pointing at them, in one transaction.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `TAGS_MAX_NAME_CHARS` | `100` | Longest tag name accepted, in characters. Clamped to `1..=255`. |
| `TAGS_MAX_PER_SUBJECT` | `100` | Most tags of one type one subject may hold. Clamped to `1..=1000`. |
| `TAGS_DEFAULT_TYPE` | (empty) | Type used when a call names no type. Empty means the untyped namespace. |

The caps bound what one request can store. A batch larger than the per-subject cap is refused before anything is created, and a refused attach leaves no orphan tags behind.

## API Reference

### Tags

The main service (`src/tags.rs`). Every method takes an optional type: `None` means the configured default type, `Some("")` the untyped namespace, `Some("category")` a named namespace.

| Method | What it does |
|---|---|
| `attach(subject, names, type)` | Attach tags by name, creating them on first use. Re-attaching is a no-op. |
| `detach(subject, names, type)` | Remove the named tags. Missing names are ignored. |
| `detach_all(subject, type)` | Remove every tag of the type from the subject. |
| `sync(subject, names, type)` | Make the subject hold exactly this set, in this order. |
| `toggle(subject, name, type)` | Attach when absent, detach when held. |
| `tags_for(subject, type)` | The subject's tags of the type, in position order. |
| `all_tags_for(subject)` | Every type at once, ordered by type, then position. |
| `has(subject, name, type)` / `count_for(subject, type)` | Membership and count checks. |
| `find(name, type)` / `find_or_create(name, type)` | Look a tag up by name, creating it when asked. |
| `all(type, limit, offset)` | Tags of a type in display order, paged. |
| `rename(id, new_name)` | Rename a tag. The slug follows; subjects keep the tag. |
| `set_order(id, order)` | Set a tag's display order within its type. |
| `delete(id)` | Delete a tag and its pivots. |

Builders: `new()`, `from_config(&config)`, `max_name_chars(n)`, `max_tags_per_subject(n)`, `default_type(name)`.

### Query, Types, and Helpers

| Type | What it does |
|---|---|
| `TaggedQuery::new(subject_type)` | Subject lookup by tag: `ids_with_any`, `ids_with_all`, `ids_tagged`, `count_with_any`. |
| `TagTypes` | Namespace administration: `list`, `count`, `tags`, `rename_type`, `delete_type`. |
| `Subject::new(kind, id)` | What a tag attaches to. Build it from server-side data. |
| `Taggable` | Model trait. Implement `tag_subject()`, then call `attach_tags`, `sync_tags`, `detach_tags`, and `tags` on the model. |
| `parse_tag_list(input, max_names, max_chars)` | Parse a comma-separated field value into attachable names. |
| `slugify(name)` / `normalize_name(name)` / `normalize_type(type)` | The normalization rules, exposed for your own validation. |
| `TagsError` / `TagsResult<T>` | The typed error and result every operation returns. |
| `MAX_TAGGED_IDS` | The most subject ids one lookup returns: 10,000. |

## Limitations

- Tag names are plain text. Per-locale tag names are a translatable field on your own model, not this package.
- Subject ids are integers. A model with UUID keys needs an integer surrogate in its `Subject`.
- Lookup returns subject ids, not models, and cannot enumerate untagged rows.
- The per-subject cap is checked before writing. Two attaches racing at the cap can both land on databases without serializable isolation; the unique pivot index still prevents duplicate attachments, and a racing attach of the same tag may fail once and succeed on retry as a no-op.
- There are no foreign keys: deleting a subject row does not delete its pivots. Detach on delete, or clean `taggables` by subject type in a job.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-tags/LICENSE).
