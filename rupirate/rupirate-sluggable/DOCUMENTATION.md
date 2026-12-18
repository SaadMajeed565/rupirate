# rupirate-sluggable

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Source Columns](#source-columns)
  - [Several Source Columns](#several-source-columns)
  - [A Custom Source Callback](#a-custom-source-callback)
  - [Nullable Columns](#nullable-columns)
- [Uniqueness](#uniqueness)
  - [Suffixes](#suffixes)
  - [Scoped Uniqueness](#scoped-uniqueness)
  - [Allowing Duplicates](#allowing-duplicates)
  - [The Unique Index](#the-unique-index)
- [Reserved Words](#reserved-words)
- [When Slugs Are Generated](#when-slugs-are-generated)
  - [On Create](#on-create)
  - [On Update](#on-update)
  - [Preventing Overwrites](#preventing-overwrites)
  - [Skipping Generation](#skipping-generation)
  - [Forcing Generation](#forcing-generation)
  - [Setting a Slug Yourself](#setting-a-slug-yourself)
- [Shaping the Slug](#shaping-the-slug)
  - [Separator](#separator)
  - [Maximum Length](#maximum-length)
  - [Transliteration](#transliteration)
  - [Empty Sources and Fallbacks](#empty-sources-and-fallbacks)
- [Finding Models by Slug](#finding-models-by-slug)
  - [Route Binding](#route-binding)
- [The Slugs Service](#the-slugs-service)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You give a model a slug column, and the package fills it in when the model is saved. A post titled `Hello World` gets the slug `hello-world`. The next post with that title gets `hello-world-2`, so every slug is unique and safe to put in a URL.

The core pieces are short. `Sluggable` is the trait your model implements. `SlugOptions` holds the model's rules: source columns, destination column, separator, reserved words, and when generation runs. `SlugScope` limits uniqueness to part of a table, such as one tenant. `ReservedWords` lists the slugs that are never handed out. `Slugs` is a service that slugifies and uniquifies outside a model save, for previews and imports.

The running example in this guide is a blog `Post` with a `title` and a `slug`. Every example slugs the post from its title, so you can follow one model through every option.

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

The provider registers the `Slugs` service. Models need no registration; their options run from their own hooks.

Add the slug column and a unique index in your migration:

```rust
table.string("slug").unique();
```

The index matters. Uniqueness is checked before the write, so two racing creates can pick the same candidate; the index turns the loser into an error instead of a duplicate slug. When you scope uniqueness, index the scope columns together with the slug.

## Getting Started

Declare the model with `#[model(hooks)]`, implement `Sluggable` with its options, and call the options from `Hooks`. The source for these pieces is `src/sluggable.rs` and `src/options.rs`.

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

You create posts as usual, without mentioning the slug:

```rust
let post = create!(Post {
    title: "Hello World".to_string()
})
.await?;

assert_eq!(post.slug, "hello-world");
```

The defaults do the rest: unique suffixes, reserved route words refused, accents transliterated, 250 characters at most, and no regeneration on update.

## Source Columns

### Several Source Columns

Call `generate_slugs_from` once per source column. The values join with a space in call order:

```rust
fn slug_options() -> SlugOptions<Self, Self::Destination> {
    SlugOptions::create(Author::slug)
        .generate_slugs_from(Author::first_name)
        .generate_slugs_from(Author::last_name)
}
```

An author named Ada Lovelace gets the slug `ada-lovelace`. A source column a create does not set contributes nothing.

### A Custom Source Callback

Use `generate_slugs_using` when the source is computed rather than read from columns. The callback receives the pending values, so the same code works on create and on update:

```rust
SlugOptions::create(Post::slug).generate_slugs_using(|fields| {
    format!(
        "{} {}",
        fields.get(Post::title).unwrap_or_default(),
        fields.get(Post::subtitle).unwrap_or_default(),
    )
})
```

The callback replaces the source columns. With regeneration on update switched on, the slug regenerates on every update, because the package cannot tell which columns the callback read.

### Nullable Columns

The destination and the sources may be `Option<String>` columns. Use a nullable destination when a missing slug must differ from an empty one:

```rust
impl Sluggable for Page {
    type Destination = Column<Page, Option<String>>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Page::slug).generate_slugs_from(Page::title)
    }
}
```

A nullable source that is `None` contributes nothing to the slug.

## Uniqueness

### Suffixes

When a slug is taken, generation appends a number: `hello-world`, `hello-world-2`, `hello-world-3`. The suffix uses your separator, so with `_` you get `hello_world_2`. On update, the model's own row never collides with itself.

Generation tries at most 1,000 candidates and then fails the save with a clear error. A table with a thousand rows fighting over one slug has a data problem, and a loud failure beats an endless scan.

### Scoped Uniqueness

Scope uniqueness when the same slug may exist once per tenant, category, or locale. The source for scopes is `src/scope.rs`.

```rust
use rupirate::sluggable::SlugScope;

SlugOptions::create(Post::slug)
    .generate_slugs_from(Post::title)
    .unique_within(SlugScope::by(Post::tenant_id))
```

`SlugScope::by` reads the value from the row being saved, so each tenant gets its own slug space. The create must set that column; a scope column missing from the create fails the save rather than silently checking the whole table.

Pin a column to a fixed value with `where_eq`, and combine rules with `and_by` and `and_where_eq`:

```rust
SlugScope::by(Post::tenant_id).and_where_eq(Post::locale, "en".to_string())
```

Scope columns come from typed model columns and are checked against the model's columns before any query runs. Scope values are bound as query parameters, never spliced into SQL.

### Allowing Duplicates

Turn uniqueness off when duplicates are fine:

```rust
SlugOptions::create(Note::slug)
    .generate_slugs_from(Note::title)
    .allow_duplicate_slugs()
```

Reserved words are still refused and suffixed, even with duplicates allowed.

### The Unique Index

> [!WARNING]
> Uniqueness is a check before the write, not a lock. Two creates racing with the same title can both see `hello-world` as free. Keep a unique index on the slug column (plus any scope columns) so the loser fails with a database error instead of storing a duplicate. Retry the create and it picks the next suffix.

## Reserved Words

Some slugs collide with routes your application already owns. By default, words such as `admin`, `login`, `logout`, `register`, `api`, `dashboard`, `settings`, and `search` are reserved. A reserved word counts as taken, so a post titled `Admin` gets `admin-2`.

The check runs on the finished slug, so case and punctuation cannot bypass it: `ADMIN`, `Admin!`, and ` admin ` all land on `admin` and are refused. Reserved words are slugified with your separator first, so with a `_` separator the default `robots.txt` reserves `robotstxt`, the form a post titled "Robots.txt" would actually get with that separator.

Reserve your own words on top of the defaults. Each word is slugified first:

```rust
SlugOptions::create(Post::slug)
    .generate_slugs_from(Post::title)
    .reserve(["Admin Panel", "checkout"])
```

This reserves `admin-panel` and `checkout`. Allow a default word back when you want to hand it out, such as `about` for a page:

```rust
.allow_reserved("about")
```

Replace the whole set with `reserved_words`, for example `ReservedWords::none()` to reserve nothing. The source is `src/reserved.rs`.

## When Slugs Are Generated

### On Create

Slugs generate on create by default. Switch that off when the slug is always set by hand:

```rust
.do_not_generate_slugs_on_create()
```

A slug set on the create itself is still made unique and checked against reserved words. The switch stops generation from the source, never the safety checks on a slug you set yourself.

### On Update

Updates do not regenerate the slug by default, so editing a title keeps the URL stable. Switch regeneration on when the slug should follow the source:

```rust
.generate_slugs_on_update()
```

The slug then regenerates when a source column changed, and only then. An update that touches other columns keeps the slug. `do_not_generate_slugs_on_update` states the default explicitly.

Clearing the slug on an update always regenerates it from the current source, whichever way the switch is set:

```rust
update!(post { slug: "".to_string() }).await?;
// post.slug is regenerated from post.title
```

### Preventing Overwrites

`prevent_overwrite` skips generation whenever the destination already carries a value, even when the source changed and regeneration is on:

```rust
.prevent_overwrite()
.generate_slugs_on_update()
```

A slug you set yourself in the same save is still made unique. For a nullable destination, `Some("")` counts as a value worth protecting; for a `String` destination, an empty slug counts as missing.

### Skipping Generation

Skip generation for saves in a particular state, such as unpublished drafts:

```rust
.skip_generate_when(|fields| {
    fields.get(Post::status).as_deref() == Some("draft")
})
```

The callback sees the pending values on create and on update. A slug set explicitly in a skipped save is left exactly as typed, with no uniqueness check.

### Forcing Generation

Call `generate_slug` to regenerate a model's slug on demand, bypassing the create and update switches, `prevent_overwrite`, and the skip callback:

```rust
let slug = post.generate_slug().await?;
update!(post { slug }).await?;
```

The model is not saved for you; persist it with the normal update API.

### Setting a Slug Yourself

Set the slug on a create or an update and it is kept exactly as typed, including case and punctuation. Only uniqueness and reserved words apply, so a second `My Custom Slug` becomes `My Custom Slug-2`, and `admin` becomes `admin-2`. Reserved words are refused case-insensitively, so `ADMIN` becomes `ADMIN-2` rather than slipping past the check.

## Shaping the Slug

The text rules live in `src/slugifier.rs`. The slug itself comes from the framework's `Str::slug_with`, so a slug here reads the same as a slug anywhere else in Laravel Rust: words join with the separator, `@` becomes `at`, and other punctuation is dropped.

### Separator

Join words with `_` or `.` instead of `-`:

```rust
.using_separator("_")
```

Any other separator fails validation, because a separator such as `/` or a space would break the URL the slug lives in. The uniqueness suffix uses the same separator.

### Maximum Length

Cap the slug length, suffix included:

```rust
.slugs_should_be_no_longer_than(50)
```

The default cap is 250 characters, and `0` means no cap. A long slug is cut at a word boundary when one is near the end, so words are not sliced in half. When a suffix is needed, the base is shortened to fit, so a finished slug never exceeds the cap.

### Transliteration

Accents transliterate to ASCII by default, so `Café Über` becomes `cafe-uber`. The framework slug keeps accents, so the package runs the framework's ASCII conversion first, matching upstream PHP `Str::slug`.

Keep the letters as they are with:

```rust
.without_transliteration()
```

`Café Über` then becomes `café-über`. There is no per-language option; one ASCII conversion serves every language.

### Empty Sources and Fallbacks

A source with no letters or digits, such as a title of `!!!`, slugifies to nothing. The slug then falls back to the model's morph name, so a post gets `post`, then `post-2`. A slug is never empty.

Set your own fallback, or fail the save instead:

```rust
.fallback_slug("untitled")
// or
.no_fallback()
```

The fallback is slugified and made unique like any slug.

## Finding Models by Slug

Look a model up by slug anywhere:

```rust
let post = Post::find_by_slug("hello-world").await?;
let post = Post::find_by_slug_or_fail("hello-world").await?;
```

`find_by_slug` returns `None` when there is no match. `find_by_slug_or_fail` fails with a 404-style error. `post.current_slug()` reads the slug on a model you already have.

### Route Binding

Route model binding by slug is built into Laravel Rust. Name the field in the route pattern:

```rust
route.get("/posts/{post:slug}", show_post);

async fn show_post(post: Post) -> Response {
    Response::new(post.title)
}
```

A request for `/posts/hello-world` finds the post by slug, and an unknown slug answers 404 before your handler runs.

## The Slugs Service

Inject `Slugs` when you need a slug outside a model save: a preview in an admin form, a slug for an imported row, a check before offering a custom slug. The source is `src/slugs.rs`.

```rust
use laravel::container::Inject;
use rupirate::sluggable::Slugs;

async fn preview(slugs: Inject<Slugs>) -> laravel::Result<String> {
    let base = slugs.slugify("Hello World")?;
    slugs.unique::<Post>(&base, "slug", None).await
}
```

`slugify` applies the configured separator, length cap, and transliteration. `unique` returns the first free form of a base slug for a model's column, refusing reserved words; pass the model's key as the third argument to ignore its own row on update. The column name must be a real column of the model, and an empty base is refused.

The service reads the package configuration. Model options carry their own settings, so two models can slugify differently while the service keeps one application-wide default.

## Configuration

These settings build the injected `Slugs` service. A model's `SlugOptions` do not read them. The source is `src/config.rs`.

| Env | Default | Meaning |
|---|---|---|
| `SLUGGABLE_SEPARATOR` | `-` | Separator joining slug words: `-`, `_`, or `.` |
| `SLUGGABLE_MAX_LENGTH` | `250` | Maximum slug length in characters (`0` means no cap) |
| `SLUGGABLE_TRANSLITERATE` | `true` | Transliterate accents to ASCII |
| `SLUGGABLE_RESERVED_DEFAULTS` | `true` | Refuse the default reserved route words |
| `SLUGGABLE_RESERVED` | _(empty)_ | Extra reserved words, comma-separated, slugified before reserving |

An invalid separator fails the boot with a clear message, instead of producing broken URLs at request time.

## Limitations

- Uniqueness is check-then-write. Two racing creates can pick the same candidate, so keep a unique index on the slug column (and scope columns); the loser then fails instead of duplicating, and a retry picks the next suffix.
- Writes through a query (`insert`, `upsert`, mass update) run no model hooks in Laravel Rust, so they generate no slugs. Use the `Slugs` service for those rows.
- There is no per-language transliteration option. One ASCII conversion serves every language, and text it cannot transliterate, such as some scripts, may slugify to the fallback.
- Reserved words and uniqueness are checked on the finished slug. A custom slug you set yourself is kept as typed, so it can contain characters a generated slug never would; validate it yourself when it comes from user input.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sluggable/LICENSE).
