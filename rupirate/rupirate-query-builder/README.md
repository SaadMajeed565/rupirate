# rupirate-query-builder

[![crates.io](https://img.shields.io/crates/v/rupirate-query-builder.svg)](https://crates.io/crates/rupirate-query-builder)
[![downloads](https://img.shields.io/crates/d/rupirate-query-builder.svg)](https://crates.io/crates/rupirate-query-builder)
[![license](https://img.shields.io/crates/l/rupirate-query-builder.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-query-builder/LICENSE)
[![docs.rs](https://docs.rs/rupirate-query-builder/badge.svg)](https://docs.rs/rupirate-query-builder)

Allow-listed API query parameters for Laravel Rust. An endpoint declares what clients may ask for, with typed model columns and relation methods instead of strings. The request's `filter`, `sort`, `include`, `fields`, and `append` parameters are validated against that allow-list, then applied on top of the framework's own query builder. An unlisted name is a typed `400` naming what is allowed, and it never reaches SQL.

## Features

- One concept class per parameter kind: `AllowedFilter`, `AllowedSort`, `AllowedInclude`, `AllowedField`, and `AllowedAppend`.
- Filters: exact, partial, begins-with, ends-with, fixed and dynamic operators, callbacks, and relation filters, with values parsed as the column's type.
- Sorts by column, by relation count, or by callback, with default sorts and a stable pagination tiebreak.
- Includes for relations, relation counts and existence, nested include paths, and callbacks, allow-listed level by level.
- Sparse fieldsets and appends, validated against the allow-list and handed back for your serializer to shape the response.
- Strict validation by default: the whole parameter set is checked before any clause is applied, so refusal is atomic.
- Request limits on filters, values, sorts, includes, fields, appends, and query-string size, so one request cannot become an unbounded query.
- Parameter names, strictness, and limits configurable per endpoint or once for the whole application.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["query_builder"] }
```

```bash
# Or with cargo:
cargo add rupirate --features query_builder
```

Or install the crate directly:

```toml
[dependencies]
rupirate-query-builder = "0.1.1"
```

Examples use the facade paths (`rupirate::query_builder::...`). If you installed the crate directly, use `rupirate_query_builder::...` instead.

Endpoints that build a `QueryBuilder` directly need no registration. Register the provider to set parameter names, strictness, and limits once for the whole application through the injected `QueryBuilders` factory:

```rust
use laravel::Application;
use rupirate::query_builder::QueryBuilderServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(QueryBuilderServiceProvider);
});
```

There are no migrations. The package builds on the framework model layer and its query builder.

## Quick Start

Declare what the endpoint allows, then hand the builder the request's query string. This blog endpoint lists published posts. `Post` is your model, with typed columns such as `Post::title` and relations such as `Post::author`:

```rust
use laravel::http::Request;
use laravel::model::Model;
use rupirate::query_builder::{
    AllowedFilter, AllowedInclude, AllowedSort, Operator, QueryBuilder,
};

async fn index(request: Request) -> laravel::Result<Vec<Post>> {
    let query_string = request.uri().query().unwrap_or("");
    let posts = QueryBuilder::<Post>::for_model()
        .allowed_filters([
            AllowedFilter::partial("title", Post::title),
            AllowedFilter::exact("author_id", Post::author_id),
            AllowedFilter::dynamic_operator(
                "votes",
                Post::votes,
                [Operator::GreaterThanOrEqual, Operator::LessThanOrEqual],
            ),
        ])
        .allowed_sorts([
            AllowedSort::field("title", Post::title),
            AllowedSort::field("created_at", Post::created_at),
        ])
        .allowed_includes([AllowedInclude::relation("author", Post::author)])
        .default_sort("-created_at")
        .tiebreak_by_key()
        .apply_to(Post::query().filter(Post::published.eq(true)), query_string)?
        .get()
        .await?;
    Ok(posts)
}
```

Now `GET /posts?filter[title]=hello&sort=title&include=author` returns published posts whose title contains `hello`, ordered by title, with authors loaded. `GET /posts?filter[votes]=>=50` returns published posts with at least 50 votes. `GET /posts?filter[password]=x` is a `400`: ``filter `password` is not allowed; allowed filters: title, author_id, votes``.

Your own clauses stay in place. `apply_to` builds on the query you already scoped, so clients filter within your scope and never outside it.

## Configuration

These settings build the injected `QueryBuilders` factory. A `QueryBuilder` built directly with `QueryBuilder::for_model()` uses the same defaults compiled in, and every setting can be overridden per endpoint on the builder.

| Env var | Default | Description |
|---|---|---|
| `QUERY_BUILDER_FILTER_PARAMETER` | `filter` | The query parameter that carries filters: `filter[name]=value`. |
| `QUERY_BUILDER_SORT_PARAMETER` | `sort` | The query parameter that carries sorts: `sort=-created_at`. |
| `QUERY_BUILDER_INCLUDE_PARAMETER` | `include` | The query parameter that carries includes: `include=author`. |
| `QUERY_BUILDER_FIELDS_PARAMETER` | `fields` | The query parameter that carries sparse fields: `fields[posts]=id,title`. |
| `QUERY_BUILDER_APPEND_PARAMETER` | `append` | The query parameter that carries appends: `append=excerpt`. |
| `QUERY_BUILDER_STRICT` | `true` | Whether an unlisted filter, sort, include, field, or append is an error. When `false`, unlisted parameters are ignored. |
| `QUERY_BUILDER_MAX_FILTER_VALUES` | `100` | The most comma-separated values one filter may carry. |
| `QUERY_BUILDER_MAX_FILTERS` | `50` | The most filters one request may carry. |
| `QUERY_BUILDER_MAX_SORTS` | `10` | The most sorts one request may carry. |
| `QUERY_BUILDER_MAX_INCLUDES` | `20` | The most include paths one request may carry. |
| `QUERY_BUILDER_MAX_APPENDS` | `20` | The most appends one request may carry. |
| `QUERY_BUILDER_MAX_FIELDS` | `100` | The most sparse fields one request may carry, across every fieldset. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-query-builder/DOCUMENTATION.md) for the full guide: every filter, sort, and include kind, sparse fields, appends, errors, limits, and the API reference.

## Limitations

- Sparse fields do not narrow the `SELECT`. A model query reads every column, because a model needs them all to hydrate. Fields are validated and the resolved list is handed back for your serializer to shape the response.
- Appends work the same way. There is no accessor registry to toggle, so the resolved append list is handed back for your serializer to compute.
- Filter values are parsed for the column types the package knows: strings, integers, floats, booleans, and the framework date and time types. A column of another type needs a callback filter.
- The package test suite runs on SQLite. The generated clauses go through the framework query builder, but Postgres and MySQL have not been run live.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-query-builder/LICENSE).
