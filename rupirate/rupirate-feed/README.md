# rupirate-feed

RSS, Atom, and JSON feeds for Laravel Rust.

You build a feed from items once and render it as RSS 2.0, Atom 1.0, or JSON Feed 1.1. Named feeds are served at `GET /feed/{name}`, and items can load from the database on each request. It is inspired by Spatie `spatie/laravel-feed` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- One feed definition renders as RSS 2.0, Atom 1.0, and JSON Feed 1.1.
- Named feeds served at `GET /feed/{name}`, with `?format=rss|atom|json` and HEAD support.
- Async loaders: `register_items` loads items (or `Feedable` models) on each request.
- `Feedable` trait converts your own models into feed items.
- URL resolution and validation: relative ids and links resolve against the home page URL, bad URLs are typed `FeedError`s, never silent garbage.
- Feed metadata: language, image, copyright, generator, feed URL, and XML stylesheet.
- Enclosures, categories, author email, and item images in all three formats.
- Discovery links and custom renderers for your own templates.

## Installation

```toml
[dependencies]
rupirate-feed = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-feed = { path = "../rupirate-feed" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate_feed::FeedServiceProvider);
})
```

## Quick Start

```rust
use rupirate_feed::{Feed, FeedItem, FeedRegistry};

let registry = app.resolve::<FeedRegistry>().await;
registry.register("blog", || {
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .item(
            FeedItem::new("post-1", "Hello World", "https://example.com/hello")
                .summary("First post")
                .author("Taylor"),
        )
});
```

Your feed is now served at `GET /feed/blog` as RSS, at `/feed/blog?format=atom` as Atom, and at `/feed/blog?format=json` as JSON Feed. Or render directly, without the route:

```rust
let rss = feed.to_rss()?;    // RSS 2.0
let atom = feed.to_atom()?;  // Atom 1.0
let json = feed.to_json()?;  // JSON Feed 1.1
```

## Configuration

| Variable | Default | Description |
| --- | --- | --- |
| `FEED_DEFAULT_FORMAT` | `rss` | Format served when no `?format=` is given and the feed has no format of its own. `rss`, `atom`, or `json`; anything else falls back to RSS. |

See [DOCUMENTATION.md](DOCUMENTATION.md) for the full guide.

## Limitations

- The package does not cache feeds. Add response caching in your own middleware when you need it; upstream does not cache either.
- HTML in summaries and content is escaped for XML and JSON, but it is not sanitized. Supply content that is safe for your audience.
- An empty Atom feed needs an explicit `updated` timestamp, or rendering fails with `FeedError::MissingUpdated`.
- Rendering never sorts, truncates, or deduplicates items. Select, order, and limit items in your loader.

## License

MIT
