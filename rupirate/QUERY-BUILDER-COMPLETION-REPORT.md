# rupirate-query-builder - Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Rank:** #1 on the new-packages list. **Necessity:** grep for
`allowed_filter|AllowedFilter|allowed_sort` over the installed laravel-rust
0.3.0 crates = 0 hits. The framework has the engine (fluent model query
builder, eager loading with `with`/`with_count`/`with_exists`, `EXISTS`
relation conditions, paginator including cursor pagination) but no
request-parameter parsing or allow-listing layer. Upstream:
spatie/laravel-query-builder (41M installs); an official Spatie Rust port
exists, which is the ranking cost, and DB-level correctness is the
differentiator.

**Why the earlier crate was removed, and why this one passes:** the
0.1.4-era rupirate-query-builder filtered in memory after `get()`, loading
whole tables and filtering in Rust while the framework builder already
filters, sorts, and paginates at the database. That failed the necessity
test. This implementation is the opposite shape: it only parses and
validates `?filter[]=&sort=&include=&fields[]=&append=` parameters against a
typed allow-list, then adds clauses to the framework's own `Builder<M>`.
Filtering, sorting, eager loading, and pagination all happen in SQL through
the framework. No parallel ORM, no in-memory filtering.

**Starting state note:** a partial crate from an earlier attempt was already
in the tree and in workspace members, but it did not compile (filter trait
sizing, a moved value in include construction, `QueryBuilder::for_model::<M>()`
turbofish that Rust cannot infer) and had no completion report. This pass
fixed the compile errors, audited the whole crate line by line, added the
missing appends concept, pre-validation, and several bounds, and verified it.

## Framework integration (verified against installed 0.3.0 source)

- `QueryBuilder::apply_to(builder, query_string)` builds on any
  `laravel::db::Builder<M>` the endpoint already has, keeping its clauses
  (published-only, current tenant), so client parameters can only narrow an
  endpoint scope, never widen it. `apply` starts fresh, `get` fetches,
  `paginate` hands the result to the framework paginator.
