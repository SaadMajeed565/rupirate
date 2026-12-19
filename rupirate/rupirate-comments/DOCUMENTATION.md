# rupirate-comments

- [Introduction](#introduction)
- [Installation](#installation)
  - [Migrations](#migrations)
- [Getting Started](#getting-started)
- [Subjects and Authors](#subjects-and-authors)
  - [Subjects](#subjects)
  - [Authors and guests](#authors-and-guests)
- [Posting and Replying](#posting-and-replying)
- [Reading Comments](#reading-comments)
  - [Threads](#threads)
  - [Flat and paged reads](#flat-and-paged-reads)
- [Moderation](#moderation)
- [Reactions](#reactions)
- [The Spam Gate](#the-spam-gate)
- [Editing and Deleting](#editing-and-deleting)
  - [Policies](#policies)
  - [Soft delete, restore, and purge](#soft-delete-restore-and-purge)
- [Rendering](#rendering)
- [Configuration](#configuration)
  - [Building the services in code](#building-the-services-in-code)
- [API Reference](#api-reference)
  - [Comments](#comments)
  - [Moderation](#moderation-1)
  - [Reactions](#reactions-1)
  - [Types and errors](#types-and-errors)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-comments` gives your Laravel Rust app polymorphic comments on any model. Three services carry the package:

- `Comments` posts, replies, lists, threads, edits, and soft-deletes.
- `Moderation` runs the pending queue and moves comments between `pending`, `approved`, `rejected`, and `spam`.
- `Reactions` toggles `like`-style reactions and counts them.

Two small types carry identity. A `Subject` names what is commented on (a morph type and id), and an `Author` names who wrote it. A `SpamGate` hook judges every new comment before it stores, and a `CommentPolicy` decides who may edit or delete one.

The package is headless. It registers no routes and no components, so your handlers call the services and decide who may post and who may moderate.

This guide uses one example throughout: a blog post with id `42`, and two signed-in readers, Ada (user `7`) and Grace (user `8`). The post is subject `("post", 42)`, Ada is author `("user", 7)`, and Grace is author `("user", 8)`. Swap in your own models and ids. The flow stays the same.

**Warning:** Build subjects and authors on the server, never from request input. A request that can name its author id can post as anyone, and a request that can name any subject type can comment on models that were never meant to take comments.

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

Examples in this guide use the facade paths (`rupirate::comments::...`). If you installed the crate directly, use `rupirate_comments::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::comments::CommentsServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(CommentsServiceProvider);
});
```

The provider registers `Comments`, `Moderation`, and `Reactions` as singletons built from your configuration, and adds the package migration.

Then run the migrations:

```bash
cargo run -- migrate
```

### Migrations

The package ships one migration file:

| File | What it does |
|---|---|
| `2026_12_15_000001_create_comments_tables.rs` | Creates the `comments` and `comment_reactions` tables, with indexes on subject, parent, author, and status, and a unique index on one author's reaction on one comment. |

A comment row points at its subject (`commentable_type` / `commentable_id`) and its author (`author_type` / `author_id`, or `author_name` for a guest). `parent_id` threads replies, `status` is the moderation state, and `deleted_at` is the soft delete.

## Getting Started

You resolve the services from the container, post a comment, approve it, and read the thread. Here is the blog example end to end:

```rust
use laravel::resolve;
use rupirate::comments::{
    Author, CommentStatus, Comments, CommentsResult, Moderation, Subject,
};

async fn blog_comments() -> CommentsResult<()> {
    let comments = resolve::<Comments>().await?;
    let moderation = resolve::<Moderation>().await?;

    let post = Subject::new("post", 42)?;
    let ada = Author::registered("user", 7)?;
    let grace = Author::registered("user", 8)?;

    // Ada comments. Approval is required by default, so the comment
    // is pending and readers do not see it yet.
    let comment = comments.post(&post, &ada, "Great write-up!").await?;
    assert_eq!(comment.status(), Some(CommentStatus::Pending));

    // A moderator approves it.
    moderation.approve(comment.id).await?;

    // Grace replies under Ada's comment.
    let reply = comments
        .reply(&post, comment.id, &grace, "Agreed, the examples helped.")
        .await?;
    moderation.approve(reply.id).await?;

    // Read the conversation as a tree and render each body escaped.
    for node in comments.thread(&post).await? {
        println!("{}", node.comment.body_html());
        for reply in &node.replies {
            println!("  {}", reply.comment.body_html());
        }
    }

    Ok(())
}
```

For a trusted, signed-in community you can turn approval off with `COMMENTS_REQUIRE_APPROVAL=false`, and new comments appear at once. The rest of this guide takes each piece in turn, using the same blog state.

## Subjects and Authors

`Subject` and `Author` live in `src/comment.rs`.

### Subjects

A subject is a morph type and an id:

```rust
use rupirate::comments::{CommentsResult, Subject};

fn post_subject() -> CommentsResult<Subject> {
    // Blog post 42. The type name is your own morph name.
    Subject::new("post", 42)
}
```

Keep the type name stable. Stored rows point at it, so renaming `post` to `article` orphans every comment written under the old name. `subject.kind()` returns the type and `subject.id()` returns the id.

### Authors and guests

An author is registered or a guest:

```rust
use rupirate::comments::{Author, CommentsResult};

fn blog_authors() -> CommentsResult<(Author, Author, Author)> {
    let ada = Author::registered("user", 7)?;
    let grace = Author::registered("user", 8)?;
    let guest = Author::guest("Visitor")?;
    Ok((ada, grace, guest))
}
```

Guest comments are off until you allow them, with `COMMENTS_ALLOW_GUESTS=true` or the `allow_guests(true)` builder setter. A guest name is only a display name. It proves nothing, so a guest can never edit or delete by name, and guests cannot react.

Type names and guest names are validated: non-empty after trimming, at most 255 characters (`MAX_NAME_CHARS`), and no control characters. A bad name is a `CommentsError::InvalidName`.

## Posting and Replying

`Comments::post` stores a root comment. `Comments::reply` stores a comment under a parent. Both live in `src/comments.rs`:

```rust
use laravel::resolve;
use rupirate::comments::{Author, Comments, CommentsResult, Subject};

async fn post_and_reply() -> CommentsResult<()> {
    let comments = resolve::<Comments>().await?;
    let post = Subject::new("post", 42)?;
    let ada = Author::registered("user", 7)?;
    let grace = Author::registered("user", 8)?;

    let root = comments.post(&post, &ada, "First!").await?;
    // The parent must be approved before Grace can reply under it,
    // so in this flow a moderator has already approved `root`.
    let reply = comments.reply(&post, root.id, &grace, "Agreed").await?;
    assert_eq!(reply.depth, 1);

    Ok(())
}
```

A root comment is depth 0 and each reply adds one. Replies stop at the configured depth cap, 5 by default. Set `COMMENTS_MAX_DEPTH=0` to turn replies off. A reply past the cap is a `CommentsError::TooDeep`.

A reply is refused with `CommentsError::ParentNotAvailable` when its parent belongs to a different subject, is not approved, or is deleted. The reply is never stored where no reader will see it, and never smuggled into another subject's thread.

Bodies are validated before they store:

| Rule | Refusal |
|---|---|
| Empty or whitespace only | `EmptyBody` |
| Longer than the cap, in characters | `BodyTooLong` |
| Control characters other than tab and newlines | `BodyControlCharacters` |

The stored body is trimmed. The returned comment carries its status through `comment.status()`, so your handler can tell Ada the comment is waiting for review instead of pretending it appeared.

## Reading Comments

### Threads

`thread` returns the visible conversation as nested `CommentNode` values, oldest first at every level. Each node holds a `comment` and its `replies`:

```rust
use laravel::resolve;
use rupirate::comments::{Comments, CommentsResult, Subject};

async fn show_thread() -> CommentsResult<()> {
    let comments = resolve::<Comments>().await?;
    let post = Subject::new("post", 42)?;

    for node in comments.thread(&post).await? {
        println!("{}", node.comment.body_html());
        for reply in &node.replies {
            println!("  {}", reply.comment.body_html());
        }
    }

    Ok(())
}
```

Only approved, non-deleted comments appear. A visible reply whose parent was deleted or unapproved is promoted to the root rather than dropped, so the conversation keeps it. Its stored `depth` still records where it was written.

### Flat and paged reads

For flat, paged reads you use `for_subject`, `replies`, and `count_for_subject`:

```rust
use laravel::resolve;
use rupirate::comments::{Comments, CommentsResult, Subject};

async fn page_comments(root_id: i64) -> CommentsResult<()> {
    let comments = resolve::<Comments>().await?;
    let post = Subject::new("post", 42)?;

    let page = comments.for_subject(&post, 50, 0).await?;
    let total = comments.count_for_subject(&post).await?;
    let under_root = comments.replies(root_id, 50, 0).await?;

    println!("{} of {total} comments, {} replies", page.len(), under_root.len());
    Ok(())
}
```

Page sizes clamp to `1..=1000` and offsets clamp at `0`. One `thread` call assembles at most 1000 rows (`MAX_THREAD_ROWS`). A larger conversation pages through `for_subject`.

`find_visible` reads one comment only when readers may see it. A pending or deleted comment reads as absent, so a guessed id leaks nothing about the moderation queue. `find` reads any status, for moderation and author screens.

## Moderation

`Moderation` in `src/moderation.rs` owns the status state machine:

| From | May become |
|---|---|
| `pending` | `approved`, `rejected`, `spam` |
| `approved` | `pending`, `rejected`, `spam` |
| `rejected` | `pending`, `approved`, `spam` |
| `spam` | `pending` |

Spam has one exit: back to `pending` for another review. There is no direct spam-to-approved move. Asking for the status a comment already has is a no-op that returns `false`. An illegal move is a `CommentsError::InvalidTransition`.

```rust
use laravel::resolve;
use rupirate::comments::{CommentsResult, Moderation};

async fn moderate(comment_id: i64) -> CommentsResult<()> {
    let moderation = resolve::<Moderation>().await?;

    // The pending queue, oldest first, and how deep it is.
    let queue = moderation.queue(50, 0).await?;
    let waiting = moderation.pending_count().await?;
    println!("showing {} of {waiting} waiting", queue.len());

    // Each call returns whether anything changed.
    moderation.approve(comment_id).await?;
    moderation.send_to_review(comment_id).await?; // back to pending
    moderation.mark_spam(comment_id).await?;
    moderation.send_to_review(comment_id).await?; // spam exits via review
    moderation.reject(comment_id).await?;

    Ok(())
}
```

`queue` lists pending comments oldest first. `by_status` lists any one status, for example every rejected comment. Soft-deleted comments stay out of these lists and cannot move until restored.

Who counts as a moderator is your application's decision. Check the role in your handler before you call these methods, the same way an admin controller checks before it runs.

## Reactions

`Reactions` in `src/reactions.rs` toggles one author's reaction on a visible comment:

```rust
use laravel::resolve;
use rupirate::comments::{Author, CommentsResult, ReactionOutcome, Reactions};

async fn react(comment_id: i64) -> CommentsResult<()> {
    let reactions = resolve::<Reactions>().await?;
    let grace = Author::registered("user", 8)?;

    let outcome = reactions.toggle(comment_id, &grace, "like").await?;
    assert_eq!(outcome, ReactionOutcome::Added);

    // Toggling the same reaction again removes it.
    let outcome = reactions.toggle(comment_id, &grace, "like").await?;
    assert_eq!(outcome, ReactionOutcome::Removed);

    // Counts per reaction, most-held first.
    for entry in reactions.summary(comment_id).await? {
        println!("{} x {}", entry.reaction, entry.count);
    }

    Ok(())
}
```

`has` reports whether an author holds a reaction, and `remove` deletes one without toggling. Both return a `bool`.

A reaction is a short lowercase token: letters, digits, `-`, and `_`, starting with a letter, at most 32 characters (`MAX_REACTION_CHARS`). Free-form reaction text would be a second, unmoderated comment channel. One author holds at most 10 distinct reactions on one comment (`MAX_REACTIONS_PER_AUTHOR`), and a unique index keeps racing toggles from double-counting.

Only registered authors react, and only on visible comments. Turn reactions off with `COMMENTS_REACTIONS=false`. A toggle on a disabled service is a `CommentsError::ReactionsDisabled`.

## The Spam Gate

Every new comment passes a `SpamGate` after validation and before storing. You implement it over whatever you run: a honeypot check, a rate limiter keyed by author, or a word list. The trait lives in `src/policy.rs`:

```rust
use std::sync::Arc;

use rupirate::comments::{Comments, GateVerdict, NewComment, SpamGate};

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

fn gated_comments() -> Comments {
    // A service you build in code takes the gate directly. The
    // injected service starts with the allow-all gate.
    Comments::new().with_gate(Arc::new(WordGate))
}
```

The gate sees the subject, the author, the validated and trimmed body, and the parent id for a reply, through `NewComment`. The verdicts are:

| Verdict | Result |
|---|---|
| `Allow` | Store under the normal approval rules. |
| `Hold` | Store as pending, even when approval is off. |
| `Spam` | Store marked as spam. Never visible, still countable. |
| `Reject(reason)` | Store nothing. The reason is shown to the author, so keep it free of internal detail. |

**Note:** The gate is synchronous. Run a slow check, such as an external spam service, before calling `post`, or cache its decision, rather than blocking inside the gate.

## Editing and Deleting

### Policies

`edit` and `delete` ask a `CommentPolicy` whether the actor may act. The default `OwnerOnlyPolicy` lets a registered author manage their own comments and nobody else's:

```rust
use laravel::resolve;
use rupirate::comments::{Author, Comments, CommentsResult, OwnerOnlyPolicy};

async fn edit_own(comment_id: i64) -> CommentsResult<()> {
    let comments = resolve::<Comments>().await?;
    let ada = Author::registered("user", 7)?;

    let edited = comments
        .edit(comment_id, &ada, "Fixed a typo", &OwnerOnlyPolicy)
        .await?;
    println!("{}", edited.body_html());

    Ok(())
}
```

An application with moderators implements the trait and checks its own roles:

```rust
use rupirate::comments::{Author, Comment, CommentPolicy};

struct ModeratorPolicy;

impl ModeratorPolicy {
    fn is_moderator(&self, actor: &Author) -> bool {
        // Your own role check. Moderators are users 1 and 2 here.
        matches!(actor, Author::Registered { kind, id }
            if kind == "user" && (*id == 1 || *id == 2))
    }
}

impl CommentPolicy for ModeratorPolicy {
    fn can_edit(&self, actor: &Author, comment: &Comment) -> bool {
        actor.is_same(&comment.author()) || self.is_moderator(actor)
    }

    fn can_delete(&self, actor: &Author, comment: &Comment) -> bool {
        actor.is_same(&comment.author()) || self.is_moderator(actor)
    }
}
```

Build the actor from the authenticated user. A policy check against an actor the request named is no check at all. A refused actor gets `CommentsError::Forbidden`.

Editing passes the same body validation as posting. When approval is required, editing an approved comment sends it back to `pending` by default, so approved text cannot be swapped after review. Turn that off with `COMMENTS_REAPPROVE_ON_EDIT=false`. A deleted, rejected, or spam comment cannot be edited back to life. Moderation moves it first.

### Soft delete, restore, and purge

Delete is a soft delete. The comment stops being visible, its replies stay, and `Moderation::restore` undoes it:

```rust
use laravel::resolve;
use rupirate::comments::{Author, Comments, CommentsResult, Moderation, OwnerOnlyPolicy};

async fn delete_and_restore(comment_id: i64) -> CommentsResult<()> {
    let comments = resolve::<Comments>().await?;
    let moderation = resolve::<Moderation>().await?;
    let ada = Author::registered("user", 7)?;

    comments.delete(comment_id, &ada, &OwnerOnlyPolicy).await?;
    assert!(comments.find_visible(comment_id).await?.is_none());

    let restored = moderation.restore(comment_id).await?;
    assert_eq!(restored.id, comment_id);

    Ok(())
}
```

`Moderation::purge` is the hard delete: the row and its reactions are removed, and replies keep their stored parent id and are promoted in thread reads. Use purge for erasure requests and illegal content, not for ordinary deletion. It returns whether a row was removed.

## Rendering

Bodies are stored exactly as written, never escaped. Escaping is a rendering decision: a body escaped at write time is wrong in email, in an API, and in a search index, and it double-escapes in HTML.

You render with `body_html`, which escapes the body and turns newlines into line breaks:

```rust
use laravel::resolve;
use rupirate::comments::{Comments, CommentsResult};

async fn render(comment_id: i64) -> CommentsResult<String> {
    let comments = resolve::<Comments>().await?;

    match comments.find_visible(comment_id).await? {
        Some(comment) => Ok(comment.body_html()),
        None => Ok(String::new()),
    }
}
```

A comment containing a script tag renders as visible text, never as markup. Your template engine's own escaping does the same job. Use one of the two every time a body reaches a page, and never insert `comment.body` into HTML raw. The standalone `escape_html` helper in `src/rendering.rs` is exported for your own strings.

A soft-deleted comment renders as an empty string from `body_html`. Show your own placeholder based on `comment.is_deleted()` when you keep deleted comments in a thread for context.

## Configuration

Every setting is an environment variable, read when the provider registers the services. The config section lives in `src/config.rs`:

| Env var | Default | Description |
|---|---|---|
| `COMMENTS_REQUIRE_APPROVAL` | `true` | New comments wait in the moderation queue. |
| `COMMENTS_ALLOW_GUESTS` | `false` | Guests may comment with a display name. |
| `COMMENTS_MAX_BODY_CHARS` | `5000` | Longest body accepted, in characters. Clamped to `1..=100000`. |
| `COMMENTS_MAX_DEPTH` | `5` | Deepest reply nesting. A root comment is depth 0, and `0` turns replies off. Clamped to `0..=32`. |
| `COMMENTS_REACTIONS` | `true` | Reactions are enabled. |
| `COMMENTS_REAPPROVE_ON_EDIT` | `true` | Editing an approved comment re-queues it for moderation. Only matters when approval is required. |

Out-of-range numbers clamp to safe bounds rather than being trusted.

### Building the services in code

The same settings are builder-style setters on `Comments` and `Reactions`, for services you build in code instead of resolving. `Comments::new()` starts from the safe defaults in the table above, and `Comments::from_config(&config)` builds from a `CommentsConfig` the way the provider does:

```rust
use rupirate::comments::{Comments, Reactions};

fn trusted_community() -> (Comments, Reactions) {
    let comments = Comments::new()
        .require_approval(false)
        .allow_guests(true)
        .max_body_chars(2000)
        .max_depth(3)
        .reapprove_on_edit(false);
    let reactions = Reactions::new().enabled(true);
    (comments, reactions)
}
```

**Note:** A spam gate attaches with `with_gate` on a service you build in code. The injected `Comments` service starts with the allow-all gate, so register your own binding when you need a gate on the injected service.

## API Reference

### Comments

`Comments` lives in `src/comments.rs`. Every method is async and returns `CommentsResult<T>`.

| Method | What it does |
|---|---|
| `post(subject, author, body)` | Store a root comment. Returns the stored `Comment` with its status. |
| `reply(subject, parent_id, author, body)` | Store a reply under an approved parent on the same subject. |
| `find(id)` | One comment by id, whatever its status. |
| `find_visible(id)` | One comment by id, only when approved and not deleted. |
| `for_subject(subject, limit, offset)` | Visible comments on a subject, oldest first, paged. |
| `thread(subject)` | The visible conversation as nested `CommentNode` values. |
| `count_for_subject(subject)` | How many visible comments a subject has. |
| `replies(parent_id, limit, offset)` | Visible replies directly under one comment, oldest first. |
| `edit(id, actor, new_body, policy)` | Edit a body when the policy allows the actor. |
| `delete(id, actor, policy)` | Soft-delete when the policy allows the actor. |

Builder setters: `require_approval`, `allow_guests`, `max_body_chars`, `max_depth`, `reapprove_on_edit`, and `with_gate`.

### Moderation

`Moderation` lives in `src/moderation.rs`. Every method is async and returns `CommentsResult<T>`.

| Method | What it does |
|---|---|
| `queue(limit, offset)` | Pending comments, oldest first, paged. |
| `by_status(status, limit, offset)` | Comments in one status, oldest first, paged. |
| `pending_count()` | How many comments wait in the queue. |
| `approve(id)` / `reject(id)` / `mark_spam(id)` / `send_to_review(id)` | Move a comment. Returns whether anything changed. |
| `transition(id, to)` | Move a comment to a status the state machine allows. |
| `restore(id)` | Undo a soft delete. Returns the restored comment. |
| `purge(id)` | Hard-delete the comment and its reactions. Returns whether a row was removed. |

### Reactions

`Reactions` lives in `src/reactions.rs`. Every method is async and returns `CommentsResult<T>`.

| Method | What it does |
|---|---|
| `toggle(comment_id, author, reaction)` | Add the reaction, or remove it when already held. Returns a `ReactionOutcome`. |
| `remove(comment_id, author, reaction)` | Remove one reaction. Returns whether a row was removed. |
| `has(comment_id, author, reaction)` | Whether the author holds the reaction. |
| `summary(comment_id)` | Counts per reaction as `ReactionSummary` values, most-held first. |

### Types and errors

| Type | What it is |
|---|---|
| `Subject` | What is commented on: a morph type and an `i64` id. |
| `Author` | `Registered { kind, id }` or `Guest { name }`. |
| `Comment` | One stored comment row, with `status()`, `is_visible()`, `is_deleted()`, `author()`, `subject()`, and `body_html()`. |
| `CommentNode` | A comment and its nested replies, from `thread`. |
| `CommentStatus` | `Pending`, `Approved`, `Rejected`, or `Spam`, with `as_str`, `parse`, and `can_transition_to`. |
| `SpamGate` / `GateVerdict` / `NewComment` | The spam hook, its verdicts, and the comment as the gate sees it. `AllowAllGate` is the default. |
| `CommentPolicy` / `OwnerOnlyPolicy` | The edit/delete hook and its owner-only default. |
| `CommentsError` / `CommentsResult<T>` | The typed error every operation returns, and its result alias. Refusals carry the HTTP status a handler should answer with. |

## Limitations

- Headless by design: no routes, no components, no notifications. Your handlers call the services and decide who may moderate.
- Subject and author ids are `i64`. Models with string or UUID keys need an integer mapping of your own.
- One thread read assembles at most 1000 visible rows (`MAX_THREAD_ROWS`). Larger conversations page through `for_subject`.
- The spam gate is synchronous. Run slow checks before calling `post`, or cache their decision.
- Guest comments carry a display name only. There is no guest email capture.
- The injected `Comments` service carries the allow-all spam gate. A custom gate needs a service you build in code or your own container binding.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-comments/LICENSE).
