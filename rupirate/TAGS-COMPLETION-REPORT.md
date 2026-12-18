# rupirate-tags - Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Necessity:** verified in the installed laravel-rust 0.3.0 source:
grep for `taggable` finds nothing, and every `struct Tag` hit in
the main and database crates is a doc example for relations, not
an implementation. The framework provides polymorphic relation
primitives (`morph_many`/`morphs`) only: no tag model, slug, type
namespace, attach-by-name API, or query-by-tag. Upstream:
spatie/laravel-tags. An official `spatie-laravel-tags` Rust port
exists; this is the rupirate rebuild, per the new-packages list.

**Starting state note:** no `rupirate-tags` directory existed;
the killed builder never got past translatable. This crate was
built fresh in this pass, in the shape of the sibling
`rupirate-comments` (raw bound queries, plain row structs,
provider-registered migrations).

## Framework integration (verified against installed 0.3.0 source)

- Storage is two tables registered through the provider's
  migrations (`tags`, `taggables`), the framework's own migration
  path. Every query binds its values through `db::query!`; no
  caller input becomes SQL text, and no IN-list is ever built
  from caller input (lookups resolve tag ids, then query per tag
  and intersect in Rust, bounded).
- Slug generation uses the framework's `Str::ascii` +
  `Str::slug_with`, so a tag slug reads the same as a slug
  anywhere else in Laravel Rust, with emoji stripped first so an
  emoji-only name slugifies to nothing instead of to the emoji's
  spoken name (the sluggable sibling's finding).
- Sync, detach, delete-tag, and delete-type run in framework
  transactions (`db::transaction` with `query!(tx, ...)`).

## Concept classes / API shape

One concept per type, no god-class:

- `Tags` - per-subject service: attach, detach, detach_all,
  sync, toggle, tags_for, all_tags_for, has, count_for, find,
  find_or_create, all, rename, set_order, delete.
- `TagTypes` - namespace administration: list with counts,
  count, tags, rename_type, delete_type. Kept apart from `Tags`
  exactly as `Roles` is kept apart from permission checks.
- `TaggedQuery` - subject lookup by tag: ids_with_any,
  ids_with_all, ids_tagged, count_with_any, capped at
  `MAX_TAGGED_IDS` (10,000).
- `Tag` (row), `Subject` (morph type + id, validated),
  `Taggable` (model trait sugar over `Tags`), `parse_tag_list`
  for comma-separated field values.
- `TagsError` - typed refusals: 422 caller-fixable, 404
  `TagNotFound`, 409 `SlugTaken`, 500 `Database`.

Identity is `(tag_type, slug)` with a unique index. The untyped
namespace is the empty string, never NULL, so the unique index
holds on every database. Pivot identity
`(tag_id, taggable_type, taggable_id)` is unique, and each pivot
carries a position scoped to subject + type.

## Features vs upstream (spatie/laravel-tags)

Parity: attach/detach/sync by name, typed tags, findOrCreate,
tags with type, withAnyTags/withAllTags (as subject-id lookup),
tag ordering (`order_column`), findFromString (as
`parse_tag_list`). Stronger: slug identity with accent folding
and first-display-name-wins, strict type tokens, name and
per-subject caps with no orphan tags on a refused attach,
position order per subject and type, namespace rename/delete
with collision refusal, rename-into-taken-slug refusal, typed
errors, bounded lookups. Adapted/blocked: tag names are plain
text, not per-locale JSON (upstream translates tag names; here
that belongs to a translatable field on the app's own model, and
rupirate-translatable now exists for it); subject ids are
integers, not UUIDs; lookup returns ids, not models, and cannot
enumerate untagged rows; no foreign keys, so deleting a subject
does not clean its pivots (documented).

## Hostile coverage

- Names: empty, whitespace-only, punctuation-only, emoji-only,
  control/NUL-carrying, and oversized names refused; a name
  carrying SQL (`x' OR '1'='1`) is bound and slugified, stored
  safely, table untouched. Transliteration expansion past the
  255-character slug column is refused up front.
- Types: spaces, quotes, SQL, leading hyphen, slashes, and
  non-ASCII refused before any query; type scope never leaks
  (same slug in two types is two tags; detach/sync/query in one
  type leaves the other untouched, tested).
- Subjects: empty/SQL-carrying type names and non-positive ids
  refused; lookup is scoped to the subject type named at
  construction, so post ids never leak into video results.
- Caps: batch larger than the per-subject cap refused before
  anything is created; attach at the cap refused with no orphan
  tag created; re-attaching held tags at the cap is a no-op;
  sync past the cap changes nothing. Lookup lists are bounded
  by the same cap, empty lookups refused, results capped.
- Slug collisions merge within a type only (`Rust Lang` /
  `rust-lang` / `RUST  LANG` one tag, `café`/`cafe` one tag);
  rename into a taken slug and rename-type across a shared slug
  are `SlugTaken`, including when a racing writer takes the
  slug between check and update.
- Races (SQLite, tokio::join): racing attaches of the same tag
  never duplicate a pivot (unique index; one may fail and retry
  as a no-op), racing attaches of different tags both land,
  racing creators produce one tag row (loser re-reads the
  winner).

## Tests

15 tests, all passing: 4 unit, 6 package, 5 redteam, plus 2
ignored doctests, against SQLite in-memory through the framework
test application with the provider's real migrations.
`cargo fmt --check` is clean, and `cargo package --list
--offline` confirms the publish include list is complete.
Clippy `--all-targets` and `cargo publish --dry-run` could not
complete in this pass: the VM repeatedly returned disk-quota
errors (os error 122) while writing build metadata, with the
shared workspace target at 174G from concurrent builders, and
publish dry-run needs index HTTP that `--offline` refuses. Both
still need one run by the coordinator once quota is freed; no
clippy warning was observed in the partial checking that did
run, which is not the same as a clean clippy pass.

Verification ran in isolated copies of the crates under
`~/workspace/.tmpdir/iso-translatable/` with `-j 2`, because the
shared workspace target is contended by concurrent builders and
the VM hit disk quota during the first attempts. The crate is
now a workspace member; a workspace-level
`cargo test -p rupirate-tags` still needs one run by the
coordinator. Cargo.lock was left alone.

## Docs

README (97 lines) + DOCUMENTATION.md per the two-file spec,
facade-first install (`features = ["tags"]`), facade-path
examples, absolute GitHub blob URLs under
`rupirate/rupirate-tags/`, CHANGELOG 0.1.0, MIT LICENSE matching
siblings, publish include list complete (src, database,
build.rs, docs). No em-dashes in README/DOCUMENTATION. Design
defaults are mine: slug identity with first name winning,
empty-string untyped namespace, position scoped to subject +
type, 100/100 caps, integer subject ids, plain-text names.

## Facade wiring needed (coordinator)

- `rupirate/Cargo.toml`: `rupirate-tags = { version = "0.1", path = "../rupirate-tags", optional = true }`
- feature: `tags = ["dep:rupirate-tags"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "tags")] pub use rupirate_tags as tags;`

## Caveats

Never run in a real application. Audit and hardening were my
own, not independent. Database proofs are SQLite only:
transactions, unique indexes, and RETURNING follow the
framework's behavior on PostgreSQL/MySQL but were not exercised
live. The per-subject cap is checked before writing, so two
attaches racing at the cap can both land without serializable
isolation (documented); position ties from racing attaches
break by tag id. No foreign keys: subject deletion leaves
pivots until detached or cleaned. Needs from user: none to
build; ship approval and facade integration are the
coordinator's/user's call.
