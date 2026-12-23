# rupirate-markdown

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Rendering in a Handler](#rendering-in-a-handler)
- [Markdown Views](#markdown-views)
- [The Template Filter](#the-template-filter)
- [Front Matter](#front-matter)
- [Heading Anchors](#heading-anchors)
- [Sanitization](#sanitization)
  - [Escape raw HTML](#escape-raw-html)
  - [Allow sanitized HTML](#allow-sanitized-html)
  - [Unsafe](#unsafe)
- [Options](#options)
- [Plain Text](#plain-text)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Markdown](#markdown)
  - [Options and results](#options-and-results)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-markdown` renders Markdown to safe HTML for your Laravel Rust app: a renderer service you inject, a template filter, and a `.md` view engine. GitHub-flavored Markdown is on by default, and raw HTML is escaped, so the same renderer serves trusted post bodies and untrusted comments.

The running example in this guide is a blog rendering post bodies written by its authors, with comments rendered from untrusted input. The same renderer serves both, because the default policy is safe for untrusted Markdown.

The package has one type per concept. `MarkdownServiceProvider` wires it into the application, `Markdown` renders, `MarkdownOptions` holds every toggle, `Sanitizer` is the raw-HTML policy, `FrontMatter` is a document's parsed `---` block, `Document` and `Heading` are what rendering returns, and `MarkdownConfig` is the environment section.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["markdown"] }
```

```bash
# Or with cargo:
cargo add rupirate --features markdown
```

Or install the crate directly:

```toml
[dependencies]
rupirate-markdown = "0.2.0"
```

Examples use the facade paths (`rupirate::markdown::...`). If you installed the crate directly, use `rupirate_markdown::...` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-markdown = "0.2.0"
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::markdown::MarkdownServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(MarkdownServiceProvider);
});
```

The provider registers one shared `Markdown` renderer built from the environment, the `.md` view engine, and the `markdown` MiniJinja filter. An unknown `MARKDOWN_RAW_HTML` value fails the boot instead of silently changing the sanitization policy.

## Getting Started

Render a string wherever you need HTML:

```rust
use rupirate::markdown::Markdown;

let markdown = Markdown::default();
let html = markdown.render("# Hello\n\nSome **bold** text and a table:\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
```

The defaults are GitHub-flavored Markdown: tables, strikethrough, task lists, footnotes, alert blockquotes, bare-URL autolinks, heading anchors, and front matter. Raw HTML is escaped, so the output is safe to display unescaped even when the Markdown came from a user.

## Rendering in a Handler

Inject the shared renderer and hand the HTML to your view as markup. The source is `src/markdown.rs`:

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

`render_document` returns the HTML, the parsed front matter, and the headings, and reports the two failures rendering can have: a document over the size cap, and front matter that does not parse. The infallible `render` returns just the HTML and degrades those cases to escaped text, which suits template filters.

For one surface with different rules, such as comments without heading anchors, build a renderer with its own options:

```rust
use rupirate::markdown::{Markdown, MarkdownOptions};

let comments = Markdown::new(
    MarkdownOptions::default()
        .heading_anchors(false)
        .front_matter(false),
);
```

## Markdown Views

A Markdown file in your views directory is a view. `resources/views/about.md`:

```markdown
---
title: About us
---

# About us

We build **things**.
```

renders through the engine in `src/engine.rs` when you return `view("about")`. Front matter is stripped, headings get anchors, and a plain-text render, such as an email text body, gets plain text instead of HTML.

**Note:** The framework tries the most recently registered view extension first. With the Markdown engine registered, an `about.md` beside an `about.html` wins for `view("about")`. Set `MARKDOWN_VIEW_ENGINE=false` if that is not what you want.

Markdown views are static documents; view data is not interpolated into them. For a page that mixes data and Markdown, render in the handler as above, or use the filter.

## The Template Filter

In a MiniJinja template, the `markdown` filter renders a value in place:

```html
<article>{{ post.body|markdown }}</article>
```

The output is marked safe, so it is not escaped a second time. It uses the application's renderer and policy, the same one injection gives you.

## Front Matter

A leading `---` block is parsed and removed from the output. The parser in `src/front_matter.rs` covers the subset front matter uses: scalars, inline and block lists, one level of nested mapping, and `|` / `>` block scalars.

```rust
let document = markdown.render_document(&post.body)?;
let title = document.front_matter().title();
let draft = document.front_matter().get_bool("draft").unwrap_or(false);
let tags = document.front_matter().get("tags");
```

Values are JSON values, so they drop straight into view data with `document.front_matter().values()`. Dates stay strings, anchors and tags are rejected with a clear error, and a document that starts with an unclosed `---` is not front matter at all; it renders as the thematic break it is.

## Heading Anchors

Headings get GitHub-style slug ids, deduplicated with `-1`, `-2`, and so on:

```markdown
# Getting Started!
## Getting Started
```

renders `id="getting-started"` and `id="getting-started-1"`. Unicode letters are kept, so `## Café & Bar` becomes `id="café-bar"`. Turn on `heading_permalinks` to append a `#` link inside each heading, or read `document.headings()` to build a table of contents:

```rust
for heading in document.headings() {
    println!("{} {} {}", heading.level, heading.id, heading.text);
}
```

With `heading_attributes` on, `# Title {#custom .note}` sets the id and class explicitly. Only `id` and `class` survive; event handlers and other attributes are dropped.

## Sanitization

The policy lives in `src/options.rs` (`Sanitizer`) and is enforced in `src/render.rs` and `src/sanitizer.rs`. There are three policies, and the choice is always explicit.

### Escape raw HTML

The default. Raw HTML in the Markdown is shown as text, link and image URLs are restricted to `http`, `https`, `mailto`, `tel`, relative URLs, and `data:image` for images, and the generated HTML passes through an allowlist sanitizer as defense in depth.

Obfuscated spellings do not slip through: entity-encoded, tab- and newline-split, and control-prefixed `javascript:` URLs are recognized and refused, and the link unwraps to its label text. Use this policy for comments and any other untrusted input.

### Allow sanitized HTML

For trusted authors who occasionally need a callout div or a table the Markdown syntax cannot express:

```rust
use rupirate::markdown::{Markdown, MarkdownOptions, Sanitizer};

let markdown = Markdown::new(
    MarkdownOptions::default().sanitizer(Sanitizer::AllowSanitizedHtml),
);
```

Allowlisted tags and attributes survive; scripts, frames, forms, event handlers, unsafe URLs, and style expressions are stripped by the sanitizer. A raw `<input>` can only ever become a disabled checkbox.

### Unsafe

No sanitization at all: raw HTML verbatim, URLs unfiltered.

**Warning:** `Sanitizer::Unsafe` on user input is an XSS hole by design. It exists for Markdown you fully trust, such as your own documentation files, and for nothing else.

External links get `rel="noopener noreferrer"` under every policy, and open in a new tab when `external_links_new_tab` is on.

## Options

`MarkdownOptions` is a builder; every extension has a method. The defaults and the strict-CommonMark starting point:

| Option | Default | Meaning |
|---|---|---|
| `tables` | on | Pipe tables with alignment |
| `strikethrough` | on | `~~text~~` |
| `task_lists` | on | `- [ ]` checkboxes, rendered disabled |
| `footnotes` | on | `[^1]` references and definitions |
| `autolinks` | on | Bare URLs and emails become links |
| `alerts` | on | `> [!NOTE]` alert blockquotes |
| `heading_anchors` | on | Slug `id` on headings |
| `heading_permalinks` | off | `#` link inside headings |
| `heading_attributes` | off | `{#id .class}` heading attributes |
| `front_matter` | on | Parse and strip `---` blocks |
| `smart_punctuation` | off | Smart quotes, dashes, ellipses |
| `definition_lists` | off | Term and `: definition` lists |
| `math` | off | `$inline$` and `$$display$$` math spans for KaTeX |
| `superscript` / `subscript` | off | `^super^` and `~sub~` |
| `wikilinks` | off | Obsidian-style `[[links]]` |
| `external_links_new_tab` | off | External links open in a new tab |
| `sanitizer` | escape | The raw-HTML policy above |
| `max_input_bytes` | 4 MiB | Largest document |

`MarkdownOptions::commonmark()` turns every extension off. Code blocks carry `language-*` classes, such as `language-rust`, for a client-side highlighter; there is no server-side highlighting.

## Plain Text

`to_text` extracts plain text with block structure kept as line breaks, for excerpts, search indexes, and meta descriptions:

```rust
let excerpt = markdown.to_text(&post.body);
```

Front matter is stripped and formatting is removed; link labels stay, URLs go.

## Configuration

The environment section is `MarkdownConfig` in `src/config.rs`. It covers the application-wide knobs; per-surface differences belong in `MarkdownOptions` in code.

| Env | Default | Meaning |
|---|---|---|
| `MARKDOWN_RAW_HTML` | `escape` | `escape`, `sanitize`, or `unsafe` |
| `MARKDOWN_HEADING_ANCHORS` | `true` | Headings get slug `id` anchors |
| `MARKDOWN_HEADING_PERMALINKS` | `false` | Append a `#` permalink link inside each heading |
| `MARKDOWN_FRONT_MATTER` | `true` | Parse and strip `---` front matter blocks |
| `MARKDOWN_AUTOLINKS` | `true` | Bare URLs and email addresses become links |
| `MARKDOWN_EXTERNAL_LINKS_NEW_TAB` | `false` | External links open in a new tab |
| `MARKDOWN_VIEW_ENGINE` | `true` | Register the `.md` view engine |
| `MARKDOWN_MAX_INPUT_BYTES` | `4194304` | Largest document, in bytes |

## API Reference

### Markdown

| Method | What it does |
|---|---|
| `Markdown::default()` | A renderer with GitHub-flavored defaults, safe for untrusted input. |
| `Markdown::new(options)` / `options()` | A renderer with your own `MarkdownOptions`, or read them back. |
| `render(input)` | HTML only. Infallible: failures degrade to escaped text. |
| `render_html(input)` | The same HTML as a framework `Html` value. |
| `render_document(input)` | A `Document` with HTML, front matter, and headings, or a `MarkdownError`. |
| `to_text(input)` | Plain text with block structure kept as line breaks. |

### Options and results

| Type | What it is |
|---|---|
| `MarkdownOptions` | Every extension toggle as a builder method. `commonmark()` turns every extension off. |
| `Sanitizer` | The raw-HTML policy: `EscapeRawHtml` by default, `AllowSanitizedHtml`, or `Unsafe`. `Sanitizer::parse(..)` reads the env spelling. |
| `Document` | `html()`, `into_html()`, `front_matter()`, and `headings()`. |
| `Heading` | One heading: level, slug id, and text. |
| `FrontMatter` | The parsed `---` block: `get`, `get_str`, `get_bool`, `title`, `keys`, `values`, `raw`. |
| `MarkdownConfig` | The `MARKDOWN_*` section, with `options()` turning it into renderer options. |
| `MarkdownEngine` | The `.md` view engine. |
| `MarkdownError` | Size-cap and front-matter failures. |

## Limitations

- No server-side syntax highlighting: code blocks carry `language-*` classes for a client-side highlighter such as highlight.js or Shiki.
- Front matter parses a YAML subset (scalars, lists, one nested level, block scalars); anchors and tags are rejected.
- Markdown views are static documents; view data is not interpolated into them.
- With the view engine on, an `about.md` beside an `about.html` wins for `view("about")`, because the framework tries the newest extension first.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-markdown/LICENSE).
