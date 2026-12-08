# rupirate-feed — features report

Upstream: Spatie `spatie/laravel-feed` (PHP) and Spatie's own Rust port
`spatie-laravel-feed` 0.1.3 (`spatie.be/docs/laravel-feed-rust/v1/`, docs.rs).
Verified against the live PHP views (`rss.blade.php`, `atom.blade.php`,
`json.blade.php`) and the live Rust usage, customization, and HTTP docs.

## Starting point (before the loop)

A minimal skeleton: `Feed`/`FeedItem` with title, link, summary, content,
author, and timestamps; RSS/Atom/JSON string renderers; a sync-only
registry; `GET /feed/{name}` with `?format=`. 7 tests (4 unit + 3
integration). No `DOCUMENTATION.md`. `FeedConfig.default_format` existed
but the handler ignored it.

## Gaps built

### Item fields (upstream FeedItem parity)

- `author_email` — RSS `<author>` as `Name <email>`, Atom `<email>`,
  JSON item `authors`.
- `categories` — RSS `<category>`, Atom `<category term>`, JSON `tags`.
- `enclosure` (`Enclosure { url, mime_type, length }`) — RSS
  `<enclosure>`, Atom `<link rel="enclosure">`, JSON `attachments`
  with `size_in_bytes`.
- `image` — JSON Feed item `image`.

### Feed metadata (upstream meta parity)

- `feed_url` (own URL, defaults to home page URL) — Atom id and self
  link, RSS self link, JSON `feed_url`. This fixes the old bug where
  JSON `feed_url` equalled the home page URL.
- `language` (default `en-US`) — RSS `<language>`, Atom `xml:lang`,
  JSON `language`.
- `image` — RSS `<image>` block, Atom `<logo>`, JSON `icon`.
- `favicon` — JSON `favicon`.
- `copyright` — RSS `<copyright>`, Atom `<rights>`.
- `generator` — RSS and Atom `<generator>`.
- `stylesheet` — `<?xml-stylesheet?>` instruction in RSS and Atom only.
- `updated` (explicit) — used when the feed has no items; a feed with
  items always uses its latest item.
- `format`, `discovery_type`, `content_type` — per-feed format, discovery
  media type override, whole `Content-Type` header override.

### Rendering correctness

- RSS channel now has `<atom:link rel="self">`, `<pubDate>` and
  `<lastBuildDate>`, language, copyright, generator, and image block.
- RSS item description falls back to `content` when there is no summary
  (content was previously dropped from RSS entirely).
- RSS `<guid>` carries `isPermaLink="true"` only for HTTP(S) ids.
- Atom now has self + alternate links, `<rights>`, `<logo>`,
  `<generator>`, entry categories and enclosures.
- JSON Feed now has distinct `feed_url`/`home_page_url`, `language`,
  `icon`, `favicon`, feed-level `authors` (unique item author names),
  item `authors`, `image`, `attachments`, and `tags`.
- All renderers return `Result<String, FeedError>` instead of silently
  producing bad output.

### URL resolution and validation (upstream Rust rules)

- Ids resolve against the origin (`42` on `https://example.com/feed`
  becomes `https://example.com/42`); absolute ids (`urn:post:42`) stay
  unchanged; spaces percent-encode.
- Links join against the home page URL by standard URL joining.
- Home page and feed URLs must be absolute HTTP(S); a relative feed URL
  resolves against the home page.
- Item links, enclosures, images, and stylesheets must be HTTP(S) or
  relative; `javascript:`, `ftp:`, `data:` are rejected.
- New dependency: `url = "2"` (already used by rupirate-medialibrary,
  already in the lockfile).

### Errors (`src/error.rs`)

- `FeedError`: `InvalidUrl`, `InvalidScheme`, `MissingUpdated`,
  `InvalidXmlCharacter`, `TimestampOutOfRange`, `Serialization`.
- Forbidden XML 1.0 characters are rejected, never silently deleted.
- Empty Atom feed without an explicit `updated` fails instead of
  inventing `Utc::now()`.
- RSS dates need a four-digit year; Atom and JSON accept the same date.

### Serving and loading

- `FEED_DEFAULT_FORMAT` is now honored (was ignored). Format
  precedence: `?format=` > feed `.format(...)` > `FEED_DEFAULT_FORMAT`
  > RSS.
- HEAD requests serve the same status and headers with an empty body.
- Async loaders: `register_async`, `register_fallible` (loader errors
  keep their status), `register_items` (fixed metadata + item loader).
  The testbed's own comment noted the sync-only builder could not query
  the database; it can now.
- `Feedable` trait converts application models into items;
  `Feed::items_from` and `register_items` accept it. `FeedItem`
  implements it, so the same calls accept plain items.
- `FeedRegistry::has`, `unregister`, `names`; re-registering a name
  replaces the earlier builder (documented).
- `Feed::discovery_link()` and `discovery_links(&[&Feed])` render
  `<link rel="alternate">` tags in order, without loading entries.
- Custom renderers via `Feed::renderer(...)` / `FeedRenderer` (a
  closure, the Rust equivalent of upstream's custom view); the response
  keeps the requested format's media type.
- `Feed::to_response(format)` builds the HTTP response, including the
  `content_type` override.

## Deliberately not built

- Response caching. Upstream does not cache either ("The package does
  not cache or share loaded entries between requests"). Add caching in
  application middleware.
- MiniJinja template views (`feed.view`). Upstream Rust renders a named
  template; here a custom renderer closure covers the same ground (the
  application renders any template inside the closure). Documented in
  DOCUMENTATION.md.
- A `register_feed(router, path, feed, loader)` free function. The
  provider's named-feed registry covers the same registrations at
  `/feed/{name}`; an application that needs its own path can call
  `Feed::to_response` from its own handler.
- Upstream Rust defaults to Atom; this crate defaults to RSS (the
  original crate's behavior, kept for the existing route and tests).
- HTML sanitizing. Upstream does not sanitize either ("HTML is not
  sanitized. Supply content safe for your audience."). Content is
  escaped for XML and JSON.

## Design defaults (mine, not the user's)

- Unknown `?format=` values and unknown `FEED_DEFAULT_FORMAT` values
  fall back to RSS instead of erroring.
- RSS `<author>` renders as `Name <email>` (upstream PHP order), not
  the RSS-spec email-first form.
- RSS description is the summary, or the content when there is no
  summary; JSON `content_html` is the content, or the summary when
  there is no content.
- An item without `.updated(...)` defaults to the moment it was built.
- `Feed::new` stays infallible; URL validation happens at render time
  and surfaces as `FeedError` (500 on the route).
