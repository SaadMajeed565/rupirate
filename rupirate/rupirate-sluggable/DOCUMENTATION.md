# rupirate-sluggable

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Source Columns](#source-columns)
  - [Several source columns](#several-source-columns)
  - [A custom source callback](#a-custom-source-callback)
  - [Nullable columns](#nullable-columns)
- [Uniqueness](#uniqueness)
  - [Suffixes](#suffixes)
  - [Scoped uniqueness](#scoped-uniqueness)
  - [Allowing duplicates](#allowing-duplicates)
  - [The unique index](#the-unique-index)
- [Reserved Words](#reserved-words)
- [When Slugs Are Generated](#when-slugs-are-generated)
  - [On create](#on-create)
  - [On update](#on-update)
  - [Preventing overwrites](#preventing-overwrites)
  - [Skipping generation](#skipping-generation)
  - [Forcing generation](#forcing-generation)
  - [Setting a slug yourself](#setting-a-slug-yourself)
- [Shaping the Slug](#shaping-the-slug)
  - [Separator](#separator)
  - [Maximum length](#maximum-length)
  - [Transliteration](#transliteration)
  - [Empty sources and fallbacks](#empty-sources-and-fallbacks)
- [Finding Models by Slug](#finding-models-by-slug)
  - [Route binding](#route-binding)
- [The Slugs Service](#the-slugs-service)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [SlugOptions methods](#slugoptions-methods)
  - [Sluggable methods](#sluggable-methods)
  - [Slugs methods](#slugs-methods)
- [Troubleshooting](#troubleshooting)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Sluggable fills in a model's slug column when the model is saved. A post titled `Hello World` gets the slug `hello-world`. The next post with that title gets `hello-world-2`, so every slug is unique and safe to put in a URL.

The core pieces are:

- **`Sluggable`** (`src/sluggable.rs`) is the trait your model implements. It carries the hooks entry points and the by-slug lookups.
- **`SlugOptions`** (`src/options.rs`) holds the model's rules: source columns, destination column, separator, reserved words, and when generation runs.
- **`SlugScope`** (`src/scope.rs`) limits uniqueness to part of a table, such as one tenant.
- **`ReservedWords`** (`src/reserved.rs`) lists the slugs that are never handed out.
- **`Slugifier`** (`src/slugifier.rs`) holds the text rules: separator, length cap, transliteration.
- **`Slugs`** (`src/slugs.rs`) is a service that slugifies and uniquifies outside a model save, for previews and imports.

This guide uses one example throughout: a blog `Post` with a `title` and a `slug`, slugged from its title. Variants that need extra columns define their own small model where they appear.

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

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::sluggable::SluggableServiceProvider);
});
```

The provider registers the `Slugs` service from the package configuration, and validates that configuration at boot. Models need no registration: a model implements `Sluggable` and calls its options from its own `Hooks`, which the framework already runs on every create and update. The package ships no migrations. Your model's migration owns the slug column.

Add the slug column and a unique index in your migration:

```rust
table.string("slug").unique();
```

The index matters. Uniqueness is checked before the write, so two racing creates can pick the same candidate; the index turns the loser into an error instead of a duplicate slug. When you scope uniqueness, index the scope columns together with the slug.

## Getting Started

Declare the model with `#[model(hooks)]`, implement `Sluggable` with its options, and call the options from `Hooks`. The source for these pieces is `src/sluggable.rs` and `src/options.rs`:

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
use laravel::model::create;

pub async fn first_post() -> laravel::Result<String> {
    let post = create!(Post {
        title: "Hello World".to_string()
    })
    .await?;
    Ok(post.slug)
}
```

This returns `"hello-world"`. The defaults do the rest: unique suffixes, reserved route words refused, accents transliterated, 250 characters at most, and no regeneration on update.

## Source Columns

### Several source columns

Call `generate_slugs_from` once per source column. The values join with a space in call order:

```rust
use laravel::model::{model, Changes, Column, Draft, Hooks};
use rupirate::sluggable::{SlugOptions, Sluggable};

#[model(hooks)]
pub struct Author {
    pub id: i64,
    pub first_name: String,
    pub last_name: String,
    pub slug: String,
}

impl Sluggable for Author {
    type Destination = Column<Author, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Author::slug)
            .generate_slugs_from(Author::first_name)
            .generate_slugs_from(Author::last_name)
    }
}

impl Hooks for Author {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        Author::slug_creating(draft).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}
```

An author named Ada Lovelace gets the slug `ada-lovelace`. A source column a create does not set contributes nothing. 
### A custom source callback

Use `generate_slugs_using` when the source is computed rather than read from columns. The callback receives the pending values, so the same code works on create and on update:

```rust
use laravel::model::{model, Changes, Column, Draft, Hooks};
use rupirate::sluggable::{SlugOptions, Sluggable};

#[model(hooks)]
pub struct Article {
    pub id: i64,
    pub title: String,
    pub subtitle: String,
    pub slug: String,
}

impl Sluggable for Article {
    type Destination = Column<Article, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Article::slug).generate_slugs_using(|fields| {
            format!(
                "{} {}",
                fields.get(Article::title).unwrap_or_default(),
                fields.get(Article::subtitle).unwrap_or_default(),
            )
        })
    }
}

impl Hooks for Article {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        Article::slug_creating(draft).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}
```

The callback replaces the source columns. With regeneration on update switched on, the slug regenerates on every update, because the package cannot tell which columns the callback read.

### Nullable columns

The destination and the sources may be `Option<String>` columns. Use a nullable destination when a missing slug must differ from an empty one:

```rust
use laravel::model::{model, Changes, Column, Draft, Hooks};
use rupirate::sluggable::{SlugOptions, Sluggable};

#[model(hooks)]
pub struct Page {
    pub id: i64,
    pub title: String,
    pub slug: Option<String>,
}

impl Sluggable for Page {
    type Destination = Column<Page, Option<String>>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Page::slug).generate_slugs_from(Page::title)
    }
}

impl Hooks for Page {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        Page::slug_creating(draft).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}
```

A nullable source that is `None` contributes nothing to the slug.

## Uniqueness

### Suffixes

When a slug is taken, generation appends a number: `hello-world`, `hello-world-2`, `hello-world-3`. The suffix uses your separator, so with `_` you get `hello_world_2`. On update, the model's own row never collides with itself.

Generation tries at most 1,000 candidates (`MAX_UNIQUE_ATTEMPTS`) and then fails the save with a clear error. A table with a thousand rows fighting over one slug has a data problem, and a loud failure beats an endless scan.

### Scoped uniqueness

Scope uniqueness when the same slug may exist once per tenant, category, or locale. The source for scopes is `src/scope.rs`:

```rust
use laravel::model::{model, Changes, Column, Draft, Hooks};
use rupirate::sluggable::{SlugOptions, SlugScope, Sluggable};

#[model(hooks)]
pub struct TenantPost {
    pub id: i64,
    pub tenant_id: i64,
    pub locale: String,
    pub title: String,
    pub slug: String,
}

impl Sluggable for TenantPost {
    type Destination = Column<TenantPost, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(TenantPost::slug)
            .generate_slugs_from(TenantPost::title)
            .unique_within(
                SlugScope::by(TenantPost::tenant_id)
                    .and_where_eq(TenantPost::locale, "en".to_string()),
            )
    }
}

impl Hooks for TenantPost {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        TenantPost::slug_creating(draft).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}
```

`SlugScope::by` reads the value from the row being saved, so each tenant gets its own slug space. The create must set that column; a scope column missing from the create fails the save rather than silently checking the whole table. `where_eq` pins a column to a fixed value, and `and_by` and `and_where_eq` combine rules.

Scope columns come from typed model columns and are checked against the model's columns before any query runs. Scope values are bound as query parameters, never spliced into SQL. Pair a scope with a unique index on the scope columns plus the slug column.

### Allowing duplicates

Turn uniqueness off when duplicates are fine:

```rust
use laravel::model::{model, Changes, Column, Draft, Hooks};
use rupirate::sluggable::{SlugOptions, Sluggable};

#[model(hooks)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub slug: String,
}

impl Sluggable for Note {
    type Destination = Column<Note, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Note::slug)
            .generate_slugs_from(Note::title)
            .allow_duplicate_slugs()
    }
}

impl Hooks for Note {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        Note::slug_creating(draft).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}
```

Reserved words are still refused and suffixed, even with duplicates allowed.

### The unique index

**Warning:** Uniqueness is a check before the write, not a lock. Two creates racing with the same title can both see `hello-world` as free. Keep a unique index on the slug column (plus any scope columns) so the loser fails with a database error instead of storing a duplicate. Retry the create and it picks the next suffix.

## Reserved Words

Some slugs collide with routes your application already owns. By default, words such as `admin`, `login`, `logout`, `register`, `api`, `dashboard`, `settings`, and `search` are reserved. A reserved word counts as taken, so a post titled `Admin` gets `admin-2`. The full default list is in `src/reserved.rs`.

The check runs on the finished slug, so case and punctuation cannot bypass it: `ADMIN`, `Admin!`, and ` admin ` all land on `admin` and are refused. Reserved words are slugified with your separator first, so with a `_` separator the default `robots.txt` reserves `robotstxt`, the form a post titled "Robots.txt" would actually get with that separator.

Reserve your own words on top of the defaults, allow a default word back, or replace the whole set:

```rust
use laravel::model::Column;
use rupirate::sluggable::{ReservedWords, SlugOptions};

pub fn reserved_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .reserve(["Admin Panel", "checkout"])
        .allow_reserved("about")
}

pub fn no_reserved_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .reserved_words(ReservedWords::none())
}
```

`reserve` slugifies each word first, so this reserves `admin-panel` and `checkout`. `allow_reserved("about")` hands `about` back out, for a page that owns that URL. `ReservedWords::none()` reserves nothing, and `ReservedWords::defaults()` is the built-in set. Call order does not matter: extra words are slugified with the separator the options end up with.

## When Slugs Are Generated

Each switch below is a `SlugOptions` builder method. The examples return the options for the running `Post` model; in your app they sit inside `slug_options()`.

### On create

Slugs generate on create by default. Switch that off when the slug is always set by hand:

```rust
use laravel::model::Column;
use rupirate::sluggable::SlugOptions;

pub fn manual_slug_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .do_not_generate_slugs_on_create()
}
```

A slug set on the create itself is still made unique and checked against reserved words. The switch stops generation from the source, never the safety checks on a slug you set yourself.

### On update

Updates do not regenerate the slug by default, so editing a title keeps the URL stable. Switch regeneration on when the slug should follow the source:

```rust
use laravel::model::Column;
use rupirate::sluggable::SlugOptions;

pub fn regenerating_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .generate_slugs_on_update()
}
```

The slug then regenerates when a source column changed, and only then. An update that touches other columns keeps the slug. `do_not_generate_slugs_on_update` states the default explicitly.

Clearing the slug on an update always regenerates it from the current source, whichever way the switch is set:

```rust
use laravel::model::update;

pub async fn clear_slug(mut post: Post) -> laravel::Result<String> {
    update!(post { slug: "".to_string() }).await?;
    Ok(post.slug)
}
```

### Preventing overwrites

`prevent_overwrite` skips generation whenever the destination already carries a value, even when the source changed and regeneration is on:

```rust
use laravel::model::Column;
use rupirate::sluggable::SlugOptions;

pub fn protected_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .prevent_overwrite()
        .generate_slugs_on_update()
}
```

A slug you set yourself in the same save is still made unique. For a nullable destination, `Some("")` counts as a value worth protecting; for a `String` destination, an empty slug counts as missing.

### Skipping generation

Skip generation for saves in a particular state, such as unpublished drafts. The callback sees the pending values on create and on update:

```rust
use laravel::model::{model, Changes, Column, Draft, Hooks};
use rupirate::sluggable::{SlugOptions, Sluggable};

#[model(hooks)]
pub struct DraftPost {
    pub id: i64,
    pub title: String,
    pub status: String,
    pub slug: String,
}

impl Sluggable for DraftPost {
    type Destination = Column<DraftPost, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(DraftPost::slug)
            .generate_slugs_from(DraftPost::title)
            .skip_generate_when(|fields| {
                fields.get(DraftPost::status).as_deref() == Some("draft")
            })
    }
}

impl Hooks for DraftPost {
    async fn creating(draft: &mut Draft<Self>) -> laravel::Result<()> {
        DraftPost::slug_creating(draft).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}
```

A slug set explicitly in a skipped save is left exactly as typed, with no uniqueness check.

### Forcing generation

Call `generate_slug` to regenerate a model's slug on demand, bypassing the create and update switches, `prevent_overwrite`, and the skip callback:

```rust
use laravel::model::update;
use rupirate::sluggable::Sluggable;

pub async fn regenerate(mut post: Post) -> laravel::Result<String> {
    let slug = post.generate_slug().await?;
    update!(post { slug }).await?;
    Ok(post.slug)
}
```

The model is not saved for you; persist it with the normal update API, as here.

### Setting a slug yourself

Set the slug on a create or an update and it is kept exactly as typed, including case. Whitespace and URL punctuation (`&`, `=`, `;`, `:`, `@`, brackets, and friends) are refused. Only uniqueness and reserved words apply, so a second `MyCustomSlug` becomes `MyCustomSlug-2`, and `admin` becomes `admin-2`. Reserved words are refused case-insensitively, so `ADMIN` becomes `ADMIN-2` rather than slipping past the check.

## Shaping the Slug

The text rules live in `src/slugifier.rs`. The slug itself comes from the framework's `Str::slug_with`, so a slug here reads the same as a slug anywhere else in Laravel Rust: words join with the separator, `@` becomes `at`, and other punctuation is dropped.

### Separator

Join words with `_` or `.` instead of `-`:

```rust
use laravel::model::Column;
use rupirate::sluggable::SlugOptions;

pub fn underscore_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .using_separator("_")
}
```

Any other separator fails validation, because a separator such as `/` or a space would break the URL the slug lives in. The uniqueness suffix uses the same separator, so the second `hello_world` is `hello_world_2`.

### Maximum length

Cap the slug length, suffix included:

```rust
use laravel::model::Column;
use rupirate::sluggable::SlugOptions;

pub fn short_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .slugs_should_be_no_longer_than(50)
}
```

The default cap is 250 characters (`DEFAULT_MAX_LENGTH`), and `0` means the default cap (250), never unlimited. A long slug is cut at a word boundary when one is near the end, so words are not sliced in half. When a suffix is needed, the base is shortened to fit, so a finished slug never exceeds the cap.

### Transliteration

Accents transliterate to ASCII by default, so `Café Über` becomes `cafe-uber`. The package runs the framework's ASCII conversion before slugifying. Keep the letters as they are with `without_transliteration`:

```rust
use laravel::model::Column;
use rupirate::sluggable::SlugOptions;

pub fn accented_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .without_transliteration()
}
```

`Café Über` then becomes `café-über`. There is no per-language option; one ASCII conversion serves every language.

### Empty sources and fallbacks

A source with no letters or digits, such as a title of `!!!`, slugifies to nothing. The slug then falls back to the model's morph name, so a post gets `post`, then `post-2`. A slug is never empty.

Set your own fallback, or fail the save instead:

```rust
use laravel::model::Column;
use rupirate::sluggable::SlugOptions;

pub fn fallback_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .fallback_slug("untitled")
}

pub fn strict_options() -> SlugOptions<Post, Column<Post, String>> {
    SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .no_fallback()
}
```

The fallback is slugified and made unique like any slug.

## Finding Models by Slug

Look a model up by slug anywhere:

```rust
use rupirate::sluggable::Sluggable;

pub async fn find_post() -> laravel::Result<String> {
    let post = Post::find_by_slug("hello-world").await?;
    let required = Post::find_by_slug_or_fail("hello-world").await?;
    Ok(format!("{:?} {}", post.map(|p| p.slug), required.current_slug().unwrap_or_default()))
}
```

`find_by_slug` returns `None` when there is no match. `find_by_slug_or_fail` fails with a 404-style error. `post.current_slug()` reads the slug on a model you already have.

### Route binding

Route model binding by slug is built into Laravel Rust. Name the field in the route pattern:

```rust
use laravel::http::Response;
use laravel::routing::Router;

pub fn routes(route: &mut Router) {
    route.get("/posts/{post:slug}", show_post);
}

async fn show_post(post: Post) -> Response {
    Response::new(post.title)
}
```

A request for `/posts/hello-world` finds the post by slug, and an unknown slug answers 404 before your handler runs.

## The Slugs Service

Inject `Slugs` when you need a slug outside a model save: a preview in an admin form, a slug for an imported row, a check before offering a custom slug. The source is `src/slugs.rs`:

```rust
use laravel::container::Inject;
use rupirate::sluggable::Slugs;

pub async fn preview(slugs: Inject<Slugs>) -> laravel::Result<String> {
    let base = slugs.slugify("Hello World")?;
    slugs.unique::<Post>(&base, "slug", None).await
}
```

`slugify` applies the configured separator, length cap, and transliteration. `unique` returns the first free form of a base slug for a model's column, refusing reserved words; pass the model's key as the third argument to ignore its own row on update. The column name must be a real column of the model, and an empty base is refused. `is_reserved(slug)` checks one slug against the reserved set.

The service reads the package configuration. Model options carry their own settings, so two models can slugify differently while the service keeps one application-wide default. You can also build the service yourself with `Slugs::new(slugifier, reserved)` or `Slugs::from_config(&config)`.

## Configuration

These settings build the injected `Slugs` service. A model's `SlugOptions` do not read them. The source is `src/config.rs`.

| Setting | Env var | Default | What it does |
|---|---|---|---|
| `separator` | `SLUGGABLE_SEPARATOR` | `-` | Separator joining slug words: `-`, `_`, or `.`. |
| `max_length` | `SLUGGABLE_MAX_LENGTH` | `250` | Maximum slug length in characters. `0` means the default cap (250), never unlimited. |
| `transliterate` | `SLUGGABLE_TRANSLITERATE` | `true` | Transliterate accents to ASCII. |
| `reserved_defaults` | `SLUGGABLE_RESERVED_DEFAULTS` | `true` | Refuse the default reserved route words. |
| `reserved` | `SLUGGABLE_RESERVED` | empty | Extra reserved words, comma-separated, slugified before reserving. |

An invalid separator fails the boot with a clear message, instead of producing broken URLs at request time.

## API Reference

### SlugOptions methods

| Method | What it does |
|---|---|
| `SlugOptions::create(destination)` | Slug rules saving to a destination column, such as `Post::slug`. |
| `generate_slugs_from(column)` | Generate from a source column. Call once per column. |
| `generate_slugs_using(callback)` | Generate from a callback over the pending values. |
| `using_separator(separator)` | Join words with `-`, `_`, or `.`. |
| `slugs_should_be_no_longer_than(n)` | Cap the slug at `n` characters, suffix included. `0` means the default cap (250), never unlimited. |
| `without_transliteration()` | Keep accents instead of converting them to ASCII. |
| `allow_duplicate_slugs()` | No uniqueness check and no suffixes. Reserved words still apply. |
| `prevent_overwrite()` | Never overwrite a slug that is already there. |
| `do_not_generate_slugs_on_create()` | Do not generate on create. A hand-set slug is still checked. |
| `generate_slugs_on_update()` | Regenerate on update when a source column changed. |
| `do_not_generate_slugs_on_update()` | The default, stated explicitly. |
| `skip_generate_when(callback)` | Skip generation for saves where the callback returns true. |
| `reserved_words(reserved)` | Replace the reserved set. |
| `reserve(words)` | Reserve extra words on top of the defaults. |
| `allow_reserved(word)` | Stop reserving one word. |
| `unique_within(scope)` | Make slugs unique only within a `SlugScope`. |
| `fallback_slug(fallback)` | Slug source used when the real source slugifies to nothing. |
| `no_fallback()` | Fail the save when the source slugifies to nothing. |
| `validate()` | Check the options now, to fail at boot instead of on save. |

### Sluggable methods

| Method | What it does |
|---|---|
| `slug_options()` | The model's slug rules. The one method you implement. |
| `Post::slug_creating(draft)` | Generate the slug for a create. Call from `Hooks::creating`. |
| `post.slug_updating(changes)` | Maintain the slug for an update. Call from `Hooks::updating`. |
| `post.generate_slug()` | Force a fresh slug onto the model. Does not save it. |
| `post.current_slug()` | The slug currently on the model, if it has one. |
| `Post::find_by_slug(slug)` | Find a model by slug, or `None`. |
| `Post::find_by_slug_or_fail(slug)` | Find a model by slug, failing with a 404-style error. |

### Slugs methods

| Method | What it does |
|---|---|
| `slugify(source)` | Slugify text with the configured rules. |
| `is_reserved(slug)` | Whether a slug is reserved. |
| `unique::<M>(base, column, ignore_key)` | The first free form of a base slug for a model's column. |
| `slugifier()` / `reserved()` | The rules the service was built with. |

`SlugScope::by(column)` scopes by a column's value on the row being saved, `SlugScope::where_eq(column, value)` pins a column to a fixed value, and `and_by` and `and_where_eq` combine rules. `Slugifier` builds the text rules directly: `new()`, `with_separator`, `with_max_length`, `without_transliteration`, and `slugify(source)`.

## Troubleshooting

**Creates fail with a duplicate key error.** Two racing creates picked the same slug and the unique index stopped the loser, as designed. Retry the create; it picks the next suffix.

**A slug did not generate.** Check the switches first: `do_not_generate_slugs_on_create`, a `skip_generate_when` callback returning true, or `prevent_overwrite` with a value already present. Writes through a query run no hooks at all, so `insert`, `upsert`, and mass updates never generate slugs.

**A title edit kept the old slug.** That is the default, so URLs stay stable. Add `generate_slugs_on_update()` when the slug should follow the source, or clear the slug to force regeneration once.

**Boot fails on the separator.** `SLUGGABLE_SEPARATOR` must be `-`, `_`, or `.`. Anything else would break the URLs slugs live in, so the provider refuses to boot.

**A slug came out as the model name.** The source slugified to nothing, so the fallback applied: the model's morph name, such as `post`. Set `fallback_slug` for your own fallback, or `no_fallback` to fail the save instead.

## Limitations

- Uniqueness is check-then-write. Two racing creates can pick the same candidate, so keep a unique index on the slug column (and scope columns); the loser then fails instead of duplicating, and a retry picks the next suffix.
- Writes through a query (`insert`, `upsert`, mass update) run no model hooks, so they generate no slugs. Use the `Slugs` service for those rows.
- There is no per-language transliteration option. One ASCII conversion serves every language, and text it cannot transliterate, such as some scripts, may slugify to the fallback.
- Reserved words and uniqueness are checked on the finished slug. A custom slug you set yourself is kept as typed, so it can contain characters a generated slug never would; validate it yourself when it comes from user input.
- Slugs are unique per table, or per scope. Two models sharing one table share one slug space, which the table already gives them.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sluggable/LICENSE).
