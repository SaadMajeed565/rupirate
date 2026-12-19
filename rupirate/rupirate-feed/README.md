# rupirate-feed

[![crates.io](https://img.shields.io/crates/v/rupirate-feed.svg)](https://crates.io/crates/rupirate-feed)
[![downloads](https://img.shields.io/crates/d/rupirate-feed.svg)](https://crates.io/crates/rupirate-feed)
[![license](https://img.shields.io/crates/l/rupirate-feed.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-feed/LICENSE)
[![docs.rs](https://docs.rs/rupirate-feed/badge.svg)](https://docs.rs/rupirate-feed)

RSS, Atom, and JSON feeds for Laravel Rust. You build a feed from items once and render it as RSS 2.0, Atom 1.0, or JSON Feed 1.1, so you never maintain three templates. Named feeds are served at `GET /feed/{name}`, and items can load from the database on each request.

## Features

- One feed definition renders as RSS 2.0, Atom 1.0, and JSON Feed 1.1.
- Named feeds served at `GET /feed/{name}`, with `?format=rss|atom|json` and HEAD support.
- Async loaders: `register_items` loads items (or `Feedable` models) on each request.
- `Feedable` trait converts your own models into feed items.
- URL resolution and validation: relative ids and links resolve against the home page URL, and bad URLs are typed `FeedError`s, never silent garbage.
- Feed metadata: language, image, favicon, copyright, generator, feed URL, and XML stylesheet.
- Enclosures, categories, author email, and item images in all three formats.
- Discovery links and custom renderers for your own templates.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["feed"] }
```

```bash
# Or with cargo:
cargo add rupirate --features feed
```

Or install the crate directly:

```toml
[dependencies]
rupirate-feed = "0.3.1"
```

Examples use the facade paths (`rupirate::feed::...`). If you installed the crate directly, use `rupirate_feed::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::feed::FeedServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(FeedServiceProvider);
});
```

The provider registers the `FeedRegistry` and the `GET /feed/{name}` route. There are no migrations.

## Quick Start

Register a blog feed on the registry, usually in a booted hook. The builder closure runs once per request, so every request sees fresh items:

```rust
use laravel::Application;
use rupirate::feed::{Feed, FeedItem, FeedRegistry};

async fn register_blog(app: &Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register("blog", || {
        Feed::new("My Blog", "Posts & news", "https://example.com")
            .feed_url("https://example.com/feed")
            .item(
                FeedItem::new("post-1", "Hello World", "https://example.com/hello")
                    .summary("First post")
                    .author("Ada"),
            )
    });
}
```

Your feed is now served at `GET /feed/blog` as RSS, at `/feed/blog?format=atom` as Atom, and at `/feed/blog?format=json` as JSON Feed. Or render directly, without the route:

```rust
use rupirate::feed::{Feed, FeedError, FeedItem};

fn render_blog() -> Result<(String, String, String), FeedError> {
    let feed = Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .item(FeedItem::new(
            "post-1",
            "Hello World",
            "https://example.com/hello",
        ));

    Ok((feed.to_rss()?, feed.to_atom()?, feed.to_json()?))
}
```

## Configuration

| Env var | Default | Description |
|---|---|---|
| `FEED_DEFAULT_FORMAT` | `rss` | Format served when no `?format=` is given and the feed has no format of its own. `rss`, `atom`, or `json`. Anything else falls back to RSS. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-feed/DOCUMENTATION.md) for the full guide: serving feeds, feed and item fields, the three formats, async loaders, URL rules, discovery links, custom renderers, and the API reference.

## Limitations

- The package does not cache feeds. Add response caching in your own middleware when you need it.
- HTML in summaries and content is escaped for XML and JSON, but it is not sanitized. Supply content that is safe for your audience.
- An empty Atom feed needs an explicit `updated` timestamp, or rendering fails with `FeedError::MissingUpdated`.
- Rendering never sorts, truncates, or deduplicates items, and one render emits at most 10,000 items (`MAX_FEED_ITEMS`) and 64 MiB of text (`MAX_FEED_BYTES`). Select, order, and limit items in your loader.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-feed/LICENSE).
