# rupirate-query-builder

Allow-listed filter, sort, include, fields, and append query parameters turned into model queries, for Laravel Rust.

An endpoint declares what clients may ask for, with typed columns and relation methods instead of strings. The request's `?filter[]=&sort=&include=&fields[]=&append=` parameters are validated against that allow-list - an unlisted name is a typed `400` naming what is allowed, and never reaches SQL - then applied on top of the framework's own query builder. It is a port of `spatie/laravel-query-builder` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- Exact, partial, begins-with, and ends-with filters, with comma-separated values as `IN` / `OR` lists and strict typed value parsing.
- Fixed and dynamic operator filters (`filter[votes]=>=100`), where operators outside the allowed set are refused.
- Callback filters and relation filters (`filter[author_name]=Taylor` as an `EXISTS` subquery), plus default and ignored filter values.
- Field, relation-count, and callback sorts with `-` for descending, a default sort, and an optional key tiebreak for stable pagination.
- Relation, count, exists, and callback includes, with nested paths (`include=author.posts`) allow-listed level by level.
- Sparse fields and appends validated against the allow-list and reported back resolved, so your serializer shapes exactly what was asked for and computes no attribute that was not.
- Every client list is bounded: filter values, filters, sorts, includes, and the query string itself all have configurable limits.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["query_builder"] }
```

```bash
# Or with cargo:
cargo add rupirate --features query_builder
```

Examples use the facade paths (`rupirate::query_builder::`). If you installed the crate directly, use `rupirate_query_builder::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-query-builder = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-query-builder = { path = "../rupirate-query-builder" }
```

Register the provider to set parameter names, strictness, and limits once for the application:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::query_builder::QueryBuilderServiceProvider);
})
```

Endpoints that build a `QueryBuilder` directly work without the provider; inject the `QueryBuilders` factory when you want the configured defaults.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::query_builder::{
    AllowedFilter, AllowedInclude, AllowedSort, QueryBuilder,
};

let posts = QueryBuilder::<Post>::for_model()
    .allowed_filters([
        AllowedFilter::partial("title", Post::title),
        AllowedFilter::exact("author_id", Post::author_id),
    ])
    .allowed_sorts([
        AllowedSort::field("title", Post::title),
        AllowedSort::field("created_at", Post::created_at),
    ])
    .allowed_includes([AllowedInclude::relation("author", Post::author)])
    .default_sort("-created_at")
    .apply_to(Post::query().filter(Post::published.eq(true)), query_string)?
    .paginate(25)
    .await?;
```

`GET /posts?filter[title]=hello&sort=title&include=author` returns published posts whose title contains `hello`, ordered by title, with authors loaded. `filter[password]=x` is a `400` naming the allowed filters.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `QUERY_BUILDER_FILTER_PARAMETER` | `filter` | Parameter carrying filters. |
| `QUERY_BUILDER_SORT_PARAMETER` | `sort` | Parameter carrying sorts. |
| `QUERY_BUILDER_INCLUDE_PARAMETER` | `include` | Parameter carrying includes. |
| `QUERY_BUILDER_FIELDS_PARAMETER` | `fields` | Parameter carrying sparse fields. |
| `QUERY_BUILDER_APPEND_PARAMETER` | `append` | Parameter carrying appends. |
| `QUERY_BUILDER_STRICT` | `true` | Refuse unlisted parameters instead of ignoring them. |
| `QUERY_BUILDER_MAX_FILTER_VALUES` | `100` | Most values one filter may carry. |
| `QUERY_BUILDER_MAX_FILTERS` | `50` | Most filters one request may carry. |
| `QUERY_BUILDER_MAX_SORTS` | `10` | Most sorts one request may carry. |
| `QUERY_BUILDER_MAX_INCLUDES` | `20` | Most include paths one request may carry. |
| `QUERY_BUILDER_MAX_APPENDS` | `20` | Most appends one request may carry. |
| `QUERY_BUILDER_MAX_FIELDS` | `100` | Most sparse fields one request may carry. |

These build the injected `QueryBuilders` factory. Every setting can also be overridden per endpoint on the builder.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-query-builder/DOCUMENTATION.md) for the full guide: every filter kind, sorts, nested includes, sparse fields, appends, errors, and limits.

## Limitations

- A model query always reads every column, because a model needs them all to hydrate. Sparse fields are validated and reported back for response shaping; they do not narrow the `SELECT`.
- There is no trashed filter: the framework has no soft-delete scope for it to toggle. Filter on your own deleted-at column with a callback filter.
- Filter values are not trimmed: a space is part of the value. Sort, include, and field tokens are trimmed.
- Database proofs are SQLite only. Partial matching follows each database's `LIKE` case rules.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-query-builder/LICENSE).
