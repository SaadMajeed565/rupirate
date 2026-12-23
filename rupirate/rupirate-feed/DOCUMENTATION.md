# rupirate-feed

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Serving Feeds](#serving-feeds)
  - [Format selection](#format-selection)
  - [HEAD requests](#head-requests)
- [Building a Feed](#building-a-feed)
  - [Feed items](#feed-items)
  - [Feed metadata](#feed-metadata)
- [Formats](#formats)
  - [RSS 2.0](#rss-20)
  - [Atom 1.0](#atom-10)
  - [JSON Feed 1.1](#json-feed-11)
- [Loading Items Asynchronously](#loading-items-asynchronously)
  - [Converting your models](#converting-your-models)
  - [Fallible loaders](#fallible-loaders)
- [URL Resolution and Validation](#url-resolution-and-validation)
- [Discovery Links](#discovery-links)
- [Custom Renderers](#custom-renderers)
- [Feed Errors](#feed-errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Feed and FeedItem](#feed-and-feeditem)
  - [FeedRegistry](#feedregistry)
  - [Formats and errors](#formats-and-errors)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-feed` builds a feed from items once and renders it as RSS 2.0, Atom 1.0, or JSON Feed 1.1. One definition serves all three formats, so you never maintain three templates.

The core pieces are:

- `Feed` and `FeedItem` in `src/feed.rs` hold the feed and its entries and render them.
- `FeedRegistry` in `src/registry.rs` holds named feeds and builds one per request.
- `FeedServiceProvider` in `src/provider.rs` registers the registry and serves feeds at `GET /feed/{name}`.
- `FeedError` in `src/error.rs` is the typed rendering error. A bad URL, a forbidden XML character, or a missing timestamp is an error you see, not a broken document.

This guide uses one example throughout: a blog feed named `blog` for a site at `https://example.com`, with its own feed URL at `https://example.com/feed` and one post, "Hello World", by Ada. Swap in your own site and posts. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["feed"] }
```

```bash
# Or with cargo:
cargo add rupirate --features feed
```

Or install the crate directly:

```toml
[dependencies]
rupirate-feed = "0.4.0"
```

Examples in this guide use the facade paths (`rupirate::feed::...`). If you installed the crate directly, use `rupirate_feed::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::feed::FeedServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(FeedServiceProvider);
});
```

The provider registers the `FeedRegistry`, the feed configuration, and one route, `GET /feed/{name}`. There are no migrations and no config file to publish.

## Getting Started

You register a feed on the `FeedRegistry`, usually in a booted hook, and the provider serves it at `GET /feed/{name}`:

```rust
use laravel::Application;
use rupirate::feed::{Feed, FeedItem, FeedRegistry};

fn blog_feed() -> Feed {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .item(
            FeedItem::new("post-1", "Hello World", "https://example.com/hello")
                .summary("First post")
                .author("Ada"),
        )
}

async fn register_blog(app: &Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register("blog", blog_feed);
}
```

Your feed is now served at `/feed/blog` as RSS. Add `?format=atom` for Atom or `?format=json` for JSON Feed. The builder runs once per request, so every request sees fresh items.

You can also render a feed directly, without the route:

```rust
use rupirate::feed::{Feed, FeedError, FeedItem};

fn render_blog() -> Result<(), FeedError> {
    let feed = Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .item(FeedItem::new(
            "post-1",
            "Hello World",
            "https://example.com/hello",
        ));

    let rss = feed.to_rss()?;
    let atom = feed.to_atom()?;
    let json = feed.to_json()?;
    println!("{} {} {}", rss.len(), atom.len(), json.len());
    Ok(())
}
```

Rendering returns a `Result`. A bad URL, a forbidden XML character, or a missing timestamp for an empty Atom feed is a `FeedError`, not a broken document. See [Feed Errors](#feed-errors).

## Serving Feeds

The provider registers one route, `GET /feed/{name}`, handled in `src/http.rs`. The `{name}` segment is the name you registered. An unregistered name returns 404:

```rust
use rupirate::feed::{Feed, FeedRegistry};

fn blog_feed() -> Feed {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
}

fn podcast_feed() -> Feed {
    Feed::new("My Podcast", "Episodes", "https://example.com/podcast")
        .feed_url("https://example.com/podcast/feed")
}

fn register_feeds(registry: &FeedRegistry) {
    registry.register("blog", blog_feed);
    registry.register("podcast", podcast_feed);
}
```

The blog feed is served at `/feed/blog` and the podcast feed at `/feed/podcast`. Registering a name twice replaces the earlier builder.

A feed name must be one non-empty path segment: no slash, backslash, `?`, `#`, or whitespace, and not `.` or `..`, because the route is `/feed/{name}`. An invalid name panics at registration, at boot, instead of serving 404s forever.

### Format selection

The response format comes from three places, in order:

| Priority | Source | Example |
|---|---|---|
| 1 | `?format=` query parameter | `/feed/blog?format=atom` |
| 2 | The feed's own format | `.format(FeedFormat::Json)` |
| 3 | `FEED_DEFAULT_FORMAT` | `FEED_DEFAULT_FORMAT=atom` |

When none of the three applies, the feed renders as RSS. `?format=` accepts `rss`, `atom`, and `json`, case-insensitively. Any other value is a 400 error, checked before the feed is built, so a reader never mis-parses a silent RSS fallback and a bad request never runs your loader. Only the `FEED_DEFAULT_FORMAT` config value falls back to RSS when it is not a known format.

```rust
use rupirate::feed::{Feed, FeedFormat};

fn atom_blog() -> Feed {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .format(FeedFormat::Atom)
}
```

This feed serves Atom at `/feed/blog` until a request passes `?format=`. `feed.default_format()` reports the feed's own format, or RSS when none is set.

The response `Content-Type` is the format's media type plus `; charset=utf-8`:

| Format | Content-Type |
|---|---|
| RSS | `application/rss+xml; charset=utf-8` |
| Atom | `application/atom+xml; charset=utf-8` |
| JSON | `application/feed+json; charset=utf-8` |

You override the whole header with `.content_type("application/rss+xml")` on the feed. See [Feed metadata](#feed-metadata). `FeedFormat::media_type()` returns the bare media type, `try_from_name` parses a format name strictly, and `from_name` parses one with the RSS fallback.

### HEAD requests

A `HEAD` request to a feed URL returns the same status and headers as `GET`, with an empty body. Feed readers use `HEAD` to check a feed without downloading it.

## Building a Feed

`Feed::new` takes the title, the description, and the home page URL. The home page URL is the site the feed describes. Item links and ids resolve against it.

```rust
use rupirate::feed::Feed;

fn blog_feed() -> Feed {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .language("en-US")
        .copyright("Copyright 2026 Example")
        .generator("rupirate-feed")
        .image("https://example.com/logo.png")
}
```

Items keep their order, count, and duplicates. Rendering never sorts, truncates, or deduplicates them. You select, order, and limit items in your builder or loader. One render emits at most `MAX_FEED_ITEMS` (10,000) items and `MAX_FEED_BYTES` (64 MiB) of text. More than that fails with `FeedError::TooManyItems` or `FeedError::TooLarge` instead of building an unbounded document.

The feed's update timestamp is the latest item's `updated`. When the feed has no items, the explicit `.updated(...)` timestamp is used instead. `feed.updated_at()` returns `None` when the feed has no items and no explicit timestamp. `feed.self_url()` returns the feed URL, or the home page URL when no feed URL is set.

### Feed items

`FeedItem::new` takes a stable id, a title, and the canonical link. Every other field is set with a builder method:

```rust
use chrono::{TimeZone, Utc};
use rupirate::feed::{Enclosure, FeedItem};

fn hello_world() -> FeedItem {
    let published = Utc.with_ymd_and_hms(2026, 12, 2, 11, 5, 38).unwrap();
    FeedItem::new("post-1", "Hello World", "https://example.com/hello")
        .summary("First post")
        .content("<p>Hello</p>")
        .author("Ada")
        .author_email("ada@example.com")
        .category("Rust")
        .category("News")
        .enclosure(Enclosure::new(
            "https://example.com/hello.mp3",
            "audio/mpeg",
            1234,
        ))
        .image("https://example.com/hello.png")
        .updated(published)
        .published(published)
}
```

| Field | Method | Description |
|---|---|---|
| `id` | `FeedItem::new` | A stable id. Relative ids resolve against the feed origin. |
| `title` | `FeedItem::new` | The item title. |
| `link` | `FeedItem::new` | The canonical URL. Relative links join against the home page URL. |
| `summary` | `.summary(...)` | A short summary. RSS description, Atom summary, JSON summary. |
| `content` | `.content(...)` | The full content, usually HTML. Atom content, JSON `content_html`. |
| `author` | `.author(...)` | The author name. |
| `author_email` | `.author_email(...)` | The author email address. |
| `categories` | `.category(...)`, `.categories(...)` | Categories. RSS `<category>`, Atom `<category term>`, JSON `tags`. `category` adds one. `categories` replaces all. |
| `enclosure` | `.enclosure(...)` | A downloadable attachment: `Enclosure::new(url, mime_type, length)`. |
| `image` | `.image(...)` | An image for the item. JSON Feed `image`. |
| `updated` | `.updated(...)` | When the item last changed. Defaults to now. |
| `published` | `.published(...)` | When the item was first published. |

An item without `.updated(...)` uses the moment it was built, so its timestamp changes on every request. Set it explicitly when your items come from the database, so the timestamp is stable across requests.

The summary and the content play different roles. The summary is the short text readers see in a list. The content is the full HTML. In RSS the description is the summary, or the content when there is no summary. In JSON Feed, `content_html` is the content, or the summary when there is no content.

You add items with `.item(...)` for one, `.items(...)` for an iterator of `FeedItem`, and `.items_from(...)` for an iterator of your own `Feedable` models. Both extend the items already present.

### Feed metadata

These builder methods on `Feed` set the feed-level metadata:

| Method | Description |
|---|---|
| `.feed_url(...)` | The feed's own URL. Atom feed id and self link, RSS self link, JSON `feed_url`. Defaults to the home page URL. |
| `.language(...)` | The feed language, for example `en-US`. Defaults to `en-US`. |
| `.image(...)` | A feed image. RSS `<image>`, Atom `<logo>`, JSON `icon`. |
| `.favicon(...)` | A favicon URL. JSON `favicon`. |
| `.copyright(...)` | A copyright notice. RSS `<copyright>`, Atom `<rights>`. |
| `.generator(...)` | The generator name. RSS `<generator>`, Atom `<generator>`. |
| `.stylesheet(...)` | An XML stylesheet. Renders as an `xml-stylesheet` processing instruction in RSS and Atom. JSON ignores it. |
| `.updated(...)` | The explicit update timestamp, used when the feed has no items. |
| `.format(...)` | The format served when no `?format=` is given. |
| `.discovery_type(...)` | The media type of the feed's discovery link. |
| `.content_type(...)` | The whole `Content-Type` header of the feed response. |
| `.renderer(...)` | A custom renderer. See [Custom Renderers](#custom-renderers). |

Set `.feed_url(...)` whenever the feed lives at a different URL than the home page. Without it, the JSON `feed_url` equals the home page URL, and feed readers cannot tell the two apart.

Feed and item fields are public, so a custom renderer or your own code can read `feed.title`, `feed.items`, and the rest directly.

## Formats

Each format renders the same feed differently. The tables below show where each field lands. `feed.render(format)` renders any `FeedFormat` and returns the body with its media type, `feed.render_default()` renders the feed's default format, and `feed.to_response(format)` builds the HTTP response the route sends. A custom renderer replaces `render` and `render_default` only. The explicit `to_rss`, `to_atom`, and `to_json` always render their own format.

### RSS 2.0

`Feed::to_rss()` renders RSS 2.0:

```rust
use rupirate::feed::{Feed, FeedError, FeedItem};

fn blog_rss() -> Result<String, FeedError> {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .item(FeedItem::new(
            "post-1",
            "Hello World",
            "https://example.com/hello",
        ))
        .to_rss()
}
```

The channel carries a self link, the title, the home page link, the description, the language, the publication date, and the last build date. The publication date and the last build date are the feed's update timestamp, so an empty feed with no explicit timestamp omits both.

| Feed or item field | RSS output |
|---|---|
| Feed URL | Atom self link with `rel="self"` and the RSS media type |
| `title` | `<title>` |
| Home page URL | `<link>` |
| `description` | `<description>` |
| `language` | `<language>` |
| Feed updated | `<pubDate>` and `<lastBuildDate>` (RFC 2822) |
| `copyright` | `<copyright>` |
| `generator` | `<generator>` |
| `image` | `<image>` with `<url>`, `<title>`, and `<link>` |
| Item `title` | `<title>` |
| Item `link` | `<link>` |
| Item `id` | `<guid>` with `isPermaLink` true or false |
| Item `summary` (or `content`) | `<description>` |
| Item `author` and `author_email` | `<author>` as `Name <email>` |
| Item `published` (or `updated`) | `<pubDate>` (RFC 2822) |
| Item `categories` | One `<category>` each |
| Item `enclosure` | `<enclosure>` with `url`, `length`, and `type` |

The `<guid>` is a permalink (`isPermaLink="true"`) only when the resolved id is an HTTP or HTTPS URL. A `urn:` id renders with `isPermaLink="false"`.

**Warning:** Dates before the year 1000 or after 9999 fail RSS rendering with `FeedError::TimestampOutOfRange`, because RSS dates need a four-digit year. The same dates render fine as Atom or JSON.

### Atom 1.0

`Feed::to_atom()` renders Atom 1.0:

```rust
use rupirate::feed::{Feed, FeedError, FeedItem};

fn blog_atom() -> Result<String, FeedError> {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .item(FeedItem::new(
            "post-1",
            "Hello World",
            "https://example.com/hello",
        ))
        .to_atom()
}
```

The feed carries a self link and an alternate link to the home page, an id, and an `<updated>` timestamp. An empty Atom feed needs an explicit `.updated(...)` timestamp, or rendering fails with `FeedError::MissingUpdated`. A feed with items always uses its latest item, even when you also set an explicit timestamp.

| Feed or item field | Atom output |
|---|---|
| Feed URL | `<link rel="self">` and `<id>` |
| Home page URL | `<link rel="alternate">` |
| `title` | `<title>` |
| `description` | `<subtitle>` (omitted when empty) |
| `language` | `xml:lang` on `<feed>` |
| Feed updated | `<updated>` (RFC 3339) |
| `copyright` | `<rights>` |
| `image` | `<logo>` |
| `generator` | `<generator>` |
| Item `title` | `<title>` |
| Item `link` | `<link rel="alternate">` |
| Item `id` | `<id>` |
| Item `updated` | `<updated>` (RFC 3339) |
| Item `published` | `<published>` (RFC 3339) |
| Item `summary` | `<summary type="html">` |
| Item `content` | `<content type="html">` |
| Item `author`, `author_email` | `<author>` with `<name>` and `<email>` |
| Item `categories` | One `<category term="...">` each |
| Item `enclosure` | `<link rel="enclosure">` with `href`, `length`, and `type` |

### JSON Feed 1.1

`Feed::to_json()` renders JSON Feed 1.1:

```rust
use rupirate::feed::{Feed, FeedError, FeedItem};

fn blog_json() -> Result<String, FeedError> {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .item(FeedItem::new(
            "post-1",
            "Hello World",
            "https://example.com/hello",
        ))
        .to_json()
}
```

The document carries `version`, `title`, `home_page_url`, `feed_url`, and `items`. The description, language, icon, favicon, and authors are included when set.

| Feed or item field | JSON Feed output |
|---|---|
| `title` | `title` |
| `description` | `description` (omitted when empty) |
| Home page URL | `home_page_url` |
| Feed URL | `feed_url` |
| `language` | `language` |
| `image` | `icon` |
| `favicon` | `favicon` |
| Unique item authors | `authors` with `name` each |
| Item `id` | `id` |
| Item `title` | `title` |
| Item `link` | `url` |
| Item `summary` | `summary` |
| Item `content` (or `summary`) | `content_html` |
| Item `published` | `date_published` (RFC 3339) |
| Item `updated` | `date_modified` (RFC 3339) |
| Item `author` | `authors` with `name` |
| Item `image` | `image` |
| Item `enclosure` | `attachments` with `url`, `mime_type`, and `size_in_bytes` |
| Item `categories` | `tags` |

## Loading Items Asynchronously

The sync `register` builder cannot query the database. The registry has three async ways to load items on each request. Each builder runs once per request, so a feed never serves stale items.

`register_async` builds the whole feed asynchronously. This example loads the posts from a fixed list. Your loader queries your database instead:

```rust
use rupirate::feed::{Feed, FeedItem, FeedRegistry};

async fn load_posts() -> Vec<FeedItem> {
    vec![FeedItem::new(
        "post-1",
        "Hello World",
        "https://example.com/hello",
    )]
}

fn register_blog(registry: &FeedRegistry) {
    registry.register_async("blog", || async {
        let posts = load_posts().await;
        Feed::new("My Blog", "Posts & news", "https://example.com")
            .feed_url("https://example.com/feed")
            .items(posts)
    });
}
```

`register_items` keeps fixed feed metadata and loads only the items. The loader returns a `laravel::Result`, so a failed query keeps its status:

```rust
use rupirate::feed::{Feed, FeedItem, FeedRegistry};

async fn load_posts() -> laravel::Result<Vec<FeedItem>> {
    Ok(vec![FeedItem::new(
        "post-1",
        "Hello World",
        "https://example.com/hello",
    )])
}

fn register_blog(registry: &FeedRegistry) {
    registry.register_items(
        "blog",
        Feed::new("My Blog", "Posts & news", "https://example.com")
            .feed_url("https://example.com/feed"),
        load_posts,
    );
}
```

Select published posts, apply your filters, choose the ordering, and limit the results in the loader. Rendering does not query, filter, or limit anything.

### Converting your models

Implement `Feedable` on a model to turn it into a feed item. `Feed::items_from` and `register_items` both accept models that implement it. `FeedItem` itself implements `Feedable`, so the same calls accept plain items:

```rust
use chrono::{DateTime, Utc};
use rupirate::feed::{Feed, FeedItem, Feedable};

struct Post {
    slug: String,
    title: String,
    updated_at: DateTime<Utc>,
}

impl Feedable for Post {
    fn into_feed_item(self) -> FeedItem {
        FeedItem::new(
            self.slug.clone(),
            self.title,
            format!("/posts/{}", self.slug),
        )
        .updated(self.updated_at)
    }
}

fn blog_from_posts(posts: Vec<Post>) -> Feed {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .items_from(posts)
}
```

Conversion is synchronous. Keep fallible or asynchronous work in the loader, where errors keep their framework status. Implement `Feedable` on a reference to your model when the model must stay available after conversion.

### Fallible loaders

`register_fallible` takes a builder that returns `laravel::Result<Feed>`. A loader error keeps its status on the route: a 404 from your loader is a 404 response, not a 500.

```rust
use rupirate::feed::{Feed, FeedItem, FeedRegistry};

async fn load_posts() -> laravel::Result<Vec<FeedItem>> {
    Ok(vec![FeedItem::new(
        "post-1",
        "Hello World",
        "https://example.com/hello",
    )])
}

fn register_blog(registry: &FeedRegistry) {
    registry.register_fallible("blog", || async {
        let posts = load_posts().await?;
        Ok(Feed::new("My Blog", "Posts & news", "https://example.com")
            .feed_url("https://example.com/feed")
            .items(posts))
    });
}
```

A rendering error is different: it always becomes a 500, because the feed built fine and only its output failed. See [Feed Errors](#feed-errors).

The registry also has `has`, `unregister`, and `names` (sorted) for managing registrations, and `build(name)` to build a named feed yourself. It returns `None` for an unregistered name, and the inner `Result` is the builder's own outcome.

## URL Resolution and Validation

Relative ids and links resolve against the feed's home page URL. Absolute ids stay unchanged:

| Input | Home page URL | Rendered |
|---|---|---|
| id `42` | `https://example.com/feed` | `https://example.com/42` |
| id `urn:post:42` | `https://example.com` | `urn:post:42` |
| id `my post` | `https://example.com` | `https://example.com/my%20post` |
| link `post/42` | `https://example.com/blog/` | `https://example.com/blog/post/42` |
| link `/post/42` | `https://example.com/blog/` | `https://example.com/post/42` |
| link `https://cdn.example.com/x` | `https://example.com` | `https://cdn.example.com/x` |

An id resolves against the origin, so `42` on `https://example.com/feed` becomes `https://example.com/42`, not `https://example.com/feed/42`. A link follows standard URL joining, so a path starting with `/` resolves at the host root and a relative path resolves under the home page path. Spaces and other unsafe characters are percent-encoded.

Both the home page URL and the feed URL must be absolute HTTP or HTTPS URLs, with no embedded credentials: a URL with a userinfo part is refused, and error messages never echo credentials. Absolute item ids may use http, https, urn, or tag. Any other scheme is refused. A relative feed URL resolves against the home page URL. Item links, enclosures, images, and the stylesheet must be HTTP or HTTPS URLs, or relative URLs that resolve against the home page. Any other scheme, such as `javascript:` or `ftp:`, is rejected: a feed link a reader turns into a hyperlink must be a web URL.

Validation happens at render time, not when you build the feed, so a bad URL is a `FeedError` from `to_rss`, `to_atom`, `to_json`, or `render`. On the route it becomes a 500.

## Discovery Links

Feed readers find your feed through a `<link rel="alternate">` tag in a page's `<head>`. `Feed::discovery_link` renders one for a feed, and `discovery_links` renders several in the order you give them. Neither loads entries:

```rust
use rupirate::feed::{discovery_links, Feed, FeedError, FeedFormat};

fn blog_discovery() -> Result<String, FeedError> {
    let atom = Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .format(FeedFormat::Atom);
    let json = Feed::new("My Blog JSON", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed.json")
        .format(FeedFormat::Json);

    discovery_links(&[&atom, &json])
}
```

This renders:

```html
<link rel="alternate" type="application/atom+xml" title="My Blog" href="https://example.com/feed">
<link rel="alternate" type="application/feed+json" title="My Blog JSON" href="https://example.com/feed.json">
```

The media type is the feed's default format, or the `.discovery_type(...)` override when set. `feed.discovery_media_type()` reports the same value. Insert the markup into your layout's `<head>`.

## Custom Renderers

Set a custom renderer on a feed to render it yourself instead of the built-in serializers. `Feed::render` and `Feed::render_default` call it, so your template decides the output. The explicit `to_rss`, `to_atom`, and `to_json` methods always render their own format and ignore the custom renderer:

```rust
use rupirate::feed::{Feed, FeedError, FeedFormat};

fn custom_blog() -> Result<String, FeedError> {
    let feed = Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .renderer(|feed| Ok(format!("<custom>{}</custom>", feed.title)));

    let (body, _media_type) = feed.render(FeedFormat::Rss)?;
    Ok(body)
}
```

The closure receives the whole feed, with items in their original order and URLs unresolved. It returns the rendered string or a `FeedError`. The response keeps the requested format's media type unless `.content_type(...)` overrides it. A renderer error becomes a 500 on the route, like any other rendering error. The renderer type is exported as `FeedRenderer`.

## Feed Errors

Rendering returns `Result<_, FeedError>`. The route turns a rendering error into a 500. A builder or loader error keeps its own status instead.

| Error | When it happens |
|---|---|
| `InvalidUrl(url)` | A URL cannot be parsed. |
| `InvalidScheme(url)` | A feed, home page, item, enclosure, image, or stylesheet URL uses a scheme other than HTTP or HTTPS. Item ids may also use urn or tag. |
| `MissingUpdated` | An Atom feed has no items and no explicit `updated` timestamp. |
| `InvalidXmlCharacter(c)` | A character XML 1.0 forbids appears in rendered text. The character is never silently deleted. |
| `TimestampOutOfRange(when)` | An RSS date has no four-digit year. Atom and JSON use RFC 3339 and accept it. |
| `Serialization(message)` | Serializing the JSON feed failed. |
| `MissingField(field)` | The feed title, an item id, an item title, or an item link is empty. |
| `TooManyItems(count)` | The feed holds more than `MAX_FEED_ITEMS` (10,000) items. |
| `TooLarge(bytes)` | The feed holds more than `MAX_FEED_BYTES` (64 MiB) of text. |
| `InvalidField(field)` | An author email is empty or holds whitespace or control characters. |
| `InvalidMediaType(value)` | A `content_type` or `discovery_type` override, or an enclosure media type, is empty or contains control or quote characters. |

XML text and attributes are escaped. HTML in summaries and content is escaped for XML, not removed: a `<p>` in a summary renders as `&lt;p&gt;` in RSS and Atom, and as plain `<p>` in the JSON `content_html`. HTML is not sanitized. Supply content that is safe for your audience.

## Configuration

`FeedConfig` in `src/config.rs` holds the package configuration. The provider discovers it from the environment:

| Env var | Default | Description |
|---|---|---|
| `FEED_DEFAULT_FORMAT` | `rss` | Format served when no `?format=` is given and the feed has no format of its own. `rss`, `atom`, or `json`. Anything else falls back to RSS. |

The format precedence is `?format=`, then the feed's own `.format(...)`, then this setting, then RSS.

## API Reference

### Feed and FeedItem

`Feed` and `FeedItem` live in `src/feed.rs`. Builder methods consume and return the value, so they chain.

| Method | What it does |
|---|---|
| `Feed::new(title, description, link)` | A feed with the home page URL. Language defaults to `en-US`. |
| `feed_url` / `language` / `image` / `favicon` / `copyright` / `generator` / `stylesheet` | Feed metadata. See [Feed metadata](#feed-metadata). |
| `updated(timestamp)` / `format(format)` | The explicit update timestamp, and the default format. |
| `discovery_type` / `content_type` / `renderer` | Discovery media type, response header, and custom rendering. |
| `item(item)` / `items(iter)` / `items_from(iter)` | Add one item, an iterator of items, or an iterator of `Feedable` models. |
| `updated_at()` / `self_url()` / `default_format()` | The effective timestamp, feed URL, and format. |
| `discovery_link()` / `discovery_media_type()` | The `<link rel="alternate">` tag and its media type. |
| `to_rss()` / `to_atom()` / `to_json()` | Render one format. Ignores a custom renderer. |
| `render(format)` / `render_default()` | Render through the custom renderer when set. Returns body and media type. |
| `to_response(format)` | Build the HTTP response for a format. |
| `FeedItem::new(id, title, link)` | One item. `updated` defaults to now. |
| `summary` / `content` / `author` / `author_email` / `category` / `categories` / `enclosure` / `image` / `updated` / `published` | Item fields. See [Feed items](#feed-items). |
| `Enclosure::new(url, mime_type, length)` | A downloadable attachment. |
| `Feedable::into_feed_item` | Convert your model into a `FeedItem`. |
| `discovery_links(feeds)` | Discovery tags for several feeds, in order. |

### FeedRegistry

`FeedRegistry` lives in `src/registry.rs`.

| Method | What it does |
|---|---|
| `new()` | An empty registry. The provider registers one as a singleton. |
| `register(name, builder)` | A feed built synchronously on each request. |
| `register_async(name, builder)` | A feed built asynchronously on each request. |
| `register_fallible(name, builder)` | An async builder that can fail. The error keeps its status. |
| `register_items(name, feed, loader)` | Fixed metadata plus items loaded on each request. |
| `build(name)` | Build a named feed yourself. `None` when unregistered. |
| `has(name)` / `unregister(name)` / `names()` | Manage registrations. `names` is sorted. |

Registering a name twice replaces the earlier builder, whichever method you use.

### Formats and errors

| Type | What it is |
|---|---|
| `FeedFormat` | `Rss`, `Atom`, or `Json`, with `media_type()`, `try_from_name(name)`, and `from_name(name)` with the RSS fallback. |
| `FeedRenderer` | The custom renderer closure type. |
| `FeedError` | The typed rendering error. See [Feed Errors](#feed-errors). |
| `MAX_FEED_ITEMS` / `MAX_FEED_BYTES` | The render bounds: 10,000 items and 64 MiB of text. |
| `FeedConfig` / `FeedServiceProvider` | Configuration, and the provider that registers the registry and the route. |

## Limitations

- The package does not cache feeds. Add response caching in your own middleware when you need it.
- HTML in summaries and content is escaped, but it is not sanitized. Supply content that is safe for your audience.
- An empty Atom feed needs an explicit `updated` timestamp. Rendering without one fails with `FeedError::MissingUpdated`.
- Rendering never sorts, truncates, or deduplicates items, and one render emits at most 10,000 items (`MAX_FEED_ITEMS`) and 64 MiB of text (`MAX_FEED_BYTES`). Select, order, and limit items in your loader.
- An item without an explicit `.updated(...)` uses the moment it was built, so its timestamp changes on every request. Set it from your data.
- The feed URL defaults to the home page URL. Set `.feed_url(...)` when the feed lives at its own URL.
- Only HTTP and HTTPS URLs are accepted for links, enclosures, images, and stylesheets. Other schemes are rejected at render time. Item ids may also use urn or tag.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-feed/LICENSE).
