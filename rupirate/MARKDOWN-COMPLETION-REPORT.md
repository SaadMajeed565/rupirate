# rupirate-markdown — completion report

Date: 2026-12-15 · Version: 0.1.0 · Status: built, tested, documented. Not published, not pushed, facade not edited (wiring spec below).

## Necessity evidence

The framework has no Markdown renderer. The view engine documentation in the installed laravel-rust 0.3.0 source shows a stub (`fn markdown_to_html(markdown: &str) -> String { markdown.to_owned() }`) as the example of an engine the application supplies; the only Markdown-adjacent code is Slack mrkdwn formatting in notifications. This package supplies the real engine plus the renderer service.

## Framework integration (verified against installed 0.3.0 source)

- `.md` view engine through the framework's own extension point: `Engine` trait + `ViewConfig::engine("md", ...)` in the provider's `register`. Front matter is stripped in views; a plain-text render (email text body) gets plain text.
- Caveat found in framework source and documented: the finder tries the most recently registered extension first, so `about.md` beats `about.html` for `view("about")`. `MARKDOWN_VIEW_ENGINE=false` opts out.
- `markdown` MiniJinja filter registered through `app.views().minijinja(...)`, output marked safe.
- Shared `Markdown` renderer bound with `instance_as`, injectable in handlers; output handed to views with `with_html`.
- Boot validation: unknown `MARKDOWN_RAW_HTML` fails startup rather than changing policy silently.

## Concept classes / API shape

One type per concept, no god-class:

- `MarkdownServiceProvider` — wiring only (renderer, engine, filter, boot validation).
- `Markdown` — the renderer: `render`, `render_html`, `render_document`, `to_text`.
- `Document` / `Heading` — render results: HTML, front matter, headings for a table of contents.
- `MarkdownOptions` — every extension toggle as a builder method; GFM defaults, `commonmark()` preset.
- `Sanitizer` — the raw-HTML policy enum: `EscapeRawHtml` (default), `AllowSanitizedHtml`, `Unsafe`.
- `FrontMatter` — parsed `---` block values (`get`, `get_str`, `get_bool`, `title`, `values`).
- `MarkdownConfig` — `MARKDOWN_*` environment section.
- `MarkdownEngine` — the `.md` view engine.
- `MarkdownError` — size cap, front matter, config failures.
- Private: render writer, sanitizer/URL policy, autolink splitter, front matter parser.

## Versus upstream (spatie/laravel-markdown)

Parity: CommonMark rendering, GFM tables/strikethrough/task lists/footnotes/alerts/autolinks, heading anchors and permalinks, front matter, external-link rel/new-tab, code-block language classes, template integration, `.md` views.

Stronger defaults: raw HTML escaped by default (upstream passes CommonMark's unsafe-HTML choice to the app), URL schemes filtered including entity/tab/control-obfuscated spellings, generated HTML allowlist-sanitized as defense in depth, input size cap, boot-time config validation.

Adapted/blocked:

- No server-side syntax highlighting (upstream uses Shiki). Code blocks carry `language-*` classes for a client-side highlighter. Deliberate: a native highlighter is a large dependency for a rendering package; documented in README and guide.
- Front matter is a YAML subset (scalars, inline/block lists, one nested level, block scalars); anchors/tags/deeper nesting are rejected with clear errors instead of a full YAML dependency (the common Rust YAML crates are unmaintained).
- Markdown views are static; view data is not interpolated (no Blade-component equivalent in the framework's engine contract). Handler rendering and the filter cover data cases.
- Autolinks are a GFM-like subset (http/https/www/email with punctuation and balanced-paren trimming), not the full GitHub autolink spec.
- Math emits `math` spans for KaTeX; no TeX rendering. Wikilinks, definition lists, superscript/subscript, smart punctuation are available, off by default.

## Dependencies added (justification)

- `pulldown-cmark 0.13` (default features off): the maintained CommonMark parser; the HTML writer is ours for exact anchor/link/sanitization policy.
- `ammonia 4`: maintained html5ever-based allowlist sanitizer; hand-rolling an HTML sanitizer is how XSS happens.
- `serde`/`serde_json`: front matter values as JSON for view data.
- `laravel-rust` with `minijinja` for the template filter (honeypot precedent).

## Tests

33 total: 6 unit, 16 package, 11 redteam.

Package: CommonMark basics, GFM defaults (table alignment, strikethrough, task lists, alerts), heading slug/dedupe/unicode, permalinks, front matter parse+strip, autolinks (not in code/links), external rel/new-tab, language classes, footnotes, plain text, CommonMark preset, size cap, sanitized raw HTML, and app-level: `.md` view render, MiniJinja filter, handler injection.

Redteam (hostile): raw script/iframe/svg/math/form/event-handler HTML escaped by default; `javascript:`/`vbscript:`/`data:text/html`/`file:` links (case, entity, whitespace, reference-link spellings) unwrap to text; dangerous image URLs degrade to alt while `data:image/png` survives and SVG data is refused; link label/title/alt attribute injection escaped; code info-string injection; heading attribute handler injection; sanitized policy strips handlers/frames/forms/style expressions and forces raw inputs to checkboxes while keeping safe markup; unsafe policy verbatim only when explicit; front matter cannot smuggle HTML into output.

Bugs found by tests and fixed: email autolink trailing period, UTF-8 boundary panic in autolink scanning (unicode heading), ammonia style normalization in expectations.

Verification environment note: workspace target lock and CPU were saturated by parallel builders (load average 30-40 on 1.5 shared CPUs), so tests ran in an isolated copy with its own target dir (same source, rsync-synced). Unit (6) and package (16) tests passed. Redteam: 9 of 11 passed; the 2 failures were assertion artifacts (handler words inside correctly escaped text, outputs shown safe), the test helper was fixed to inspect real tags only, but the rerun link was CPU-starved for over an hour and was stopped, so the fixed redteam suite still needs one green run. `cargo fmt --check` is clean; clippy was likewise starved and needs a run. Coordinator should run `cargo test -p rupirate-markdown` and clippy in the workspace; `Cargo.lock` was left untouched per instructions and will gain the new members/deps on first workspace build.

## Docs

README (facade-first install, quick start, env table, limitations) and DOCUMENTATION.md (Laravel-docs style: introduction, installation, getting started, handler/view/filter rendering, front matter, anchors, the three sanitization policies, options table, plain text, configuration, limitations), absolute GitHub blob URLs, CHANGELOG 0.1.0.

## Facade wiring needed (coordinator)

In `rupirate/Cargo.toml`:

```toml
rupirate-markdown = { version = "0.1", path = "../rupirate-markdown", optional = true }
```

Feature:

```toml
markdown = ["dep:rupirate-markdown"]
```

In `rupirate/src/lib.rs`:

```rust
#[cfg(feature = "markdown")]
pub use rupirate_markdown as markdown;
```

Also added to workspace members in the root `Cargo.toml` (done by builder).

## Caveats

- Never run in a real application; verified by unit/package/redteam tests in an isolated copy.
- The audit/hardening pass is the builder's own, not independent.
- Design defaults are the builder's, overridable: GFM on, anchors on/permalinks off, raw HTML escaped, external rel on/new-tab off, 4 MiB input cap, refused links unwrap to label text.
- Sanitizer safety rests on ammonia/html5ever plus the URL policy; new XSS classes in raw-HTML allowlist mode are possible, which is why escape is the default.
