# rupirate-comments

[![crates.io](https://img.shields.io/crates/v/rupirate-comments.svg)](https://crates.io/crates/rupirate-comments)
[![downloads](https://img.shields.io/crates/d/rupirate-comments.svg)](https://crates.io/crates/rupirate-comments)
[![license](https://img.shields.io/crates/l/rupirate-comments.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-comments/LICENSE)
[![docs.rs](https://docs.rs/rupirate-comments/badge.svg)](https://docs.rs/rupirate-comments)

Polymorphic comments for Laravel Rust. You attach comments to any model by naming a subject (a morph type and id, such as a blog post) and an author (a registered user, or a guest name when you allow it). Replies thread under their parent, new comments wait in a moderation queue by default, and reactions, a spam gate, and an edit/delete policy cover the rest. The package is headless: it ships services and tables, and your application owns its endpoints and its authorization.

## Features

- Comments on any model through a polymorphic `Subject`, with threaded replies and a depth cap.
- A moderation state machine (`pending`, `approved`, `rejected`, `spam`) with a pending queue. Spam must pass review again before it can appear.
- Toggle reactions (`like`, `heart`, any short token) with counts and a per-author cap.
- A `SpamGate` hook for honeypot, rate-limit, and word-list checks, and a `CommentPolicy` hook for who may edit or delete.
- Guest comments behind a config switch. A guest name never proves ownership.
- Soft delete with moderator restore, plus hard purge for erasure requests.
- Bodies stored raw and escaped on render with `body_html`, so a script tag in a comment renders as text.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["comments"] }
```

```bash
# Or with cargo:
cargo add rupirate --features comments
```

Or install the crate directly:

```toml
[dependencies]
rupirate-comments = "0.1.1"
```

Examples use the facade paths (`rupirate::comments::...`). If you installed the crate directly, use `rupirate_comments::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::comments::CommentsServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(CommentsServiceProvider);
});
```

Then run the migrations:

```bash
cargo run -- migrate
```

The provider registers `Comments`, `Moderation`, and `Reactions` as singletons built from your configuration, and adds the migration that creates the `comments` and `comment_reactions` tables. It registers no routes.

## Quick Start

Ada comments on blog post `42`. Approval is required by default, so her comment waits until a moderator approves it:

```rust
use laravel::resolve;
use rupirate::comments::{Author, CommentStatus, Comments, CommentsResult, Moderation, Subject};

async fn example() -> CommentsResult<()> {
    let comments = resolve::<Comments>().await?;
    let moderation = resolve::<Moderation>().await?;

    // Build both identities on the server, never from request input.
    let subject = Subject::new("post", 42)?;
    let ada = Author::registered("user", 7)?;

    let comment = comments.post(&subject, &ada, "Great write-up!").await?;
    assert_eq!(comment.status(), Some(CommentStatus::Pending));

    moderation.approve(comment.id).await?;

    for node in comments.thread(&subject).await? {
        println!("{}", node.comment.body_html());
    }

    Ok(())
}
```

**Note:** Build the subject from the model being shown and the author from the authenticated user. A request that can name its author id can post as anyone.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `COMMENTS_REQUIRE_APPROVAL` | `true` | New comments wait in the moderation queue. |
| `COMMENTS_ALLOW_GUESTS` | `false` | Guests may comment with a display name. |
| `COMMENTS_MAX_BODY_CHARS` | `5000` | Longest body accepted, in characters. Clamped to `1..=100000`. |
| `COMMENTS_MAX_DEPTH` | `5` | Deepest reply nesting. A root comment is depth 0. Clamped to `0..=32`. |
| `COMMENTS_REACTIONS` | `true` | Reactions are enabled. |
| `COMMENTS_REAPPROVE_ON_EDIT` | `true` | Editing an approved comment re-queues it for moderation. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-comments/DOCUMENTATION.md) for the full guide: subjects and authors, posting and threading, moderation, reactions, the spam gate, policies, rendering, and the API reference.

## Limitations

- Headless by design: no routes, no components, no notifications. Your handlers call the services and decide who may moderate.
- Subject and author ids are `i64`. Models with string or UUID keys need an integer mapping of your own.
- One thread read assembles at most 1000 visible rows (`MAX_THREAD_ROWS`). Larger conversations page through `for_subject`.
- The spam gate is synchronous. Run slow checks, such as an external spam service, before calling `post`, or cache their decision.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-comments/LICENSE).
