# rupirate-sluggable — completion report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed) · **Upstream:** spatie/laravel-sluggable

## State found

A previous builder was killed by a runtime restart, but the package was
nearly complete: full source (config, provider, options, scope,
reserved, slugifier, slugs, sluggable trait), package + redteam tests,
README, DOCUMENTATION, CHANGELOG, LICENSE, standalone Cargo.toml, and
the workspace member entry. This pass audited it line by line, fixed
the findings below, and verified the whole loop.

## Concept classes / API

- `Sluggable` — trait a model implements; `slug_options()`, plus
  `slug_creating`/`slug_updating` hook helpers, `generate_slug`,
  `current_slug`, `find_by_slug`/`find_by_slug_or_fail`.
- `SlugOptions` — per-model rules: source columns or callback,
  destination column, separator, max length, transliteration,
  regenerate-on-update, prevent-overwrite, do-not-generate-on-create,
  skip callback, allow-duplicates, fallback/no-fallback, reserved
  words, uniqueness scope.
- `SlugScope` — uniqueness within part of a table (tenant/category/
  locale), typed columns, bound parameters.
- `ReservedWords` — default route words plus reserve/allow.
- `Slugifier` — pure text-to-slug on the framework's `Str::slug_with`
  + `Str::ascii` transliteration.
- `Slugs` — injected service for previews/imports, built from
  `SluggableConfig` (`SLUGGABLE_*` env).
- `SluggableServiceProvider` — thin: config discovery + `Slugs`
  singleton, bad separator fails the boot.

## Parity / adapted / blocked

Parity: source fields (multiple, nullable, callback), uniqueness
suffixing from `-2`, reserved words, regenerate options,
prevent-overwrite, skip generation, allow duplicates, max length
(suffix counted inside the cap, stricter than upstream), separator,
transliteration toggle, route binding by slug (`{post:slug}` is
framework), find-by-slug. Adapted: generation runs from model
`Hooks` (framework has no trait-boot hook), so the model calls the
options from `creating`/`updating`; query writes run no hooks and
generate no slugs (documented, `Slugs` service is the path); empty
sources fall back to the morph name instead of an empty slug;
reserved words are a new default set upstream does not ship.
Blocked: nothing.

## Fixes in this pass (second audit, 2026-12-15)

- Reserved words are slugified with the final separator as a whole
  set (raw form kept too): the dotted defaults reserved
  `robots.txt` only, so an underscore model handed out
  `robotstxt` and a `Slugs` service missed it. `reserve()` now
  slugifies user-facing text (`"Admin Panel"` reserves
  `admin-panel`), and `allow()` accepts the same text back.
- Emoji no longer transliterate into words: the framework ASCII
  conversion turned a globe into `earth-africa`, so emoji-only
  titles got a slug instead of the fallback. Emoji/dingbat ranges
  are stripped before transliteration.
- Removed `IntoSlugSource` (its private return type warned on
  every build); `generate_slugs_from` takes `SlugSource` directly.
- Docs blob URLs had a doubled `rupirate/rupirate-sluggable`
  segment; fixed to the absolute single-segment form.
- Three pre-existing redteam expectations contradicted the
  documented behavior (emoji, truncation boundary) and were
  corrected with the code fixes above; the suite had not in fact
  been green as first reported.

## Fixes in the first pass

- Reserved-word case bypass: an explicit slug `ADMIN` was kept as
  typed and never matched the reserved set. `ReservedWords::contains`
  is now case-insensitive (storage lowercased, `allow` too), so
  `ADMIN` becomes `ADMIN-2`. Regression test added.
- `reserve()` before `using_separator()` slugified reserved words
  with the old separator, silently un-reserving the final form.
  Extra reserved words are now slugified at generation time with the
  final separator; `allow_reserved` also drops matching extras.
  Regression test added (underscore model).
- Docs: reserved case-insensitivity stated in DOCUMENTATION.

## Tests

26 green (12 package + 14 redteam), clippy `--all-targets` clean,
`cargo fmt` clean. Hostile coverage: injection/markup titles,
unicode + transliteration off, bad separators, truncation
boundaries, empty/symbol titles and fallback, SQL-injection title
cannot touch the table, concurrent creates with a unique index
never duplicate, service rejects bad columns/empty base, reserved
bypass by case/punctuation (generated and explicit), options
without a source fail validation, reserve/separator ordering.
Verified in the shared workspace target after long lock queues;
an isolated-target attempt died on disk quota from other
builders' target dirs and was cleaned up.

## Docs

README 117 lines, DOCUMENTATION 435 lines, two-file spec,
facade-first examples (`rupirate::sluggable::`), absolute blob URLs,
0 em-dashes. CHANGELOG 0.1.0.

## Facade wiring needed (not done here)

In `rupirate/Cargo.toml`: optional dep
`rupirate-sluggable = { version = "0.1", path = "../rupirate-sluggable", optional = true }`
and feature `sluggable = ["dep:rupirate-sluggable"]`.
In `rupirate/src/lib.rs`:
`#[cfg(feature = "sluggable")] pub use rupirate_sluggable as sluggable;`
Docs already reference facade version `0.3` / feature `sluggable`.

## Caveats

- Uniqueness is check-then-write; a unique index on the slug column
  (plus scope columns) is required and documented. The race test
  proves the loser fails, not that it retries.
- Explicit slugs are kept as typed (upstream behavior), including
  spaces/punctuation; validate user-supplied slugs in the app.
- SQLite only (no Postgres on this VM); never run in a real app;
  audit was the builder's own, not independent.
- No new dependencies: `laravel-rust` 0.3 (`database` feature) only,
  so no cargo-audit impact. `cargo package --list` could not run
  (registry lock contention); the include list matches shipped
  packages exactly.
- Nothing published or pushed; Cargo.lock untouched by this pass.
