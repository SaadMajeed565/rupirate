# Query Builder

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Filters](#filters)
- [Sorts](#sorts)
- [Includes](#includes)
- [Sparse Fields](#sparse-fields)
- [Appends](#appends)
- [Applying Parameters](#applying-parameters)
- [Errors](#errors)
- [Limits](#limits)
- [Strict Mode](#strict-mode)
- [Renaming Parameters](#renaming-parameters)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Query Builder turns API query parameters into model queries, but only the parameters you allow. You declare the filters, sorts, includes, fields, and appends an endpoint accepts, with typed columns and relation methods instead of strings. A client asking for anything else gets a `400` naming what is allowed, and the unlisted name never reaches SQL.

The package is a port of `spatie/laravel-query-builder` for Laravel PHP, rebuilt natively in Rust on the framework's own query builder. It is not affiliated with Spatie or Laravel.

The running example is a blog `Post` with an `author` and `comments`. Every section uses it.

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

Endpoints that build a `QueryBuilder` directly work without the provider. Inject the `QueryBuilders` factory when you want the configured defaults:

```rust
let posts = query_builders.for_model::<Post>()
    .allowed_filters([AllowedFilter::partial("title", Post::title)])
    .get(query_string)
    .await?;
```

## Getting Started

`src/query_builder.rs` holds `QueryBuilder`, the entry point. Declare the allow-list, then hand it the request's query string:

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

`GET /posts?filter[title]=hello&sort=title&include=author` returns published posts whose title contains `hello`, ordered by title, with authors loaded. `filter[password]=x` is a `400` naming the allowed filters. Parameters the package does not own, such as `page`, are ignored and left to the paginator.

`apply_to` builds on a query you already have, keeping its clauses. That is how an endpoint scopes every request - published posts only, the current tenant - while clients filter within that scope. `apply` starts from a fresh query, `get` fetches, and `paginate` hands the result to the framework paginator.

## Filters

`src/filter.rs` holds `AllowedFilter`. The public name a client sends and the column it filters are separate on purpose: the client only names the filter, and the column comes from a typed model column in your code.

### Exact filters

An exact filter matches the column value. Comma-separated values become an `IN` list:

```rust
AllowedFilter::exact("status", Post::status)
```

`filter[status]=draft,published` keeps both. Values are parsed as the column's type, so `filter[votes]=many` on an integer column is a `400`, not a database error. Booleans accept `true`, `false`, `1`, and `0`. `exact_nullable` does the same on a nullable column; NULL rows never match a sent value.

Array syntax collects values too: `filter[status][]=draft&filter[status][]=published`. A repeated scalar filter keeps the last value, the way PHP array parameters behave upstream.

### Partial filters

A partial filter matches a substring of a text column:

```rust
AllowedFilter::partial("title", Post::title)
```

`filter[title]=hello` keeps titles containing `hello`, case-insensitively where the database's `LIKE` is. `%`, `_`, and `\` in the value match only themselves, so a client cannot widen the match with wildcards. Comma-separated values match any of them. `begins_with` and `ends_with` match a prefix and a suffix with the same escaping, and `partial_nullable` works on a nullable text column.

### Operator filters

A fixed operator filter compares every value the same way:

```rust
AllowedFilter::operator("since", Post::created_at, Operator::GreaterThanOrEqual)
```

A dynamic operator filter lets the client pick from the operators you allow, by prefixing the value:

```rust
AllowedFilter::dynamic_operator("votes", Post::votes, [
    Operator::GreaterThanOrEqual,
    Operator::LessThanOrEqual,
    Operator::Equal,
])
```

`filter[votes]=>=100` keeps posts with at least 100 votes, and `filter[votes]=>=10,<=20` is a range, because comma-separated comparisons must all hold. An operator outside the allowed set is refused. A value with no prefix is refused unless `Operator::Equal` is allowed, in which case it means equality. The remainder after the prefix must parse as the column type, so `>=50 OR 1=1` is a `400`.

### Callback filters

A callback filter is a filter of your own. The closure receives the query and the values exactly as sent:

```rust
AllowedFilter::callback("popular", |query, value| {
    if value.first() == "yes" {
        query.filter(Post::votes.ge(50))
    } else {
        query
    }
})
```

This covers upstream's scope filters too: a model scope is a closure that calls it. `try_callback` is the same closure returning a typed error when it refuses its values. `FilterValue` gives you `first()`, `values()`, and `split()` for comma-separated parts.

### Relation filters

A relation filter matches on a related model's column, as an `EXISTS` subquery:

```rust
AllowedFilter::relation_exact("author_name", Post::author, User::name)
```

`filter[author_name]=Taylor` keeps Taylor's posts. `relation_partial` matches a substring of a related text column with the same wildcard escaping as a partial filter.

### Default and ignored values

`default` applies the filter when the client does not send it, and a sent value replaces it entirely:

```rust
AllowedFilter::exact("status", Post::status).default("published")
```

`ignore` skips the filter when the client sends exactly that value, so `filter[status]=all` can mean "do not filter by status":

```rust
AllowedFilter::exact("status", Post::status).ignore("all")
```

## Sorts

`src/sort.rs` holds `AllowedSort`. Clients send `sort=title` for ascending, `sort=-title` for descending, and comma-separate several sorts.

### Field sorts

```rust
AllowedSort::field("title", Post::title)
```

The column comes from a typed model column, so an unlisted sort name can never become an identifier in SQL. Sending the same sort twice is refused.

### Relation count sorts

`relation_count` sorts by how many related rows each model has, and loads that count:

```rust
AllowedSort::relation_count("comments_count", Post::comments)
```

`sort=-comments_count` puts the most-commented post first, and `post.comments.count()` is available afterwards.

### Callback sorts

A callback sort receives the query and the requested direction:

```rust
AllowedSort::callback("popularity", |query, direction| match direction {
    SortDirection::Ascending => query.order_by(col("votes").asc()),
    SortDirection::Descending => query.order_by(col("votes").desc()),
})
```

### Default sort

`default_sort` applies when the client sends no `sort`, in the same syntax. The sort must also be allowed:

```rust
.default_sort("-created_at")
```

Without a default, an unsorted request stays unordered, which makes pagination unstable. Set one, and add `tiebreak_by_key()` to append the model key as the final ordering so equal rows page in a stable sequence.

## Includes

`src/include.rs` holds `AllowedInclude`. Clients send `include=author,comments`.

### Relation includes

```rust
AllowedInclude::relation("author", Post::author)
```

The relation loads into every returned model, with one query per relation level, the framework's eager loading.

### Count and exists includes

`count` counts a relation without loading it, and `exists` checks whether it has any rows:

```rust
AllowedInclude::count("comments_count", Post::comments)
AllowedInclude::exists("comments_exists", Post::comments)
```

After `include=comments_count`, `post.comments.count()` is available. This is upstream's `postsCount` include, with the name chosen by you instead of a suffix convention.

### Nested includes

`nested` declares the includes allowed under a relation:

```rust
AllowedInclude::nested("author", Post::author, [
    AllowedInclude::relation("posts", User::posts),
])
```

`include=author` loads the author, and `include=author.posts` also loads each author's posts. Paths are allow-listed level by level: a path deeper than the declared tree, such as `author.posts.comments`, is refused. A client can therefore never eager-load a relation the endpoint did not offer, however deep it asks.

### Callback includes

A callback include adds its own eager loads, for a relation loaded with clauses:

```rust
AllowedInclude::callback("published_comments", |query| {
    query.with(Post::comments.query(|comments| {
        comments.filter(Comment::published.eq(true))
    }))
})
```

## Sparse Fields

`src/field.rs` holds `AllowedField`. Clients send `fields[posts]=id,title`.

```rust
.allowed_fields([
    AllowedField::field(Post::id),
    AllowedField::field(Post::title),
    AllowedField::alias("headline", Post::title),
    AllowedField::relation_field("author", "name"),
])
```

> [!NOTE]
> A model query in Laravel Rust always reads every column, because a model needs them all to hydrate. Sparse fields therefore do not narrow the `SELECT`. They are validated against the allow-list - an unlisted field or table is a `400`, never a selected identifier - and the resolved list is handed back so your serializer shapes the response with exactly the fields the client asked for.

Read the resolved fields back from the parsed parameters:

```rust
let params = builder.parse(query_string)?;
let fields = builder.requested_fields(&params)?;        // Option<Vec<String>>
let author_fields = builder.requested_fields_for(&params, "author")?;
let posts = builder.apply_params(Post::query(), &params)?.get().await?;
```

`requested_fields` returns the model's columns with aliases resolved and the key first, or `None` when the client sent no fieldset for the model, meaning every field. `fields=id,title` without a table addresses the model's own table.

## Appends

`src/append.rs` holds `AllowedAppend`. Clients send `append=excerpt,reading_time` for computed attributes your serializer adds.

```rust
.allowed_appends([
    AllowedAppend::new("excerpt"),
    AllowedAppend::new("reading_time"),
])
```

A model has no accessor registry for this package to toggle, so appends work like sparse fields: they are validated against the allow-list, and the resolved list is handed back for your serializer to compute. An unlisted append is a `400`; a client never gets to name a method and have it invoked.

```rust
let params = builder.parse(query_string)?;
let appends = builder.requested_appends(&params)?;  // Vec<String>
```

## Applying Parameters

`apply` starts from a fresh query, `apply_to` builds on yours, and `apply_params` takes parameters you parsed once. Validation of the whole parameter set happens before any clause is applied, so refusal is atomic: one invalid parameter refuses the request whole, and the valid half never runs on its own.

`get` applies and fetches. `paginate` applies and hands the query to the framework paginator, which reads the `page` parameter from the request itself.

Call `validate` in a test to catch a bad allow-list - a duplicated name, a default sort that is not allowed, a field that is not a column - at build time instead of on the first request. `apply` runs the same check first either way.

## Errors

`src/error.rs` holds `QueryBuilderError`, the typed error invalid parameters produce. Refusals carry a `400` status when the error reaches a handler with `?`, matching upstream's `InvalidFilterQuery` and friends, and the message names what is allowed instead.

| Variant | When |
| --- | --- |
| `InvalidFilter` | `filter[name]` named a filter that is not allowed. |
| `InvalidSort` | `sort` named a sort that is not allowed. |
| `InvalidInclude` | `include` named an include, or a nested path, that is not allowed. |
| `InvalidField` | `fields[table]` named a field, or a table, that is not allowed. |
| `InvalidAppend` | `append` named a computed attribute that is not allowed. |
| `InvalidFilterValue` | A value could not be read as the column's type. |
| `InvalidOperator` | A dynamic operator filter got an operator outside its set, or none. |
| `TooManyValues` | One filter carried more values than the limit. |
| `TooManyParameters` | More filters, sorts, includes, or pairs than the limit. |
| `MalformedQuery` | Bad percent encoding, a `filter` without a name, a repeated `sort`. |
| `InvalidDefinition` | The allow-list itself is inconsistent. A `500`: a programming error. |

Client values echoed in error messages are truncated, so a huge value does not become a huge response.

## Limits

Every list a client sends is bounded, so one request cannot become an unbounded query. The defaults:

| Limit | Default |
| --- | --- |
| Values in one filter | 100 |
| Filters in one request | 50 |
| Sorts in one request | 10 |
| Include paths in one request | 20 |
| Appends in one request | 20 |
| Sparse fields in one request | 100 |
| `key=value` pairs in the query string | 100 |
| Query string length | 16,384 bytes |

Replace them per endpoint with `limits`, or for the whole application through the configuration:

```rust
.limits(Limits { max_filter_values: 10, ..Limits::default() })
```

Limits are enforced in both strict and non-strict mode. They are protection, not validation taste.

## Strict Mode

Strict mode is the default: an unlisted filter, sort, include, field, or append is a `400`. A typo'd parameter silently returning unfiltered results is how data leaks, so ignoring is never the default.

`ignore_invalid()` (or `strict(false)`, or `QUERY_BUILDER_STRICT=false`) ignores unlisted parameters instead, upstream's `disable_invalid_*_query_exception` behaviour. Malformed values for allowed filters, and every limit, are still refused.

## Renaming Parameters

Rename the five parameters when `filter` or `sort` already means something else in your API:

```rust
.parameter_names(ParameterNames {
    filter: "f".to_string(),
    sort: "s".to_string(),
    include: "with".to_string(),
    fields: "only".to_string(),
    append: "with_append".to_string(),
})
```

The old names then belong to your endpoint again and are ignored by this package.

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

These build the injected `QueryBuilders` factory. A `QueryBuilder` built directly uses the same defaults compiled in, and every setting can be overridden per endpoint. Applications override the section in `src/config/` like any other section.

## Limitations

- A model query always reads every column, because a model needs them all to hydrate. Sparse fields are validated and reported back for response shaping; they do not narrow the `SELECT`, for the model or for included relations.
- There is no trashed filter: the framework has no soft-delete scope for it to toggle. Filter on your own deleted-at column with a callback filter.
- Filter values are not trimmed: a space is part of the value the client sent. Sort, include, and field tokens are trimmed, and an empty token in those lists is malformed.
- A repeated scalar filter keeps the last value. Array syntax (`filter[name][]=`) collects values instead.
- Database proofs are SQLite only. Partial matching follows each database's `LIKE` case rules: PostgreSQL and MySQL ignore case broadly, SQLite for ASCII letters.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-query-builder/LICENSE).
