# rupirate-translatable - Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Necessity:** verified in the installed laravel-rust 0.3.0 source
(main, core, and database crates): grep for `translatable`, `i18n`,
and the word `locale` finds nothing. The only primitive is the
generic `db::Json` column (`laravel-rust-database/src/db/json.rs`).
No locale system, no per-locale model attributes, no fallback, no
translated queries. Upstream: spatie/laravel-translatable. An
official `spatie-laravel-translatable` Rust port exists; this is
the rupirate rebuild, per the new-packages list.

**Starting state note:** a partial crate from the killed builder
was in the tree but not in workspace members, and it did not
compile (`TranslationDefaults::default` set a field the struct
does not have). Docs, tests, and most of the design were already
written. This pass fixed the compile error, audited the whole
crate line by line, hardened the gaps below, added the crate to
workspace members, and verified it. The design is that crate's,
kept where it was sound.

## Framework integration (verified against installed 0.3.0 source)

- Translated fields are the framework's own `Json<TranslationMap>`
  model columns; the package adds no storage of its own and ships
  no migrations, because the columns belong to the model.
- Query scopes use the framework's typed-column JSON path
  expressions (`column.path(locale)`) with bound values. Column
  names come from typed `Column<M, Json<TranslationMap>>` values,
  never from caller strings.
- `save` is one framework query update by key, writing only the
  declared JSON columns.

## Concept classes / API shape

One concept per type, no god-class:

- `Translatable` (trait) - model-facing reads: `translations()`,
  `translation`, `translation_exact`, `has_translation`,
  `translations_for_locale`, `validate_translations`,
  `save_translations`, `translated()`.
- `Translations` - the per-row accessor: get/get_exact/get_or/has,
  all/locales/missing_locales/for_locale, set/set_many/replace,
  forget/forget_all/forget_locale, validate, save.
- `Locale` + `FallbackChain` - strict BCP 47 subset parsing,
  normalization, parent expansion, ordered fallbacks, disable.
- `TranslatableOptions<M>` + `TranslatedField<M>` - declared
  fields (the allowlist), fallback, write caps.
- `TranslatedQuery<M>` - database scopes: where_locale(s),
  where_missing_locale, where_translation,
  where_translation_contains, order_by_translation(_desc), with
  `into_builder` composition.
- `TranslationDefaults` - injectable service building options
  from `TranslatableConfig`; `TranslatableServiceProvider` is
  thin wiring only.
- `TranslatableError` - typed refusals, 422 for caller-fixable
  input, 500 for `InvalidOptions`/`Database`.

## Features vs upstream (spatie/laravel-translatable)

Parity: per-field JSON translations, fallback locale with parent
expansion, exact vs fallback reads, set/set-many/replace/forget,
whereLocale/whereLocales/whereTranslation/orderByTranslation.
Stronger: explicit locale on every read (no magic attribute
access, no ambient current locale), declared-field allowlist,
strict locale validation so a locale cannot break out of a JSON
key or path, normalization so `EN`/`en`/`pt_br` are one locale,
atomic batches with duplicate refusal, where_missing_locale
work queue, substring search with escaped LIKE wildcards,
completeness checks (`missing_locales`), value/locale caps,
stored-data validation, deterministic ordering tiebreak by key.
Adapted/blocked: values are text only (upstream stores strings
too); query scopes match the exact stored locale, never a
fallback; extension/private-use BCP 47 subtags are refused.

## Hostile coverage

- Locales carrying quotes, arrows, dots, slashes, SQL, wildcards,
  or extensions (`en-x-private`) are refused on read, write, and
  every query scope; the table is untouched.
- Undeclared attributes (`slug`, `id`, `password`, `title->en`)
  are refused everywhere; a credential-like field
  (`api_token`, and now also `hash`/`auth`/`session`/`cookie`/
  `salt`/`bearer` segments) cannot even be declared.
- Oversized values (including a 1MB value), NUL bytes, and
  locale-cap overflow are refused before anything changes;
  batches with one bad entry write nothing; duplicate locales
  across casings are refused.
- Bounds added this pass: batch iterators are refused as soon as
  distinct entries pass the locale cap (no unbounded memory or
  quadratic duplicate scan), `where_locales`/`missing_locales`
  lists are capped at `MAX_QUERY_LOCALES` (100) and deduplicated,
  and search values longer than the write cap (or carrying NUL)
  are refused.
- Stored garbage (invalid locale keys written around the
  package) is reported by `validate_translations`, ignored on
  read, and blocks `save` until explicitly replaced. One locale
  stored under two keys (`en` + `EN`) is now invalid stored data
  instead of being silently merged on save.
- LIKE wildcards in search needles match literally. Saving a
  deleted row is refused (`RowMissing`). Fallback chains are
  capped; invalid fallback locales and zero caps (including from
  configuration through `TranslationDefaults`) surface as
  `InvalidOptions` instead of silently changing behavior.

## Tests

22 tests, all passing: 4 unit, 8 package, 10 redteam (2 added
this pass), plus 5 ignored doctests, against SQLite in-memory
through the framework test application. `cargo fmt --check` is
clean, and `cargo package --list --offline` confirms the
publish include list is complete. Clippy `--all-targets` and
`cargo publish --dry-run` could not complete in this pass: the
VM repeatedly returned disk-quota errors (os error 122) while
writing build metadata, with the shared workspace target at
174G from concurrent builders, and publish dry-run needs index
HTTP that `--offline` refuses. Both still need one run by the
coordinator once quota is freed; no clippy warning was observed
in the partial checking that did run, which is not the same as
a clean clippy pass.

Verification ran in isolated copies of the crates under
`~/workspace/.tmpdir/iso-translatable/` with `-j 2`, because the
shared workspace target is contended by concurrent builders and
the VM hit disk quota during the first attempts (the partial
crate's test DDL also used `'{}'` where the query macro needs
`'{{}}'`, and substring search now uses the framework's
`Expr::contains` because SQLite LIKE has no default escape
character; both found by running the tests). The crate is now a
workspace member; a workspace-level
`cargo test -p rupirate-translatable` still needs one run by
the coordinator. Cargo.lock was left alone.

## Docs

README (120 lines) + DOCUMENTATION.md per the two-file spec,
facade-first install (`features = ["translatable"]`), facade-path
examples, absolute GitHub blob URLs under
`rupirate/rupirate-translatable/`, CHANGELOG 0.1.0, MIT LICENSE
matching siblings, publish include list complete. No em-dashes
in README/DOCUMENTATION. Design defaults are the earlier
builder's, kept and now mine: explicit locale reads, empty
string counts as missing under fallback, 64KiB/100-locale caps,
exact-locale query scopes.

## Facade wiring needed (coordinator)

- `rupirate/Cargo.toml`: `rupirate-translatable = { version = "0.1", path = "../rupirate-translatable", optional = true }`
- feature: `translatable = ["dep:rupirate-translatable"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "translatable")] pub use rupirate_translatable as translatable;`

## Caveats

Never run in a real application. Audit and hardening were my
own, not independent, and most of the code came from the earlier
builder in this program, which I audited rather than wrote.
Database proofs are SQLite only: JSON path expressions and LIKE
escaping follow the framework's behavior on PostgreSQL/MySQL but
were not exercised live. `save` writes the whole JSON column, so
concurrent writers race last-writer-wins (documented). Reads of
a field whose stored map was bloated around the package are
bounded only by the row itself; `validate_translations` reports
over-cap data. Needs from user: none to build; ship approval
and facade integration are the coordinator's/user's call.