- Filters become framework conditions with bound values; partial matching
  uses the framework's `contains`/`starts_with`/`ends_with`, which escape
  `%`, `_`, and `\` so wildcards match only themselves (verified in
  laravel-rust-database `like_text`).
- Relation filters use the framework's `exists_where` (EXISTS subquery, no
  join explosion). Includes use `with` / `with_count` / `with_exists` and
  nested `relation.query(...)` eager loads, one query per relation level.
- The provider registers a `QueryBuilders` factory from `QueryBuilderConfig`;
  endpoints building `QueryBuilder::<M>::for_model()` directly need no
  registration and get the same compiled-in defaults.

## Concept classes / API shape

One concept per parameter kind, mirroring upstream's separation, no
mega-builder:

- `AllowedFilter<M>` - `exact` / `exact_nullable`, `partial` /
  `partial_nullable`, `begins_with`, `ends_with`, `operator` (fixed),
  `dynamic_operator` (client picks from an allowed set by prefix),
  `callback` / `try_callback` (upstream scope filters are closures here),
  `relation_exact`, `relation_partial`; plus `.default(value)` and
  `.ignore(value)`. Public name and typed column are separate, so a client
  name can never become an identifier.
- `AllowedSort<M>` - `field`, `relation_count`, `callback`;
  `SortDirection`; `-name` for descending; default sort(s) on the builder;
  optional `tiebreak_by_key()` for stable pagination.
- `AllowedInclude<M>` - `relation`, `count`, `exists`, `callback`, and
  `nested` with children allow-listed level by level.
- `AllowedField` - `field`, `alias`, `relation_field` for sparse fieldsets.
- `AllowedAppend` - computed attributes (`append=excerpt`), validated and
  reported back through `requested_appends`.
- `QueryParams` / `ParameterNames` / `Limits` - strict query-string parsing
  (percent decoding, bracket shapes, repeated-parameter rules) and every
  bound in one place.
- `QueryBuilder<M>` - the entry point: `allowed_filters/sorts/includes/
  fields/appends`, `default_sort(s)`, `strict` / `ignore_invalid`,
  `parameter_names`, `limits`, `validate`, `parse`, `apply`, `apply_to`,
  `apply_params`, `requested_fields`, `requested_fields_for`,
  `requested_appends`, `get`, `paginate`.
- `QueryBuilders` factory + `QueryBuilderServiceProvider` +
  `QueryBuilderConfig` (parameter names, strictness, limits from
  `QUERY_BUILDER_*` env).
- `QueryBuilderError` - typed 400s naming what is allowed (`InvalidFilter`,
  `InvalidSort`, `InvalidInclude`, `InvalidField`, `InvalidAppend`,
  `InvalidFilterValue`, `InvalidOperator`, `TooManyValues`,
  `TooManyParameters`, `MalformedQuery`), 500 `InvalidDefinition` for a bad
  allow-list. Client values echoed in errors are truncated to 64 chars.

Validation is atomic: the whole parameter set, including filter values
parsed against their column types and operator prefixes checked against
their allowed sets, is validated into a plan before any clause is applied
or any callback runs. One invalid parameter refuses the request whole.

## Features vs upstream (spatie/laravel-query-builder)

Parity: exact/partial/operator/dynamic-operator/callback/scope-via-callback
filters, relation filters, default and ignored filter values, field and
relation-count and callback sorts, default sort, relation/count/exists/
callback includes, nested includes, sparse fields, appends, invalid-parameter
errors naming the allowed set, `disable_invalid_*_query_exception` as
`ignore_invalid()`, renamed parameters.
Adapted, because the framework differs from Eloquent: a model query always
reads every column (hydration), so sparse fields and appends are validated
and reported back resolved for the serializer instead of narrowing the
SELECT or toggling an accessor registry; both are documented as such, in the
README limitations too. Count/exists includes take an explicit name instead
of upstream's `postsCount` suffix convention. There is no trashed filter:
the framework has no soft-delete scope to toggle (grep `soft_delete` /
`with_trashed` over laravel-rust-database = 0); filter on a deleted-at
column with a callback. Filter value types cover the framework's column
types: text, i16/i32/i64, u16/u32/u64, f32/f64 (finite only), bool, and the
temporal types Date/Time/DateTime/Timestamp in ISO 8601 forms. No Uuid/Ulid
filter values yet: the framework binds those types but does not re-export
them under a stable path this crate should depend on; use an exact text
filter or a callback. That is a documented gap, not a hidden one.
Stronger than upstream defaults: strict mode is the default and ignoring is
opt-in; every client list is bounded (below); duplicate sort tokens and
empty list tokens are refused; bad definitions (duplicated names, default
sort not allowed, field that is not a column, dynamic operator filter with
no operators, parameter names colliding or carrying syntax, include names
carrying a dot) are caught by `validate()` before any request.

## Hostile coverage

- Allowlist-only everything: unlisted filter/sort/include/field/append
  names, including real but unlisted columns (`filter[password]=x`,
  `include=author.password`-style paths, sort-direction injection such as
  `sort=-title;DROP`), are typed 400s and never reach SQL. In non-strict
  mode they are ignored, never passed through.
- Injection in values is just a value: bound parameters everywhere; typed
  parsing refuses `filter[votes]=50 OR 1=1` and operator smuggling
  (`>=50 OR 1=1`, operators outside the allowed set, missing operator).
- LIKE wildcards in partial filters match literally (tested with `100%`
  vs `1000` titles).
- Bounds: 100 values per filter (callback filters included), 50 filters,
  10 sorts, 20 include paths, 20 appends, 100 sparse fields, 100
  `key=value` pairs, 16,384-byte query string; all configurable, enforced
  in strict and non-strict mode. Include depth is exactly the declared
  tree, so eager loading cannot be widened by asking deeper.
- Type confusion: integer/bool/float/timestamp values parse strictly
  (whole value, finite floats only, `inf`/`NaN` refused); failures are
  400s with the echoed value truncated, no schema leakage beyond the
  allow-list the endpoint itself published.
- Malformed query strings: bad percent encoding, non-UTF-8, NUL bytes,
  wrong bracket shapes, repeated `sort`/`include`/`append` are refused,
  never lossy-decoded into a different name.
- Refusal atomicity is tested with a counting callback filter: a bad value
  on another filter, or an over-limit callback list, runs no callback.

## Tests

33 tests, all passing: 5 unit tests for the parameter parser, 15 package
tests, 13 redteam tests, against SQLite in-memory through the framework
test application (posts/authors/comments, including a `password` column that
exists but is never allow-listed). Clippy `--all-targets` reports zero
warnings, `cargo fmt --check` is clean, and `cargo publish --dry-run`
passes (18 files, 52.9KiB compressed), on the final code. The main dependency carries
`database-sqlite` because the framework database crate does not compile
without a driver (the dry-run verify caught this); nothing in the crate is
SQLite-specific.

Verification ran in an isolated copy of the two crates with their own target
directory (`~/workspace/.tmpdir/iso-rupirate/`), because the shared workspace
did not resolve at the start of this pass (facade requires `rupirate-excel
^0.2`, the tree has 0.3.0, from a concurrent builder) and its target lock was
saturated. The crate is already a workspace member; a workspace-level
`cargo test -p rupirate-query-builder` still needs one run by the
coordinator once resolution is repaired. Cargo.lock was left alone.

## Docs

README (113 lines) + DOCUMENTATION.md per the two-file spec, facade-first
install (`features = ["query_builder"]`), facade-path examples, absolute
GitHub blob URLs under `rupirate/rupirate-query-builder/`, CHANGELOG 0.1.0,
MIT LICENSE matching siblings, publish include list complete
(DOCUMENTATION.md was missing from it and is now included). No em-dashes in
README/DOCUMENTATION. Design defaults are mine: strict by default, the
limit values, explicit count/exists include names, fields/appends reported
rather than applied to the SELECT.

## Facade wiring needed (coordinator)

- `rupirate/Cargo.toml`: `rupirate-query-builder = { version = "0.1", path = "../rupirate-query-builder", optional = true }`
- feature: `query_builder = ["dep:rupirate-query-builder"]`
- `rupirate/src/lib.rs`: `#[cfg(feature = "query_builder")] pub use rupirate_query_builder as query_builder;`

## Caveats

Never run in a real application. Audit and hardening were my own, not
independent, and part of the code came from an earlier attempt in this
program that I audited rather than wrote. Database proofs are SQLite only;
partial matching follows each database's LIKE case rules (documented).
Sparse fields and appends do not narrow the SELECT or compute attributes;
they validate and report, by design and documented. No Uuid/Ulid filter
values (above). Needs from user: none to build; ship approval and facade
integration are the coordinator's/user's call. One judgment call worth
surfacing: strict-by-default will 400 existing clients that send unlisted
parameters; `ignore_invalid()` is the upstream-compatible escape hatch.
