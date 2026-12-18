# rupirate-comments

Polymorphic comments on any model, for Laravel Rust.

A comment points at a subject (a morph type and id, such as a post) and an author (a registered user, or a guest name when you allow it). Replies thread under their parent to a capped depth, new comments wait in a moderation queue by default, and reactions, a spam gate, and an edit/delete policy hook cover the rest of a comment system's moving parts. It is built in the shape of `spatie/laravel-comments` for Laravel PHP, rebuilt headless in Rust: there are no bundled routes or components, so your application owns its endpoints and its authorization. It is not affiliated with Spatie or Laravel.

## Features

- Comments on any model through a polymorphic `Subject`; threaded replies with a depth cap.
- Moderation state machine (`pending`, `approved`, `rejected`, `spam`) with a pending queue; spam must pass review again before it can appear.
- Toggle reactions (`like`, `heart`, any short token) with counts and a per-author cap.
- A `SpamGate` hook for honeypot, rate-limit, and word-list checks, and a `CommentPolicy` hook for who may edit or delete.
- Guest comments behind a config switch; a guest name never proves ownership.
- Soft delete with moderator restore, plus hard purge for erasure requests.
- Bodies stored raw and escaped on render with `body_html`, so a script tag in a comment renders as text.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["comments"] }
```

```bash
# Or with cargo:
cargo add rupirate --features comments
```

Examples use the facade paths (`rupirate::comments::`). If you installed the crate directly, use `rupirate_comments::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-comments = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-comments = { path = "../rupirate-comments" }
```

Register the provider, then run the migrations:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::comments::CommentsServiceProvider);
})
```

```bash
laravel migrate
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package. Build the subject from the model being shown and the author from the authenticated user, on the server. Never take either from request input: a request that can name its author id can post as anyone.

```rust
use rupirate::comments::{Author, Comments, Moderation, Subject};

let comments = Comments::new(); // approval required by default
let subject = Subject::new("post", post.id)?;
let author = Author::registered("user", current_user.id)?;

let comment = comments.post(&subject, &author, "Great write-up!").await?;
// comment.status() is Pending until a moderator approves it:
Moderation::new().approve(comment.id).await?;

// Read the conversation as a tree and render it escaped:
for node in comments.thread(&subject).await? {
    println!("{}", node.comment.body_html());
    for reply in &node.replies {
        println!("  {}", reply.comment.body_html());
    }
}
```

Replies, reactions, editing, and the spam gate are covered in the full guide.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `COMMENTS_REQUIRE_APPROVAL` | `true` | New comments wait in the moderation queue. |
| `COMMENTS_ALLOW_GUESTS` | `false` | Guests may comment with a display name. |
| `COMMENTS_MAX_BODY_CHARS` | `5000` | Longest body accepted, in characters. |
| `COMMENTS_MAX_DEPTH` | `5` | Deepest reply nesting; a root comment is depth 0. |
| `COMMENTS_REACTIONS` | `true` | Reactions are enabled. |
| `COMMENTS_REAPPROVE_ON_EDIT` | `true` | Editing an approved comment re-queues it for moderation. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-comments/DOCUMENTATION.md) for the full guide: subjects and authors, posting and threading, moderation, reactions, the spam gate, policies, rendering, and deletion.

## Limitations

- Headless by design: no routes, no components, no notifications. Your handlers call the services and decide who may moderate.
- Subject and author ids are `i64`. Models with string or UUID keys need an integer mapping of your own.
- One thread read assembles at most 1000 visible rows (`MAX_THREAD_ROWS`); larger conversations page through `for_subject`.
- The spam gate is synchronous. Run slow checks, such as an external spam service, before calling `post` or cache their decision.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-comments/LICENSE).
