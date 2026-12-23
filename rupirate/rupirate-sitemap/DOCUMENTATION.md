# rupirate-sitemap

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Building a Sitemap by Hand](#building-a-sitemap-by-hand)
  - [URL fields](#url-fields)
  - [Alternate language versions](#alternate-language-versions)
  - [Images](#images)
  - [Videos](#videos)
  - [News](#news)
  - [Custom tags](#custom-tags)
  - [Sorting URLs](#sorting-urls)
  - [Adding models to a sitemap](#adding-models-to-a-sitemap)
- [Writing Sitemaps](#writing-sitemaps)
  - [Splitting large sitemaps](#splitting-large-sitemaps)
  - [Grouping URLs into several files](#grouping-urls-into-several-files)
  - [Writing to a disk](#writing-to-a-disk)
  - [Gzip output](#gzip-output)
  - [Stylesheets](#stylesheets)
- [Sitemap Indexes](#sitemap-indexes)
- [Validating a Sitemap](#validating-a-sitemap)
- [Serving the Sitemap](#serving-the-sitemap)
- [Generating from the Console](#generating-from-the-console)
- [Crawling Your Site](#crawling-your-site)
  - [The SitemapGenerator builder](#the-sitemapgenerator-builder)
  - [Filtering URLs and changing tags](#filtering-urls-and-changing-tags)
  - [Robots.txt and nofollow](#robotstxt-and-nofollow)
  - [Redirects, depth, concurrency, and timeouts](#redirects-depth-concurrency-and-timeouts)
  - [The crawl report](#the-crawl-report)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Sitemap methods](#sitemap-methods)
  - [Url methods](#url-methods)
  - [SitemapIndex methods](#sitemapindex-methods)
  - [Commands](#commands)
- [Troubleshooting](#troubleshooting)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Sitemap builds the map search engines read. You build it by hand, URL by URL, or you let the package crawl the site and build it for you. The result is a sitemap XML file, a `<urlset>`, served at `GET /sitemap.xml` or written to disk.

The core pieces are:

- **`Sitemap`** (`src/sitemap.rs`) is the map itself: a list of URLs for one base URL, with defaults, a stylesheet, and a split limit.
- **`Url`** is one entry in the map: a `loc` plus optional `lastmod`, `changefreq`, `priority`, and Google extension tags.
- **`SitemapIndex`** is a `<sitemapindex>`: a list of sitemap files, for sites with more than one file.
- **`SitemapGenerator`** (`src/crawler.rs`) crawls the site and fills a `Sitemap`.
- **`CrawlReport`** is what a crawl returns: pages visited, URLs found, fetches that failed, and URLs skipped by `robots.txt`.
- **`RobotsRules`** (`src/robots.rs`) is a parsed `robots.txt`. The crawler honours it by default.

This guide uses one example throughout: a blog at `https://example.com` with a home page, an about page, a pricing page, and two posts, `/blog/hello-world` and `/blog/rust-notes`. Swap in your own site. The values stay consistent from section to section.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["sitemap"] }
```

```bash
cargo add rupirate --features sitemap
```

Or install the crate directly:

```toml
[dependencies]
rupirate-sitemap = "0.4.0"
```

Examples use the facade paths (`rupirate::sitemap::`). If you installed the crate directly, use `rupirate_sitemap::` instead.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::sitemap::SitemapServiceProvider);
});
```

The provider registers the shared `Sitemap`, `SitemapIndex`, and `SitemapGenerator` services, the `GET /sitemap.xml` route, and the `sitemap:generate` command. When `SITEMAP_SERVE_INDEX` is true, it also serves the shared index at `GET /sitemap-index.xml`. No migration is needed, and there is no config file to publish: every setting comes from an environment variable and has a default. See [Configuration](#configuration).

## Getting Started

Build a sitemap for the blog and render it as XML:

```rust
use rupirate::sitemap::{Changefreq, Sitemap, SitemapError, Url};

pub fn blog_sitemap() -> Result<String, SitemapError> {
    let sitemap = Sitemap::new("https://example.com")
        .add_url("/")
        .add_url("/about")
        .add(
            Url::new("https://example.com/blog/hello-world")
                .lastmod("2026-12-01")
                .changefreq(Changefreq::Weekly)
                .priority(0.8),
        );
    sitemap.to_xml()
}
```

`to_xml()` returns a `Result`, because a URL that cannot be rendered (an empty `loc`, a video without a content or player location, an invalid option name) fails loudly instead of producing broken XML. The rendered document is a `<urlset>` with one `<url>` per entry, and it declares the `xhtml:`, `image:`, `video:`, and `news:` namespaces only when the sitemap uses them.

You write it to disk with `save`:

```rust
use rupirate::sitemap::{Sitemap, SitemapError};

pub fn write_blog_sitemap() -> Result<std::path::PathBuf, SitemapError> {
    let sitemap = Sitemap::new("https://example.com").add_url("/");
    sitemap.save(None)
}
```

`save(None)` writes the configured path, `public/sitemap.xml` by default. Serving is separate: the `GET /sitemap.xml` route serves the shared `Sitemap` service, so you add URLs to that service for the route to see them. See [Serving the Sitemap](#serving-the-sitemap).

## Building a Sitemap by Hand

You add URLs three ways: one at a time, by path, or in bulk. `add` takes a full `Url` and returns `self`, so you chain calls. `add_url` takes a path relative to the base URL. `add_all` takes any iterator of `Url` values:

```rust
use rupirate::sitemap::{Sitemap, Url};

pub fn hand_built() -> Sitemap {
    Sitemap::new("https://example.com")
        .add_url("/")
        .add_url("/about")
        .add_url("/pricing")
        .add(Url::new("https://example.com/blog/hello-world"))
        .add_all([Url::new("https://example.com/blog/rust-notes")])
}
```

A URL is added once: a second `add` with the same `loc` is ignored, so you can merge lists without duplicates. The order you add URLs in is the order they render in, unless you sort. See [Sorting URLs](#sorting-urls).

The shared service sitemap works the same way, but through `&self` methods, because the container shares one instance:

```rust
use laravel::container::Inject;
use rupirate::sitemap::{Sitemap, Url};

pub async fn add_posts(sitemap: Inject<Sitemap>) {
    sitemap.add_url_mut("/blog/hello-world");
    sitemap.add_mut(Url::new("https://example.com/blog/rust-notes"));
}
```

Cloning a `Sitemap` is cheap, and clones share the same URL list. The settings (stylesheet, split limit, defaults) belong to each clone, so you set them on the clone you write with.

**Note:** `Sitemap::new` strips a trailing `/` from the base URL, so `add_url("/about")` always produces `https://example.com/about`, never a double slash.

### URL fields

A `Url` carries the fields search engines read. You set them with builder methods, and each one is optional:

```rust
use rupirate::sitemap::{Changefreq, Url};

pub fn post_url() -> Url {
    Url::new("https://example.com/blog/hello-world")
        .lastmod("2026-12-01")
        .changefreq(Changefreq::Weekly)
        .priority(0.8)
}
```

`lastmod` is a `YYYY-MM-DD` date or a W3C datetime such as `2026-12-01T10:00:00+00:00`. `changefreq` is one of `Always`, `Hourly`, `Daily`, `Weekly`, `Monthly`, `Yearly`, or `Never`, and it renders lowercase. `priority` is a number from `0.0` to `1.0`, clamped when you set it, and it renders with one decimal place, so `0.8` renders as `<priority>0.8</priority>`.

When you add a URL without a `changefreq` or `priority`, the sitemap applies its defaults: the configured default changefreq (`weekly`) and default priority (`0.5`). You override the defaults on a sitemap with `default_changefreq` and `default_priority`, or in config with `SITEMAP_DEFAULT_CHANGEFREQ` and `SITEMAP_DEFAULT_PRIORITY`.

`Url` also answers questions about its own path, which is handy in crawl callbacks:

```rust
use rupirate::sitemap::Url;

pub fn path_parts() {
    let url = Url::new("https://example.com/blog/hello-world?x=1#top");
    assert_eq!(url.path(), "/blog/hello-world");
    assert_eq!(url.segments(), vec!["blog", "hello-world"]);
    assert_eq!(url.segment(1).as_deref(), Some("blog"));
}
```

`path()` strips the scheme, host, query, and fragment. `segment(n)` is 1-based, so `segment(1)` is the first segment, and `segment(0)` returns `None`.

### Alternate language versions

You tell search engines about translated versions of a page with `add_alternate`, which renders an `<xhtml:link rel="alternate">` tag:

```rust
use rupirate::sitemap::Url;

pub fn translated_post() -> Url {
    Url::new("https://example.com/blog/hello-world")
        .add_alternate("https://example.com/nl/blog/hallo-wereld", "nl")
        .add_alternate("https://example.com/blog/hello-world", "x-default")
}
```

Each alternate needs a URL and a locale, such as `nl`, `fr`, or `x-default` for the fallback page. A missing URL or locale is a validation error, not a render error, so run `validate()` when you build alternates from data you do not control.

### Images

You attach Google image metadata with `add_image`. Only `loc` is required; the other fields are omitted when they are empty. The tag types live in `src/tags.rs` and are re-exported at the crate root:

```rust
use rupirate::sitemap::{Image, Url};

pub fn post_with_image() -> Url {
    Url::new("https://example.com/blog/hello-world").add_image(
        Image::new("https://example.com/images/hello-world.jpg")
            .caption("The first post, illustrated")
            .title("Hello world")
            .geo_location("Amsterdam")
            .license("https://example.com/license"),
    )
}
```

The image renders as `<image:image>` with `<image:loc>`, `<image:caption>`, `<image:title>`, `<image:geo_location>`, and `<image:license>` children, in that order. An image with an empty `loc` renders without `<image:loc>` and fails validation, so check `loc` values that come from user input.

### Videos

You attach Google video metadata with `add_video`. A video needs a thumbnail, a title, and a description, plus either a content location or a player location:

```rust
use rupirate::sitemap::{Url, Video, VIDEO_OPTION_YES, VIDEO_PLATFORM_MOBILE};

pub fn post_with_video() -> Url {
    Url::new("https://example.com/blog/hello-world").add_video(
        Video::new(
            "https://example.com/thumbs/hello-world.jpg",
            "Hello world, on video",
            "The first post, read aloud.",
        )
        .content_loc("https://example.com/videos/hello-world.mp4")
        .option("family_friendly", VIDEO_OPTION_YES)
        .option("duration", "120")
        .allow("platform", VIDEO_PLATFORM_MOBILE),
    )
}
```

Rendering fails with `SitemapError::InvalidVideo` when a video has neither a content location nor a player location. Options render as `<video:{name}>{value}</video:{name}>`, allow and deny options add `relationship="allow"` or `relationship="deny"`, and tags added with `tag()` render as `<video:tag>`. Only the first 32 tags are kept.

The constants in `src/tags.rs` cover the common values: `VIDEO_OPTION_YES` and `VIDEO_OPTION_NO`, `VIDEO_PLATFORM_WEB`, `VIDEO_PLATFORM_MOBILE`, and `VIDEO_PLATFORM_TV`. Option names must be valid XML element names, or rendering fails with `SitemapError::InvalidOptionName`.

### News

You attach Google News metadata with `add_news`. A news entry needs a publication name, a language, a title, and a publication date:

```rust
use rupirate::sitemap::{News, Url, NEWS_ACCESS_SUBSCRIPTION, NEWS_GENRE_BLOG};

pub fn post_with_news() -> Url {
    Url::new("https://example.com/blog/hello-world").add_news(
        News::new("The Example Daily", "en", "Hello world", "2026-12-01T10:00:00+00:00")
            .option("access", NEWS_ACCESS_SUBSCRIPTION)
            .option("genres", NEWS_GENRE_BLOG),
    )
}
```

The entry renders as `<news:news>` with a `<news:publication>` (name and language), a `<news:title>`, a `<news:publication_date>`, and one element per option. The constants in `src/tags.rs` cover the access values (`NEWS_ACCESS_SUBSCRIPTION`, `NEWS_ACCESS_REGISTRATION`) and the genre values (`NEWS_GENRE_PRESS_RELEASE`, `NEWS_GENRE_SATIRE`, `NEWS_GENRE_BLOG`, `NEWS_GENRE_OP_ED`, `NEWS_GENRE_OPINION`, `NEWS_GENRE_USER_GENERATED`).

### Custom tags

You add free-form extension tags with `add_custom_tag`. The name must be a valid XML element name, or rendering fails:

```rust
use rupirate::sitemap::Url;

pub fn post_with_custom_tag() -> Url {
    Url::new("https://example.com/blog/hello-world")
        .add_custom_tag("changefreq_note", "often")
}
```

The tag renders as `<changefreq_note>often</changefreq_note>`. It is an escape hatch for extensions the package does not model. A tag name that starts with `xml`, contains a space, or starts with a digit is rejected, because it would produce unparseable XML.

### Sorting URLs

You sort the URLs alphabetically by `loc` with `sort()`. The sort is case-sensitive, so uppercase sorts before lowercase:

```rust
use rupirate::sitemap::Sitemap;

pub fn sorted_blog() -> Sitemap {
    Sitemap::new("https://example.com")
        .add_url("/blog/rust-notes")
        .add_url("/about")
        .add_url("/blog/hello-world")
        .sort()
}
```

The sitemap now renders `/about`, `/blog/hello-world`, `/blog/rust-notes`, in that order. On the shared service sitemap you call `sort_mut()` instead, because the builder form consumes `self`.

### Adding models to a sitemap

You let a model add itself with the `Sitemapable` trait. A model returns one URL, one location string, or several tags at once:

```rust
use rupirate::sitemap::{Sitemap, SitemapTag, Sitemapable, Url};

pub struct Post {
    pub slug: String,
}

impl Sitemapable for Post {
    fn to_sitemap_tag(&self) -> SitemapTag {
        SitemapTag::Loc(format!("/blog/{}", self.slug))
    }
}

pub fn sitemap_from_posts(posts: &[Post]) -> Sitemap {
    let sitemap = Sitemap::new("https://example.com");
    for post in posts {
        sitemap.add_sitemapable(post);
    }
    sitemap.add_mut(Url::new("https://example.com/about"));
    sitemap
}
```

`SitemapTag::Url` adds a fully built `Url`, `SitemapTag::Loc` resolves a path against the sitemap base URL, and `SitemapTag::Many` holds several tags. `add_sitemapables` adds a whole collection at once. A `Loc` string that is already an absolute `http(s)` URL is used as it is.

## Writing Sitemaps

### Splitting large sitemaps

A sitemap file holds at most 50,000 URLs and 50 MB uncompressed, per sitemaps.org (`MAX_URLS_PER_SITEMAP` and `MAX_SITEMAP_BYTES`). You set `max_tags_per_sitemap` and `save` splits the sitemap into chunk files, writing an index at the requested path:

```rust
use rupirate::sitemap::{Sitemap, SitemapError};

pub fn split_blog() -> Result<std::path::PathBuf, SitemapError> {
    let sitemap = Sitemap::new("https://example.com").max_tags_per_sitemap(2);
    for slug in ["hello-world", "rust-notes", "third-post"] {
        sitemap.add_url_mut(format!("/blog/{slug}"));
    }
    sitemap.save(Some("public/sitemap.xml"))
}
```

With three URLs and a limit of two, `save` writes `public/sitemap_0.xml` (two URLs) and `public/sitemap_1.xml` (one URL), and `public/sitemap.xml` becomes a `<sitemapindex>` listing both chunks. The chunk locs in the index are absolute (`https://example.com/sitemap_0.xml`). The stylesheet, when set, is propagated to the chunks and the index.

A limit of `0` disables splitting. Set the limit in config with `SITEMAP_MAX_TAGS_PER_SITEMAP` when you always want splitting on.

### Grouping URLs into several files

You write the URLs into several files, one per group, with `write_grouped_to_file`. Your closure receives each `Url` and returns the file it belongs in; `None` or an empty path excludes the URL:

```rust
use rupirate::sitemap::{GroupedReport, Sitemap, SitemapError};

pub fn grouped_blog(sitemap: &Sitemap) -> Result<GroupedReport, SitemapError> {
    sitemap.write_grouped_to_file(
        |url| {
            if url.path().starts_with("/blog") {
                Some("public/sitemap-blog.xml".to_string())
            } else {
                Some("public/sitemap-pages.xml".to_string())
            }
        },
        Some("public/sitemap.xml"),
    )
}
```

The call returns a `GroupedReport` with the index path and every file written, in group order. Groups over the split limit break into numbered files (`sitemap-blog_0.xml`, `sitemap-blog_1.xml`). When you pass an index path, the index lists every written file, and the group files and the index must share one directory. Colliding destinations fail with `SitemapError::PathConflict` before anything is written, so a bad grouping never leaves half a sitemap on disk.

### Writing to a disk

You write the sitemap to a named filesystem disk with `write_to_disk`, using the framework storage configuration:

```rust
use rupirate::sitemap::{Sitemap, SitemapError};

pub async fn store_blog(sitemap: &Sitemap) -> Result<std::path::PathBuf, SitemapError> {
    sitemap.write_to_disk("public", "sitemap.xml").await
}
```

Splitting and gzip (a `.gz` suffix) behave like `save`. Visibility comes from the disk's own configuration. The same method exists on `SitemapIndex`, and `SitemapGenerator` has a `write_to_disk` that crawls first. The disk name is resolved with `laravel::storage::disk`, so an unknown disk fails with `SitemapError::Storage`.

### Gzip output

You write a gzip-compressed sitemap by using a path that ends in `.gz`. Sitemaps.org allows `.xml.gz`:

```rust
use rupirate::sitemap::{Sitemap, SitemapError};

pub fn gzipped_blog(sitemap: &Sitemap) -> Result<Vec<u8>, SitemapError> {
    sitemap.save(Some("public/sitemap.xml.gz"))?;
    sitemap.to_gzip()
}
```

`save`, `write_to_disk`, and the split chunks all honour the `.gz` suffix, and the generated index still lists the chunk files with their `.gz` names. `to_gzip()` returns the compressed bytes directly, for when you serve the file yourself.

### Stylesheets

You make a sitemap human-readable in browsers with an XSL stylesheet. Set it on the sitemap, and it renders as a processing instruction after the XML declaration:

```rust
use rupirate::sitemap::Sitemap;

pub fn styled_blog() -> Sitemap {
    Sitemap::new("https://example.com")
        .set_stylesheet("https://example.com/sitemap.xsl")
        .add_url("/blog/hello-world")
}
```

The stylesheet is propagated to chunk sitemaps and the generated index when the sitemap splits, and to the index written by grouped writing. Set it in config with `SITEMAP_STYLESHEET`; an unset or empty value means no stylesheet. The same builder exists on `SitemapIndex` as `set_stylesheet`.

## Sitemap Indexes

You build a `<sitemapindex>` when the site has several sitemap files, for example one per section:

```rust
use rupirate::sitemap::{SitemapError, SitemapIndex};

pub fn blog_index() -> Result<String, SitemapError> {
    let index = SitemapIndex::new()
        .add("https://example.com/sitemap-posts.xml", Some("2026-12-01".into()))
        .add("https://example.com/sitemap-pages.xml", None);
    index.save("public/sitemap-index.xml")?;
    index.to_xml()
}
```

`add` takes a sitemap location and an optional last-mod date. `has_sitemap` and `get_sitemap` look entries up by `loc`, and `entries` returns every `(loc, lastmod)` pair in insertion order. Like `Sitemap`, the index is cloneable and shared: clones point at the same entry list, and `add_mut` adds without chaining, which is how you fill the shared service index.

An index holds at most 50,000 entries, and `validate()` reports relative locs, empty locs, and illegal XML characters. Rendering fails on an empty `loc`, so the index never emits a `<sitemap>` without one.

## Validating a Sitemap

You check a sitemap against the protocol with `validate()`. It returns every problem found; an empty list means the sitemap is valid:

```rust
use rupirate::sitemap::Sitemap;

pub fn check_blog(sitemap: &Sitemap) -> bool {
    for issue in sitemap.validate() {
        println!("{:?}: {}", issue.severity, issue.message);
    }
    sitemap.is_valid()
}
```

`validate()` reports empty or relative `loc`s, `loc`s over 2048 characters, bad `lastmod` formats, illegal XML characters, videos without a content or player location, empty image or news fields, invalid custom-tag or option names, and sitemaps over 50,000 URLs or 50 MB uncompressed. Each issue carries a severity: `Error` breaks the sitemap, `Warning` risks rejection. `is_valid()` is true when no errors are found; warnings do not fail it.

`validate()` also catches a `loc` with no valid host, such as `https://127.0.0.1:8080.evil.com/x`, where the port is not all digits. The same host check runs on index entries.

## Serving the Sitemap

The provider serves the shared `Sitemap` service at `GET /sitemap.xml` with content type `application/xml`. You add URLs to the service, and the route serves what you added:

```rust
use laravel::container::Inject;
use rupirate::sitemap::Sitemap;

pub async fn publish_posts(sitemap: Inject<Sitemap>) {
    sitemap.add_url_mut("/blog/hello-world");
    sitemap.add_url_mut("/blog/rust-notes");
}
```

A sitemap that cannot be rendered answers 500 with a plain-text message, instead of serving broken XML. The handler lives in `src/http.rs`.

When `SITEMAP_SERVE_INDEX` is true, the provider also serves the shared `SitemapIndex` service at `GET /sitemap-index.xml`. You fill the index with `add_mut` on the resolved service, and the route serves it the same way.

## Generating from the Console

You generate the sitemap file from the console with `sitemap:generate`. The command lives in `src/commands.rs`:

```bash
cargo run -- sitemap:generate
cargo run -- sitemap:generate --output sitemap.xml
cargo run -- sitemap:generate --crawl
cargo run -- sitemap:generate --crawl --max-pages 50
cargo run -- sitemap:generate --sort
```

With `--crawl`, the command prints how many pages it visited, how many URLs it found, how many fetches failed, and how many URLs `robots.txt` skipped, then writes the file and prints the path and URL count. `--max-pages` overrides the configured maximum for that run only. `--sort` sorts the URLs alphabetically before writing. `--output` writes a different path than the configured one.

## Crawling Your Site

You crawl the blog instead of listing its URLs by hand. The crawler starts at the sitemap base URL, follows same-host links, and adds every HTML page it finds:

```rust
use rupirate::sitemap::{CrawlReport, Sitemap};

pub async fn crawl_blog() -> CrawlReport {
    let sitemap = Sitemap::new("https://example.com");
    rupirate::sitemap::crawl(&sitemap, 200).await
}
```

`crawl` stops after 200 fetches. Non-HTML responses and asset links (images, stylesheets, scripts, PDFs, archives) are skipped without a fetch error, and a page that fails to fetch is counted and skipped, never fatal. The crawler runs inside the application context (a request, a command, or `Application::scope`), because the framework HTTP client panics outside it.

For full control you use `crawl_with_options` with a `CrawlOptions` value:

```rust
use rupirate::sitemap::{crawl_with_options, CrawlOptions, CrawlReport, Sitemap};

pub async fn crawl_blog_tuned(sitemap: &Sitemap) -> CrawlReport {
    let options = CrawlOptions::new()
        .max_pages(200)
        .max_depth(3)
        .concurrency(10)
        .timeout_secs(10)
        .user_agent("my-blog-crawler/1.0")
        .max_body_bytes(10_000_000);
    crawl_with_options(sitemap, &options).await
}
```

The defaults are 200 pages, no depth limit (`0`), 10 concurrent requests, a 10 second timeout, and a 10,000,000 byte body cap. Pages over the body cap are still listed, but their links are not followed.

### The SitemapGenerator builder

`SitemapGenerator` is the crawl-first builder. You create one for a URL, configure it, then crawl or write:

```rust
use rupirate::sitemap::{CrawlReport, Sitemap, SitemapGenerator};

pub async fn generate_blog() -> (CrawlReport, Sitemap) {
    let generator = SitemapGenerator::create("https://example.com")
        .set_concurrency(5)
        .set_max_depth(3)
        .set_maximum_crawl_count(100);
    let report = generator.crawl().await;
    let sitemap = generator.get_sitemap().await;
    (report, sitemap)
}
```

`from_sitemap` crawls into an existing sitemap, usually the shared service sitemap, so the route sees what was crawled. `from_config` builds a generator from the package config section. `write_to_file` crawls and writes the sitemap (splitting when `max_tags_per_sitemap` is set), `write_grouped_to_file` crawls and writes grouped files with an index at the path set by `sitemap_index_path`, and `write_to_disk` crawls and writes to a named disk.

The generator holds the sitemap it fills, so you read it back with `sitemap()`. Cloning the generator clones the sitemap, which shares the same URL list. `should_crawl`, `has_crawled`, `crawl_profile`, `ignore_robots`, `user_agent`, and `timeout_secs` mirror the `CrawlOptions` settings.

### Filtering URLs and changing tags

You filter the crawl three ways: a `CrawlProfile`, a `should_crawl` closure, and a `has_crawled` callback. The profile and the closure run when a URL is queued, after the robots.txt check; the callback runs after the page is fetched:

```rust
use rupirate::sitemap::CrawlOptions;

pub fn filtered_options() -> CrawlOptions {
    CrawlOptions::new()
        .should_crawl(|url| !url.contains("/admin"))
        .has_crawled(|url, _page| {
            if url.loc.ends_with("/pricing") {
                Some(url.priority(0.9))
            } else {
                Some(url)
            }
        })
}
```

`should_crawl` receives a candidate URL and returns `false` to skip it. `has_crawled` receives the URL tag built for a fetched page and the `CrawledPage` (final URL, status, content type); return `None` to leave the page out of the sitemap, or a modified tag to store that instead. The page links are still followed when `has_crawled` returns `None`.

A `CrawlProfile` replaces the same-host rule entirely, so it can allow subdomains or other hosts:

```rust
use rupirate::sitemap::{CrawlOptions, CrawlProfile};

pub struct SubdomainProfile;

impl CrawlProfile for SubdomainProfile {
    fn should_crawl(&self, url: &str) -> bool {
        url.contains("example.com")
    }
}

pub fn subdomain_options() -> CrawlOptions {
    CrawlOptions::new().crawl_profile(SubdomainProfile)
}
```

With no profile, only same-host URLs are crawled. The same-host check compares parsed hosts, not string prefixes, so `https://example.com.evil.com` and `https://example.com@evil.com` never pass as `example.com`. A custom profile replaces that rule, so you are responsible for what it allows.

### Robots.txt and nofollow

The crawler honours `robots.txt` by default. It fetches the seed host's `robots.txt` once per crawl and skips URLs it disallows. A missing file, a non-200 status, or a fetch failure means no restrictions: crawlers fail open on `robots.txt`.

```rust
use rupirate::sitemap::{CrawlOptions, RobotsRules};

pub fn robots_options() -> CrawlOptions {
    CrawlOptions::new().ignore_robots()
}

pub fn check_robots() -> bool {
    let rules = RobotsRules::parse("User-agent: *\nDisallow: /admin\n");
    rules.is_allowed("rupirate-sitemap", "/blog/hello-world")
}
```

The parser lives in `src/robots.rs` and follows RFC 9309 as commonly implemented: the most specific matching user-agent group wins, the longest matching rule wins, and `Allow` beats `Disallow` on a tie. You can parse a document yourself with `RobotsRules::parse` and ask `is_allowed(user_agent, path)`. `crawl_delay()` returns the declared delay for a user agent, when one exists.

The crawler also honours `nofollow`: links with `rel="nofollow"` are never followed, and a page whose meta robots tag or `X-Robots-Tag` header says `nofollow` or `none` is listed but its links are not followed. A nofollowed page still enters the sitemap; only its outgoing links are dropped.

### Redirects, depth, concurrency, and timeouts

The crawler records the final URL after redirects, not the requested one. A same-host redirect from `/old` to `/new` lists `/new` and never lists `/old`.

A redirect can land somewhere the crawl would never have queued, so the final URL passes the same checks as a queued URL: the crawl profile, your `should_crawl` filter, and `robots.txt`. A redirect to another host, or to a path your filter excludes, is dropped from the sitemap and its links are not followed. The redirect source still counts as visited.

Depth counts from the seed page at depth 0. `max_depth(3)` follows links three levels out and lists the pages found there, but does not follow their links. `max_depth(0)` means no limit. Concurrency bounds how many requests run at once (at least 1, default 10). The crawler fetches in breadth-first waves, so output order stays deterministic. Each request has its own timeout (default 10 seconds), and a request that times out counts as failed, never fatal.

Relative links resolve against the page URL, or against `<base href>` when the page declares one and it is absolute. `.` and `..` segments are normalised, so `../up` from `/blog/post` becomes `/up`. Non-HTTP schemes (`mailto:`, `tel:`, `javascript:`, `data:`, `ftp:`) are never followed.

### The crawl report

Every crawl returns a `CrawlReport` with four counts:

```rust
use rupirate::sitemap::Sitemap;

pub async fn report_blog(sitemap: &Sitemap) -> String {
    let report = rupirate::sitemap::crawl(sitemap, 200).await;
    format!(
        "visited: {}, found: {}, failed: {}, skipped by robots.txt: {}",
        report.visited, report.found, report.failed, report.skipped_robots,
    )
}
```

`visited` counts pages fetched, including pages whose fetch failed and pages that redirected. `found` counts URLs added to the sitemap. `failed` counts transport errors, timeouts, and DNS failures; those pages are skipped, and the crawl carries on. `skipped_robots` counts URLs the robots.txt rules disallowed, including redirect targets that land on a disallowed path.

## Configuration

The config section lives in `src/config.rs`. Every value comes from an environment variable, with the default shown.

| Env var | Default | Description |
|---|---|---|
| `SITEMAP_BASE_URL` | `http://localhost` | Base URL the sitemap is built for, and the crawl start. |
| `SITEMAP_DEFAULT_CHANGEFREQ` | `weekly` | Default changefreq for URLs added without one. |
| `SITEMAP_DEFAULT_PRIORITY` | `0.5` | Default priority for URLs added without one. |
| `SITEMAP_PATH` | `public/sitemap.xml` | Default output path for `sitemap:generate`. |
| `SITEMAP_CRAWL_MAX_PAGES` | `200` | Maximum pages the crawler visits. |
| `SITEMAP_STYLESHEET` | unset | XSL stylesheet URL for human-readable sitemaps. Unset means none. |
| `SITEMAP_MAX_TAGS_PER_SITEMAP` | `0` | Maximum URLs per file before `save` splits. `0` disables splitting. |
| `SITEMAP_CRAWL_TIMEOUT_SECS` | `10` | Per-request timeout in seconds for the crawler. |
| `SITEMAP_CRAWL_CONCURRENCY` | `10` | Concurrent requests the crawler makes. |
| `SITEMAP_CRAWL_MAX_DEPTH` | `0` | How deep the crawler follows links. `0` means no limit. |
| `SITEMAP_RESPECT_ROBOTS` | `true` | Whether the crawler honours `robots.txt`. |
| `SITEMAP_USER_AGENT` | `rupirate-sitemap/<crate version>` | User-Agent sent by the crawler. The default tracks the crate version (`DEFAULT_USER_AGENT`). |
| `SITEMAP_SERVE_INDEX` | `false` | Serve the shared sitemap index at `GET /sitemap-index.xml`. |

You read the section in your own code with `app.config().section::<SitemapConfig>()`. The provider builds the `Sitemap` and `SitemapGenerator` services from it, so a changed base URL flows into the route, the command, and the generator. `Sitemap::from_config(&config)` and `SitemapGenerator::from_config(&config)` build either one from a section you hold.

## API Reference

### Sitemap methods

| Method | What it does |
|---|---|
| `Sitemap::new(base_url)` | A sitemap for one base URL. A trailing `/` is stripped. |
| `add(url)` / `add_mut(url)` | Add a `Url`, chained or through `&self`. Duplicates are ignored. |
| `add_url(path)` / `add_url_mut(path)` | Add a path relative to the base URL. |
| `add_all(urls)` | Add an iterator of `Url` values. |
| `add_sitemapable(item)` / `add_sitemapables(items)` | Add models that implement `Sitemapable`. |
| `urls()` / `len()` / `is_empty()` | The stored URLs and their count. |
| `get_url(loc)` / `has_url(loc)` | Look one URL up by `loc`. |
| `sort()` / `sort_mut()` | Sort URLs alphabetically by `loc`, case-sensitive. |
| `default_changefreq(freq)` / `default_priority(p)` | Defaults for URLs added without them. |
| `set_stylesheet(url)` | The XSL stylesheet processing instruction. |
| `max_tags_per_sitemap(n)` | Split limit for `save`. `0` disables splitting. |
| `to_xml()` / `to_gzip()` | Render the XML, or the gzipped XML bytes. |
| `validate()` / `is_valid()` | Protocol problems found, and whether there are no errors. |
| `save(path)` | Write to a path, or the configured path for `None`. Splits and gzips by suffix. |
| `write_grouped_to_file(closure, index_path)` | Write one file per group, plus an index. |
| `write_to_disk(disk, path)` | Write to a named filesystem disk. |

### Url methods

| Method | What it does |
|---|---|
| `Url::new(loc)` | One entry. `loc` is the full URL. |
| `lastmod(date)` / `changefreq(freq)` / `priority(p)` | The standard fields. Priority clamps to 0.0-1.0. |
| `add_alternate(url, locale)` | An alternate language version. |
| `add_image(image)` / `add_video(video)` / `add_news(news)` | Google extension tags. |
| `add_custom_tag(name, value)` | A free-form extension element. |
| `path()` / `segments()` / `segment(n)` | Path questions, for crawl callbacks. |

`Changefreq::parse("weekly")` reads a changefreq from text, returning `None` for an unknown value.

### SitemapIndex methods

| Method | What it does |
|---|---|
| `SitemapIndex::new()` | An empty index. |
| `add(loc, lastmod)` / `add_mut(loc, lastmod)` | Add a sitemap file entry. |
| `set_stylesheet(url)` / `set_stylesheet_mut(url)` | The XSL stylesheet processing instruction. |
| `entries()` / `len()` / `is_empty()` | The stored entries and their count. |
| `get_sitemap(loc)` / `has_sitemap(loc)` | Look one entry up by `loc`. |
| `to_xml()` / `validate()` | Render the index, or check it against the protocol. |
| `save(path)` / `write_to_disk(disk, path)` | Write the index to a path or a named disk. |

### Commands

| Command | What it does |
|---|---|
| `cargo run -- sitemap:generate` | Write the configured path from the shared sitemap. |
| `cargo run -- sitemap:generate --output <path>` | Write a different path. |
| `cargo run -- sitemap:generate --crawl` | Crawl the site first, then write. |
| `cargo run -- sitemap:generate --crawl --max-pages <n>` | Crawl at most `n` pages this run. |
| `cargo run -- sitemap:generate --sort` | Sort URLs alphabetically before writing. |

## Troubleshooting

**`GET /sitemap.xml` is empty.** The route serves the shared `Sitemap` service. URLs added to a locally built `Sitemap::new(...)` never reach it. Add to the injected service with `add_url_mut`, or crawl into it with `SitemapGenerator::from_sitemap`.

**The crawl finds only the home page.** Check `robots.txt` and nofollow first, then depth: `max_depth` counts from the seed at depth 0. Pages whose links only exist after JavaScript runs are never discovered, because the crawler does not execute JavaScript.

**Crawling panics.** The crawler uses the framework HTTP client, which needs the application context. Run it in a request, a command, or `Application::scope`, not in a bare test or a `main` function.

**Rendering fails.** `to_xml()` refuses an empty `loc`, a video without a content or player location, and invalid option or custom-tag names. Run `validate()` to see every problem at once, with severities.

**The index lists chunk files that 404.** Split chunks are written beside the requested path and listed by absolute URL under the base URL. Serve that directory, and check `SITEMAP_BASE_URL` matches the public host.

## Limitations

- Pages whose links only exist after JavaScript runs are not discovered. The crawler is a plain HTTP client and does not execute JavaScript.
- `Crawl-delay` from `robots.txt` is parsed and exposed on `RobotsRules`, but the concurrent crawler does not sleep to honour it.
- `Sitemap:` directives in `robots.txt` are not read. The crawler only enforces `Allow` and `Disallow`.
- Bodies without a `Content-Length` header are buffered fully before the size cap applies, so a very large page without that header can use more memory.
- Crawling runs inside the application context only (a request, a command, or `Application::scope`). The framework HTTP client panics outside it.
- There is no generic HTTP options map for the crawler: no cookies, proxies, or client certificates. Timeout, User-Agent, and concurrency cover the common cases.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-sitemap/LICENSE).
