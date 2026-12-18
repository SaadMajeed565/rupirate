# rupirate-comments

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Subjects and Authors](#subjects-and-authors)
- [Posting and Replying](#posting-and-replying)
- [Reading Comments](#reading-comments)
- [Moderation](#moderation)
- [Reactions](#reactions)
- [The Spam Gate](#the-spam-gate)
- [Editing and Deleting](#editing-and-deleting)
- [Rendering](#rendering)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You add comments to any model with three services. `Comments` posts, replies, lists, threads, edits, and soft-deletes. `Moderation` runs the pending queue and moves comments between `pending`, `approved`, `rejected`, and `spam`. `Reactions` toggles `like`-style reactions and counts them.

Two small types carry identity. A `Subject` names what is commented on, and an `Author` names who wrote it. Both are built from server-side data, as the next sections show.

The running example is a blog post with signed-in readers. The post is subject `("post", post.id)` and each reader is author `("user", user.id)`.

> [!WARNING]
> Build subjects and authors on the server, never from request input. A request that can name its author id can post as anyone, and a request that can name any subject type can comment on models that were never meant to take comments.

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

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::comments::CommentsServiceProvider);
})
```

Then create the `comments` and `comment_reactions` tables:

```bash
laravel migrate
```

The provider registers the three services for injection and adds the migrations. It registers no routes. Your handlers call the services and decide who may post and who may moderate.

## Getting Started

You post a comment with a subject, an author, and a body:

```rust
use rupirate::comments::{Author, Comments, Subject};

let comments = Comments::new();
let subject = Subject::new("post", post.id)?;
let author = Author::registered("user", current_user.id)?;

let comment = comments.post(&subject, &author, "Great write-up!").await?;
```

Approval is required by default, so the comment is `Pending` and readers do not see it yet. A moderator approves it:

```rust
use rupirate::comments::Moderation;

Moderation::new().approve(comment.id).await?;
```

You read the conversation as a tree and render each body escaped:

```rust
for node in comments.thread(&subject).await? {
    println!("{}", node.comment.body_html());
}
```

For a trusted, signed-in community you can turn approval off with `Comments::new().require_approval(false)` or the `COMMENTS_REQUIRE_APPROVAL` setting. Injected services come from configuration; services you build in code take the builder-style setters shown throughout this guide.

## Subjects and Authors

`Subject` and `Author` live in `src/comment.rs`. A subject is a morph type and an id:

```rust
let subject = Subject::new("post", post.id)?;
```

Keep the type name stable. Stored rows point at it, so renaming `post` to `article` orphans every comment written under the old name.

An author is registered or a guest:

```rust
let reader = Author::registered("user", current_user.id)?;
let guest = Author::guest("Visitor")?;
```

Guest comments are off until you allow them, with `allow_guests(true)` or `COMMENTS_ALLOW_GUESTS`. A guest name is only a display name. It proves nothing, so a guest can never edit or delete by name, and guests cannot react.

Type names and guest names are validated: non-empty, at most 255 characters, no control characters.

## Posting and Replying

`Comments::post` stores a root comment. `Comments::reply` stores a comment under a parent:

```rust
let root = comments.post(&subject, &author, "First!").await?;
let reply = comments.reply(&subject, root.id, &author, "Agreed").await?;
```

A root comment is depth 0 and each reply adds one. Replies stop at the configured depth cap, 5 by default. Set `max_depth(0)` to turn replies off.

A reply is refused when its parent belongs to a different subject, is not approved, or is deleted. The reply is never stored where no reader will see it, and never smuggled into another subject's thread.

Bodies are validated before they store:

| Rule | Refusal |
| --- | --- |
| Empty or whitespace only | `EmptyBody` |
| Longer than the cap, in characters | `BodyTooLong` |
| Control characters other than tab and newlines | `BodyControlCharacters` |

The stored body is trimmed. The returned comment carries its status, so your handler can tell the author the comment is waiting for review instead of pretending it appeared.

## Reading Comments

`thread` returns the visible conversation as nested `CommentNode` values, oldest first at every level:

```rust
let thread = comments.thread(&subject).await?;
for node in &thread {
    println!("{}", node.comment.body_html());
    for reply in &node.replies {
        println!("  {}", reply.comment.body_html());
    }
}
```

Only approved, non-deleted comments appear. A visible reply whose parent was deleted or unapproved is promoted to the root rather than dropped, so the conversation keeps it.

For flat, paged reads you use `for_subject`, `replies`, and `count_for_subject`:

```rust
let page = comments.for_subject(&subject, 50, 0).await?;
let total = comments.count_for_subject(&subject).await?;
let under_root = comments.replies(root.id, 50, 0).await?;
```

Page sizes clamp to `1..=1000`. One `thread` call assembles at most 1000 rows (`MAX_THREAD_ROWS`); a larger conversation pages through `for_subject`.

`find_visible` reads one comment only when readers may see it. A pending or deleted comment reads as absent, so a guessed id leaks nothing about the moderation queue. `find` reads any status, for moderation and author screens.

## Moderation

`Moderation` in `src/moderation.rs` owns the status state machine:

| From | May become |
| --- | --- |
| `pending` | `approved`, `rejected`, `spam` |
| `approved` | `pending`, `rejected`, `spam` |
| `rejected` | `pending`, `approved`, `spam` |
| `spam` | `pending` |

Spam has one exit: back to `pending` for another review. There is no direct spam-to-approved move. Asking for the status a comment already has is a no-op that returns `false`.

```rust
let moderation = Moderation::new();
let queue = moderation.queue(50, 0).await?;
moderation.approve(comment.id).await?;
moderation.reject(comment.id).await?;
moderation.mark_spam(comment.id).await?;
moderation.send_to_review(comment.id).await?;
```

`queue` lists pending comments oldest first and `pending_count` counts them. `by_status` lists any one status. Soft-deleted comments stay out of these lists and cannot move until restored.

Who counts as a moderator is your application's decision. Check the role in your handler before you call these methods, the same way an admin controller checks before it runs.

## Reactions

`Reactions` in `src/reactions.rs` toggles one author's reaction on a visible comment:

```rust
use rupirate::comments::{ReactionOutcome, Reactions};

let reactions = Reactions::new();
let outcome = reactions.toggle(comment.id, &author, "like").await?;
assert_eq!(outcome, ReactionOutcome::Added);
```

Toggling again removes it. `summary` counts each reaction, most-held first:

```rust
for entry in reactions.summary(comment.id).await? {
    println!("{} x {}", entry.reaction, entry.count);
}
```

A reaction is a short lowercase token: letters, digits, `-`, and `_`, starting with a letter, at most 32 characters. Free-form reaction text would be a second, unmoderated comment channel. One author holds at most 10 distinct reactions on one comment (`MAX_REACTIONS_PER_AUTHOR`), and a unique index keeps racing toggles from double-counting.

Only registered authors react, and only on visible comments. Turn reactions off with `COMMENTS_REACTIONS=false`.

## The Spam Gate

Every new comment passes a `SpamGate` after validation and before storing. You implement it over whatever you run: a honeypot check, a rate limiter keyed by author, a word list.

```rust
use std::sync::Arc;
use rupirate::comments::{GateVerdict, NewComment, SpamGate};

struct WordGate;

impl SpamGate for WordGate {
    fn check(&self, comment: &NewComment<'_>) -> GateVerdict {
        if comment.body.contains("buy-now") {
            GateVerdict::Spam
        } else {
            GateVerdict::Allow
        }
    }
}

let comments = Comments::new().with_gate(Arc::new(WordGate));
```

The verdicts are `Allow` (normal approval rules), `Hold` (store as pending even when approval is off), `Spam` (store marked as spam, never visible, still countable), and `Reject(reason)` (store nothing and show the author the reason).

> [!NOTE]
> The gate is synchronous. Run a slow check, such as an external spam service, before calling `post`, or cache its decision, rather than blocking inside the gate.

## Editing and Deleting

`edit` and `delete` ask a `CommentPolicy` whether the actor may act. The default `OwnerOnlyPolicy` lets a registered author manage their own comments and nobody else's:

```rust
use rupirate::comments::OwnerOnlyPolicy;

comments.edit(comment.id, &author, "Fixed a typo", &OwnerOnlyPolicy).await?;
comments.delete(comment.id, &author, &OwnerOnlyPolicy).await?;
```

An application with moderators implements the trait and checks its own roles:

```rust
struct ModeratorPolicy;

impl CommentPolicy for ModeratorPolicy {
    fn can_edit(&self, actor: &Author, comment: &Comment) -> bool {
        actor.is_same(&comment.author()) || is_moderator(actor)
    }
    fn can_delete(&self, actor: &Author, comment: &Comment) -> bool {
        actor.is_same(&comment.author()) || is_moderator(actor)
    }
}
```

Build the actor from the authenticated user. A policy check against an actor the request named is no check at all.

Editing passes the same body validation as posting. When approval is required, editing an approved comment sends it back to `pending` by default, so approved text cannot be swapped after review. Turn that off with `reapprove_on_edit(false)` or `COMMENTS_REAPPROVE_ON_EDIT`. A deleted, rejected, or spam comment cannot be edited back to life; moderation moves it first.

Delete is a soft delete. The comment stops being visible, its replies stay, and `Moderation::restore` undoes it:

```rust
moderation.restore(comment.id).await?;
```

`Moderation::purge` is the hard delete: the row and its reactions are removed. Use it for erasure requests and illegal content, not for ordinary deletion.

## Rendering

Bodies are stored exactly as written, never escaped. Escaping is a rendering decision: a body escaped at write time is wrong in email, in an API, and in a search index, and it double-escapes in HTML.

You render with `body_html`, which escapes the body and turns newlines into line breaks:

```rust
let html = comment.body_html();
```

A comment containing a script tag renders as visible text, never as markup. Your template engine's own escaping does the same job; use one of the two every time a body reaches a page, and never insert `comment.body` into HTML raw.

A soft-deleted comment renders as an empty string from `body_html`. Show your own placeholder based on `comment.is_deleted()` when you keep deleted comments in a thread for context.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `COMMENTS_REQUIRE_APPROVAL` | `true` | New comments wait in the moderation queue. |
| `COMMENTS_ALLOW_GUESTS` | `false` | Guests may comment with a display name. |
| `COMMENTS_MAX_BODY_CHARS` | `5000` | Longest body accepted, in characters. Clamped to `1..=100000`. |
| `COMMENTS_MAX_DEPTH` | `5` | Deepest reply nesting; a root comment is depth 0. Clamped to `0..=32`. |
| `COMMENTS_REACTIONS` | `true` | Reactions are enabled. |
| `COMMENTS_REAPPROVE_ON_EDIT` | `true` | Editing an approved comment re-queues it for moderation. |

The same settings are builder-style setters on `Comments` and `Reactions` for services you build in code. Out-of-range numbers clamp to safe bounds rather than being trusted.

## Limitations

- Headless by design: no routes, no components, no notifications. Your handlers call the services and decide who may moderate.
- Subject and author ids are `i64`. Models with string or UUID keys need an integer mapping of your own.
- One thread read assembles at most 1000 visible rows (`MAX_THREAD_ROWS`); larger conversations page through `for_subject`.
- The spam gate is synchronous. Run slow checks before calling `post` or cache their decision.
- Guest comments carry a display name only. There is no guest email capture, by design: it would be unverified personal data with no use in this package.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-comments/LICENSE).
