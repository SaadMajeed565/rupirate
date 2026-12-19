# rupirate-markdown

[![crates.io](https://img.shields.io/crates/v/rupirate-markdown.svg)](https://crates.io/crates/rupirate-markdown)
[![downloads](https://img.shields.io/crates/d/rupirate-markdown.svg)](https://crates.io/crates/rupirate-markdown)
[![license](https://img.shields.io/crates/l/rupirate-markdown.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-markdown/LICENSE)
[![docs.rs](https://docs.rs/rupirate-markdown/badge.svg)](https://docs.rs/rupirate-markdown)

GitHub-flavored Markdown rendering with heading anchors, front matter, autolinks, and a sanitization policy that is safe for untrusted input by default.

## Features

- GitHub-flavored Markdown: tables, strikethrough, task lists, footnotes, alerts, and bare-URL autolinks, each toggleable.
- Safe by default: raw HTML is escaped, link and image URLs are restricted to safe schemes (obfuscated spellings included), and output passes an allowlist sanitizer as defense in depth.
- Trusted authors can keep allowlisted raw HTML; fully trusted documents can opt out explicitly.
- Heading slug anchors with deduplication, optional `#` permalinks, and a headings list for tables of contents.
- YAML front matter parsed into values and stripped from the output.
- Three ways in: inject the `Markdown` renderer, use the `markdown` MiniJinja filter, or drop an `about.md` in your views directory.
- Plain-text extraction for excerpts and search indexes.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["markdown"] }
```

```bash
# Or with cargo:
cargo add rupirate --features markdown
```

Or install the crate directly:

```toml
[dependencies]
rupirate-markdown = "0.1.1"
```

Examples use the facade paths (`rupirate::markdown::...`). If you installed the crate directly, use `rupirate_markdown::...` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-markdown = "0.1.1"
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::markdown::MarkdownServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(MarkdownServiceProvider);
});
```

The provider registers one shared `Markdown` renderer built from the `MARKDOWN_*` settings below, the `.md` view engine, and the `markdown` MiniJinja filter. It ships no migrations.

## Quick Start

This example is a blog rendering a post body written by its authors. Inject the renderer in a handler and pass the HTML to your view:

```rust
use laravel::container::Inject;
use laravel::view::View;
use rupirate::markdown::Markdown;

struct Post {
    title: String,
    body: String,
}

async fn show(markdown: Inject<Markdown>, post: Post) -> View {
    let document = markdown.render_document(&post.body).unwrap();
    view("posts.show", data! { title => post.title })
        .with_html("body", document.into_html())
}
```

Or render in a template with the filter, `{{ post.body|markdown }}`, or make the whole page Markdown: `resources/views/about.md` renders as `view("about")`, front matter and all.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MARKDOWN_RAW_HTML` | `escape` | `escape` raw HTML as text, `sanitize` keep allowlisted tags, or `unsafe` verbatim for trusted input only |
| `MARKDOWN_HEADING_ANCHORS` | `true` | Headings get slug `id` anchors |
| `MARKDOWN_HEADING_PERMALINKS` | `false` | Append a `#` permalink link inside each heading |
| `MARKDOWN_FRONT_MATTER` | `true` | Parse and strip `---` front matter blocks |
| `MARKDOWN_AUTOLINKS` | `true` | Bare URLs and email addresses become links |
| `MARKDOWN_EXTERNAL_LINKS_NEW_TAB` | `false` | External links open in a new tab |
| `MARKDOWN_VIEW_ENGINE` | `true` | Register the `.md` view engine |
| `MARKDOWN_MAX_INPUT_BYTES` | `4194304` | Largest document, in bytes |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-markdown/DOCUMENTATION.md) for the full guide: options, the sanitization policies, front matter, heading anchors, and the view engine.

## Limitations

- No server-side syntax highlighting: code blocks carry `language-*` classes for a client-side highlighter such as highlight.js or Shiki.
- Front matter parses a YAML subset (scalars, lists, one nested level, block scalars); anchors and tags are rejected.
- Markdown views are static documents; view data is not interpolated into them.
- With the view engine on, an `about.md` beside an `about.html` wins for `view("about")`, because the framework tries the newest extension first.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-markdown/LICENSE).
