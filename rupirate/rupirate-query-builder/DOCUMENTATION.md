# rupirate-query-builder

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Filters](#filters)
  - [Exact filters](#exact-filters)
  - [Partial filters](#partial-filters)
  - [Operator filters](#operator-filters)
  - [Callback filters](#callback-filters)
  - [Relation filters](#relation-filters)
  - [Default and ignored values](#default-and-ignored-values)
  - [Filter value types](#filter-value-types)
- [Sorts](#sorts)
  - [Field sorts](#field-sorts)
  - [Relation count sorts](#relation-count-sorts)
  - [Callback sorts](#callback-sorts)
  - [Default sort](#default-sort)
- [Includes](#includes)
  - [Relation includes](#relation-includes)
  - [Count and exists includes](#count-and-exists-includes)
  - [Nested includes](#nested-includes)
  - [Callback includes](#callback-includes)
- [Sparse Fields](#sparse-fields)
- [Appends](#appends)
- [Applying Parameters](#applying-parameters)
- [Errors](#errors)
- [Limits](#limits)
- [Strict Mode](#strict-mode)
- [Renaming Parameters](#renaming-parameters)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [QueryBuilder](#querybuilder)
  - [Allow-list types](#allow-list-types)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-query-builder` turns allow-listed API query parameters into model queries for your Laravel Rust application. An endpoint declares what clients may ask for, with typed model columns and relation methods instead of strings. The request's parameters are validated against that allow-list, then applied on top of the framework's own query builder.

Five parameter kinds, one concept class each:

- **`AllowedFilter`** for `filter[name]=value`: exact, partial, operator, callback, and relation filters.
- **`AllowedSort`** for `sort=-created_at`: column sorts, relation count sorts, and callback sorts.
- **`AllowedInclude`** for `include=author,comments`: relation, count, exists, nested, and callback includes.
- **`AllowedField`** for `fields[posts]=id,title`: sparse fieldsets.
- **`AllowedAppend`** for `append=excerpt`: computed attributes your serializer adds.

`QueryBuilder` is the entry point. You declare the allow-list on it and hand it the request's query string. It validates the whole parameter set first. An unlisted filter, sort, include, field, or append is a typed `400` naming what is allowed, and nothing reaches SQL on refusal: validation happens before any clause is applied, and unlisted names are never turned into identifiers. Only then does it add clauses to the query, building on the framework builder rather than replacing it. Start from any query you already have, with your own clauses in place.

This guide uses one example throughout: a blog. Ada and Taylor write posts, posts have comments, and the `GET /posts` endpoint lists published posts. Clients filter by title, author, status, and votes, sort by title, votes, or date, include authors and comments, and ask for sparse fields and computed appends. The models are:

```rust
use laravel::model::{model, BelongsTo, HasMany};

#[model]
pub struct User {
    pub id: i64,
    pub name: String,
    #[has_many(foreign_key = "author_id")]
    pub posts: HasMany<Post>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

#[model]
pub struct Post {
    pub id: i64,
    pub author_id: i64,
    pub title: String,
    pub status: String,
    pub votes: i64,
    pub published: bool,
    #[belongs_to]
    pub author: BelongsTo<User>,
    #[has_many]
    pub comments: HasMany<Comment>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

#[model]
pub struct Comment {
    pub id: i64,
    pub post_id: i64,
    pub body: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}
```

The typed columns and relations the allow-list uses, such as `Post::title` and `Post::author`, come from the model definitions. Swap in your own models. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["query_builder"] }
```

```bash
# Or with cargo:
cargo add rupirate --features query_builder
```

Or install the crate directly:

```toml
[dependencies]
rupirate-query-builder = "0.2.0"
```

Examples in this guide use the facade paths (`rupirate::query_builder::...`). If you installed the crate directly, use `rupirate_query_builder::...` instead. Everything else is identical.

Endpoints that build a `QueryBuilder` directly need no registration. Register the provider to set parameter names, strictness, and limits once for the whole application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::query_builder::QueryBuilderServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(QueryBuilderServiceProvider);
});
```

The provider discovers the `QUERY_BUILDER_*` configuration and registers the `QueryBuilders` factory. Inject the factory in a handler and call `for_model` per endpoint. There are no migrations.

## Getting Started

Declare the blog endpoint's allow-list once, as a function your handler calls. The endpoint scopes every request to published posts, and clients filter within that scope:

```rust
use laravel::http::Request;
use laravel::model::Model;
use rupirate::query_builder::{
    AllowedAppend, AllowedField, AllowedFilter, AllowedInclude, AllowedSort, Operator,
    QueryBuilder,
};

fn posts_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model()
        .allowed_filters([
            AllowedFilter::partial("title", Post::title),
            AllowedFilter::exact("status", Post::status),
            AllowedFilter::exact("author_id", Post::author_id),
            AllowedFilter::exact("published", Post::published),
            AllowedFilter::dynamic_operator(
                "votes",
                Post::votes,
                [
                    Operator::GreaterThanOrEqual,
                    Operator::LessThanOrEqual,
                    Operator::Equal,
                ],
            ),
            AllowedFilter::relation_exact("author_name", Post::author, User::name),
        ])
        .allowed_sorts([
            AllowedSort::field("title", Post::title),
            AllowedSort::field("votes", Post::votes),
            AllowedSort::field("created_at", Post::created_at),
            AllowedSort::relation_count("comments_count", Post::comments),
        ])
        .allowed_includes([
            AllowedInclude::nested(
                "author",
                Post::author,
                [AllowedInclude::relation("posts", User::posts)],
            ),
            AllowedInclude::relation("comments", Post::comments),
            AllowedInclude::count("comments_count", Post::comments),
            AllowedInclude::exists("comments_exists", Post::comments),
        ])
        .allowed_fields([
            AllowedField::field(Post::id),
            AllowedField::field(Post::title),
            AllowedField::alias("headline", Post::title),
            AllowedField::field(Post::votes),
            AllowedField::relation_field("author", "name"),
        ])
        .allowed_appends([
            AllowedAppend::new("excerpt"),
            AllowedAppend::new("reading_time"),
        ])
        .default_sort("-votes")
        .tiebreak_by_key()
}

async fn index(request: Request) -> laravel::Result<Vec<Post>> {
    let query_string = request.uri().query().unwrap_or("");
    let posts = posts_builder()
        .apply_to(Post::query().filter(Post::published.eq(true)), query_string)?
        .get()
        .await?;
    Ok(posts)
}
```

Each `allowed_*` call adds to the list, so you can call them more than once or build the list conditionally. The public name is what the client sends. The column or relation is what it becomes. The two never have to match, which is how `author_name` filters through the author relation and `headline` aliases the title column.

With this endpoint:

| Request | Result |
|---|---|
| `GET /posts` | Published posts, most votes first, by the default sort. |
| `GET /posts?filter[title]=hello` | Published posts whose title contains `hello`. |
| `GET /posts?filter[author_name]=Ada&sort=title` | Ada's published posts, ordered by title. |
| `GET /posts?filter[votes]=>=50&include=author,comments_count` | Published posts with at least 50 votes, authors and comment counts loaded. |
| `GET /posts?filter[password]=x` | A `400` naming the allowed filters. Nothing is queried. |

The rest of this guide takes each parameter kind in turn, using the same blog endpoint.

## Filters

Filters live in `src/filter.rs`. Clients send `filter[name]=value`. Several filters combine with AND. One filter with several comma-separated values matches any of them, as each kind below describes.

### Exact filters

An exact filter matches the column against the value, parsed as the column's type. Comma-separated values become an `IN` list:

```rust
use rupirate::query_builder::{AllowedFilter, QueryBuilder};

fn status_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_filters([
        AllowedFilter::exact("status", Post::status),
        AllowedFilter::exact("author_id", Post::author_id),
        AllowedFilter::exact("published", Post::published),
    ])
}
```

`filter[status]=published` matches published posts. `filter[status]=draft,published` matches either. Array syntax collects values too: `filter[status][]=draft&filter[status][]=published`. A repeated scalar filter, `filter[status]=draft&filter[status]=published`, keeps the last value.

Values parse as the column type. `filter[author_id]=many` on an integer column is a `400`: ``filter `author_id` value `many` is not an integer``. An empty value list is refused too. It never becomes "no condition", which would silently return unfiltered rows.

For a nullable column, use `exact_nullable` with the `Option` column type: a post with a `subtitle: Option<String>` column takes `AllowedFilter::exact_nullable("subtitle", Post::subtitle)`. The values still parse as the inner type.

### Partial filters

A partial filter matches a substring, case-insensitively where the database collation allows:

```rust
use rupirate::query_builder::{AllowedFilter, QueryBuilder};

fn title_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model()
        .allowed_filters([AllowedFilter::partial("title", Post::title)])
}
```

`filter[title]=hello` matches "Hello World" and "Hello Draft". Several values match any of them: `filter[title]=hello,rust` matches titles containing either word.

`begins_with` and `ends_with` match a prefix or a suffix instead:

```rust
use rupirate::query_builder::AllowedFilter;

fn title_edges() -> [AllowedFilter<Post>; 2] {
    [
        AllowedFilter::begins_with("title_starts", Post::title),
        AllowedFilter::ends_with("title_ends", Post::title),
    ]
}
```

`partial_nullable` is the partial filter for an `Option<String>` column.

### Operator filters

An operator filter compares the column with one fixed operator. The client sends only the value:

```rust
use rupirate::query_builder::{AllowedFilter, Operator, QueryBuilder};

fn popular_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_filters([AllowedFilter::operator(
        "min_votes",
        Post::votes,
        Operator::GreaterThanOrEqual,
    )])
}
```

`filter[min_votes]=50` matches posts with at least 50 votes. Several values each add their own comparison, so `filter[min_votes]=50,100` requires both, which means at least 100.

A dynamic operator filter lets the client choose the operator from the set you allow, as a prefix on the value:

```rust
use rupirate::query_builder::{AllowedFilter, Operator, QueryBuilder};

fn votes_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_filters([AllowedFilter::dynamic_operator(
        "votes",
        Post::votes,
        [
            Operator::GreaterThanOrEqual,
            Operator::LessThanOrEqual,
            Operator::Equal,
        ],
    )])
}
```

`filter[votes]=>=50` and `filter[votes]=<=10` work. `filter[votes]=50` also works, because `Equal` is in the allowed set and a value with no operator prefix means equal. `filter[votes]=!=50` is a `400` naming the allowed operators, because `NotEqual` is not in the set. When `Equal` is not allowed, a value with no operator prefix is refused the same way.

The operators are `Equal` (`=`), `NotEqual` (`!=`, also sent as `<>`), `LessThan` (`<`), `LessThanOrEqual` (`<=`), `GreaterThan` (`>`), and `GreaterThanOrEqual` (`>=`). `operator.symbol()` returns the symbol. Allowing no operators, or the same operator twice, is an invalid definition and fails validation before any request is served.

### Callback filters

A callback filter is your own closure. It receives the query and the filter value, and returns the query with its clauses added. This is also how a model scope becomes a filter: the closure calls it.

```rust
use rupirate::query_builder::{AllowedFilter, QueryBuilder};

fn popular_filter_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_filters([AllowedFilter::callback(
        "popular",
        |query, value| {
            if value.first() == "yes" {
                query.filter(Post::votes.ge(50))
            } else {
                query
            }
        },
    )])
}
```

`filter[popular]=yes` keeps posts with at least 50 votes. Any other value adds no clause.

`FilterValue` gives you `first()` for the first value, `values()` for every value sent, and `split()` for the comma-separated parts across all values. Callback filters get the same value limit as built-in ones. A callback that carries too many values is refused before the callback runs.

`try_callback` is the same closure returning a `QueryBuilderResult`, for a filter that refuses its own values with a typed error:

```rust
use rupirate::query_builder::{AllowedFilter, QueryBuilder, QueryBuilderError};

fn checked_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_filters([AllowedFilter::try_callback(
        "popular",
        |query, value| match value.first() {
            "yes" => Ok(query.filter(Post::votes.ge(50))),
            "no" => Ok(query),
            other => Err(QueryBuilderError::InvalidFilterValue {
                filter: "popular".to_string(),
                value: other.to_string(),
                expected: "`yes` or `no`".to_string(),
            }),
        },
    )])
}
```

### Relation filters

A relation filter matches models that have a related row matching the value. `relation_exact` matches a related column exactly, and `relation_partial` matches a substring:

```rust
use rupirate::query_builder::{AllowedFilter, QueryBuilder};

fn author_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_filters([
        AllowedFilter::relation_exact("author_name", Post::author, User::name),
        AllowedFilter::relation_partial("comment_contains", Post::comments, Comment::body),
    ])
}
```

`filter[author_name]=Ada` returns Ada's posts. `filter[comment_contains]=great` returns posts with a comment containing "great". Values parse as the related column's type, and comma-separated values match any of them, the same as exact filters.

### Default and ignored values

A filter can carry a default, applied when the client does not send the filter, and ignored values, which make the filter a no-op when sent:

```rust
use rupirate::query_builder::{AllowedFilter, QueryBuilder};

fn defaulted_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_filters([
        AllowedFilter::exact("status", Post::status).default("published"),
        AllowedFilter::exact("author_id", Post::author_id).ignore("all"),
    ])
}
```

With no `filter[status]`, only published posts return. `filter[status]=draft` overrides the default. `filter[author_id]=all` adds no author condition, which is how a client says "any author" without omitting the parameter. Call `ignore` more than once to ignore several values. A default value is validated like a sent value, so a default that does not parse as the column type refuses the request.

### Filter value types

Exact, operator, and relation filters parse values as the column's type through the `FilterValueType` trait. Implemented types:

| Column type | Accepted values |
|---|---|
| `String` | Anything. |
| `i64`, `i32`, `i16`, `u64`, `u32`, `u16` | An integer. |
| `f64`, `f32` | A finite number. |
| `bool` | `true`, `false`, `1`, or `0`, case-insensitively. |
| `laravel::time::civil::Date` | A date, such as `2026-01-01`. |
| `laravel::time::civil::Time` | A time, such as `12:30:00`. |
| `laravel::time::civil::DateTime` | A date and time, such as `2026-01-01T12:30:00`. |
| `laravel::time::Timestamp` | A timestamp, such as `2026-01-01T12:30:00Z`. |

A value that does not parse is a `400` naming the filter, the refused value (truncated for display), and what was expected. For a column of another type, use a callback filter and parse the value yourself.

## Sorts

Sorts live in `src/sort.rs`. Clients send `sort=title` for ascending, `sort=-title` for descending, and comma-separate several sorts: `sort=-votes,title` orders by votes descending, then title ascending. Sending the same sort twice is a malformed query.

### Field sorts

A field sort orders by a model column:

```rust
use rupirate::query_builder::{AllowedSort, QueryBuilder};

fn sorted_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_sorts([
        AllowedSort::field("title", Post::title),
        AllowedSort::field("votes", Post::votes),
        AllowedSort::field("created_at", Post::created_at),
    ])
}
```

The public name and the column can differ. `AllowedSort::field("newest", Post::created_at)` lets clients send `sort=-newest`. An unlisted sort name can never become an identifier in SQL, because the column comes from your typed model column.

### Relation count sorts

A relation count sort orders by how many related rows each model has, and loads that count:

```rust
use rupirate::query_builder::{AllowedSort, QueryBuilder};

fn commented_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model()
        .allowed_sorts([AllowedSort::relation_count("comments_count", Post::comments)])
}
```

`sort=-comments_count` puts the most-commented post first. The count is available on the relation afterwards, the same as after `with_count`.

### Callback sorts

A callback sort receives the query and the requested direction:

```rust
use laravel::db::col;
use rupirate::query_builder::{AllowedSort, QueryBuilder, SortDirection};

fn popularity_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_sorts([AllowedSort::callback(
        "popularity",
        |query, direction| match direction {
            SortDirection::Ascending => query.order_by(col("votes").asc()),
            SortDirection::Descending => query.order_by(col("votes").desc()),
        },
    )])
}
```

### Default sort

`default_sort` applies when the client sends no `sort`, in the same syntax. The sort must also be allowed:

```rust
use rupirate::query_builder::{AllowedSort, QueryBuilder};

fn defaulted_sort_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model()
        .allowed_sorts([
            AllowedSort::field("votes", Post::votes),
            AllowedSort::field("created_at", Post::created_at),
        ])
        .default_sort("-created_at")
        .tiebreak_by_key()
}
```

`default_sorts` takes several, applied in order. Without a default, an unsorted request stays unordered, which makes pagination unstable. Set one. `tiebreak_by_key()` appends the model key as the final ordering whenever a sort applies, so equal rows page in a stable sequence. It is recommended with pagination.

A default sort that is not in the allowed list is an invalid definition. It fails validation with a `500`, because the endpoint's own allow-list is inconsistent.

## Includes

Includes live in `src/include.rs`. Clients send `include=author,comments` to eager-load relations. Duplicate include paths are deduplicated.

### Relation includes

A relation include loads the relation into every returned model, with one query per relation level, through the framework's eager loading:

```rust
use rupirate::query_builder::{AllowedInclude, QueryBuilder};

fn included_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_includes([
        AllowedInclude::relation("author", Post::author),
        AllowedInclude::relation("comments", Post::comments),
    ])
}
```

`include=author` loads each post's author. Without the include, the relation is not loaded.

### Count and exists includes

`count` counts a relation without loading it, and `exists` checks whether it has any rows:

```rust
use rupirate::query_builder::{AllowedInclude, QueryBuilder};

fn counted_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_includes([
        AllowedInclude::count("comments_count", Post::comments),
        AllowedInclude::exists("comments_exists", Post::comments),
    ])
}
```

After `include=comments_count`, the count is available on the comments relation. The name is yours to choose. There is no suffix convention to learn.

### Nested includes

`nested` declares the includes allowed under a relation:

```rust
use rupirate::query_builder::{AllowedInclude, QueryBuilder};

fn nested_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_includes([AllowedInclude::nested(
        "author",
        Post::author,
        [AllowedInclude::relation("posts", User::posts)],
    )])
}
```

`include=author` loads the author. `include=author.posts` also loads each author's posts. Paths are allow-listed level by level. A path deeper than the declared tree, such as `author.posts.comments`, is a `400` naming what is allowed at that level. A client can therefore never eager-load a relation the endpoint did not offer, however deep it asks. An empty path segment, such as `author..posts`, is refused in strict mode.

An include name cannot contain a dot, because a dot separates nested path segments. A name with one is an invalid definition.

### Callback includes

A callback include adds its own eager loads, for a relation loaded with clauses:

```rust
use laravel::model::Relation;
use rupirate::query_builder::{AllowedInclude, QueryBuilder};

fn callback_include_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_includes([AllowedInclude::callback(
        "recent_comments",
        |query| {
            query.with(Post::comments.query(|comments| {
                comments.order_by(Comment::created_at.desc())
            }))
        },
    )])
}
```

`include=recent_comments` loads each post's comments, newest first. The callback receives the query and returns it with its eager loads added. A callback include is a leaf: `include=recent_comments.anything` is refused.

## Sparse Fields

Sparse fields live in `src/field.rs`. Clients send `fields[posts]=id,title` to ask for a subset of fields, and `fields[author]=name` for a related table's fields. `fields=id,title` without a table addresses the model's own table.

```rust
use rupirate::query_builder::{AllowedField, QueryBuilder};

fn fielded_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_fields([
        AllowedField::field(Post::id),
        AllowedField::field(Post::title),
        AllowedField::alias("headline", Post::title),
        AllowedField::field(Post::votes),
        AllowedField::relation_field("author", "name"),
    ])
}
```

`AllowedField::field` allows a column under its own name. `alias` allows it under a public name, so renaming a column does not change your API: `fields[posts]=headline` resolves to the `title` column. `relation_field` allows a field of a related table, addressed as `fields[author]=name`.

**Note:** A model query in Laravel Rust always reads every column, because a model needs them all to hydrate. Sparse fields therefore do not narrow the `SELECT`. They are validated against the allow-list, and the resolved list is handed back so your serializer shapes the response with exactly the fields the client asked for. An unlisted field or table is a `400`, never a selected identifier.

Read the resolved fields back from the parsed parameters, then apply the same parameters to the query:

```rust
use laravel::model::Model;
use rupirate::query_builder::QueryBuilder;

async fn shaped(
    builder: &QueryBuilder<Post>,
    query_string: &str,
) -> laravel::Result<Vec<Post>> {
    let params = builder.parse(query_string)?;
    let fields = builder.requested_fields(&params)?;
    let author_fields = builder.requested_fields_for(&params, "author")?;
    println!("post fields: {fields:?}, author fields: {author_fields:?}");
    let posts = builder.apply_params(Post::query(), &params)?.get().await?;
    Ok(posts)
}
```

`requested_fields` returns the model's columns with aliases resolved and the key first, deduplicated. It returns `None` when the client sent no fieldset for the model, meaning every field. `requested_fields_for` does the same for a related table. A repeated fieldset for one table replaces the earlier one.

Your serializer uses the list to emit only the requested fields. The query still reads every column. That is the honest trade: response shaping without breaking model hydration.

## Appends

Appends live in `src/append.rs`. Clients send `append=excerpt,reading_time` for computed attributes your serializer adds:

```rust
use rupirate::query_builder::{AllowedAppend, QueryBuilder};

fn appended_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().allowed_appends([
        AllowedAppend::new("excerpt"),
        AllowedAppend::new("reading_time"),
    ])
}
```

A model has no accessor registry for this package to toggle, so appends work like sparse fields. They are validated against the allow-list, and the resolved list is handed back for your serializer to compute. An unlisted append is a `400`. A client never gets to name a method and have it invoked.

```rust
use rupirate::query_builder::QueryBuilder;

fn appends_for(
    builder: &QueryBuilder<Post>,
    query_string: &str,
) -> Result<Vec<String>, rupirate::query_builder::QueryBuilderError> {
    let params = builder.parse(query_string)?;
    builder.requested_appends(&params)
}
```

`requested_appends` returns the appends in request order with duplicates removed. Compute exactly these in your serializer, and no expensive ones the client did not ask for. The whole parameter set is validated, not only the appends, so a bad filter refuses the request even when you only asked about appends.

## Applying Parameters

`QueryBuilder` lives in `src/query_builder.rs`. Four ways to apply a query string:

| Method | What it does |
|---|---|
| `apply(query_string)` | Validate and apply to a fresh query for the model. Returns the framework builder. |
| `apply_to(query, query_string)` | Validate and apply on top of a query you already built, keeping its clauses. This is how an endpoint scopes every request. |
| `parse(query_string)` then `apply_params(query, &params)` | Parse once, read fields and appends from the parameters, then apply them. |
| `get(query_string)` | Apply and fetch every matching model. |
| `paginate(query_string, per_page)` | Apply and hand the query to the framework paginator. Await the returned paginator for the result. |

Validation of the whole parameter set happens before any clause is applied, so refusal is atomic. One invalid parameter refuses the request whole. The valid half never runs on its own, and no callback runs for a refused request.

The `page` parameter belongs to the paginator, which reads it from the request itself. This package ignores it, along with every other parameter it does not own, such as `per_page` and your own parameters.

Call `validate()` in a test to catch a bad allow-list at build time instead of on the first request: a duplicated name, a default sort that is not allowed, a field allowed twice for one table, a parameter name used for two kinds, or a public name containing parameter syntax. `apply` runs the same check first either way.

```rust
use rupirate::query_builder::QueryBuilder;

fn check_definition(builder: &QueryBuilder<Post>) {
    builder.validate().expect("valid query builder definition");
}
```

Public names must be non-empty, must not start with `-`, and must not contain whitespace or the parameter syntax characters `[`, `]`, `,`, `=`, and `&`.

## Errors

`src/error.rs` holds `QueryBuilderError`, the typed error invalid parameters produce. Refusals carry a `400` status when the error reaches a handler with `?`, and the message names what is allowed instead. `InvalidDefinition` is the exception: it is a `500`, because the endpoint's own allow-list is inconsistent.

| Variant | When | Status |
|---|---|---|
| `InvalidFilter { filter, allowed }` | `filter[name]` named a filter that is not allowed. | 400 |
| `InvalidSort { sort, allowed }` | `sort` named a sort that is not allowed. | 400 |
| `InvalidInclude { include, allowed }` | `include` named an include that is not allowed, or a nested path under an include with no such child. | 400 |
| `InvalidField { field, allowed }` | `fields[table]` named a field, or a table, that is not allowed. | 400 |
| `InvalidAppend { append, allowed }` | `append` named a computed attribute that is not allowed. | 400 |
| `InvalidFilterValue { filter, value, expected }` | A filter value could not be read as the column's type. | 400 |
| `InvalidOperator { filter, operator, allowed }` | A dynamic operator filter was given an operator outside its allowed set, or none where one is required. | 400 |
| `TooManyValues { filter, count, max }` | One filter carried more comma-separated values than the limit. | 400 |
| `TooManyParameters { parameter, count, max }` | The parameter set carried more of one kind than the limit. | 400 |
| `MalformedQuery { reason }` | The query string itself could not be parsed: bad percent encoding, a `filter` without a bracketed name, a repeated `sort`, and so on. | 400 |
| `InvalidDefinition(String)` | The endpoint's allow-list is inconsistent. A programming error. | 500 |

Messages read like the refusal they are: ``filter `password` is not allowed; allowed filters: title, status, author_id``. Client-supplied values in messages are truncated, so a megabyte-long value does not become a megabyte-long response.

Match on the error when you want a response shape of your own:

```rust
use rupirate::query_builder::{QueryBuilder, QueryBuilderError};

fn apply_or_explain(builder: &QueryBuilder<Post>, query_string: &str) -> String {
    match builder.apply(query_string) {
        Ok(_) => "ok".to_string(),
        Err(QueryBuilderError::InvalidFilter { filter, allowed }) => {
            format!("filter {filter} is not allowed; try one of {}", allowed.join(", "))
        }
        Err(error) => error.to_string(),
    }
}
```

## Limits

Every limit exists so a client cannot turn one request into an unbounded query: a huge `IN` list, a hundred eager loads, a query string that takes longer to parse than to answer. Defaults:

| Limit | Default | Bounds |
|---|---|---|
| `max_filter_values` | 100 | Values one filter may carry, and so the generated `IN` list. |
| `max_filters` | 50 | Filters one request may carry. |
| `max_sorts` | 10 | Sorts one request may carry. |
| `max_includes` | 20 | Include paths one request may carry, and so eager loading. |
| `max_appends` | 20 | Appends one request may carry. |
| `max_fields` | 100 | Sparse fields across every fieldset. |
| `max_parameters` | 100 | `key=value` pairs in the whole query string. |
| `max_query_length` | 16384 | Query-string length in bytes. |

Replace the limits per endpoint with `limits(...)`. The first six are also configuration settings, covered below. The pair and length limits are builder-only:

```rust
use rupirate::query_builder::{Limits, QueryBuilder};

fn limited_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().limits(Limits {
        max_filter_values: 25,
        max_includes: 5,
        ..Limits::default()
    })
}
```

Limits are refused in strict and non-strict mode alike. A request past a limit is a `400` naming the parameter kind, the count sent, and the limit.

## Strict Mode

Strict validation is the default. An unlisted filter, sort, include, field, or append is a `400`.

`ignore_invalid()` ignores unlisted parameters instead. It is the same as `strict(false)`, named for the call site:

```rust
use rupirate::query_builder::{AllowedFilter, QueryBuilder};

fn lenient_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model()
        .allowed_filters([AllowedFilter::exact("status", Post::status)])
        .ignore_invalid()
}
```

**Warning:** Ignoring is never the default for a reason. A typo'd parameter silently returning unfiltered results is how data leaks. Turn strict mode off only where clients are known to send parameters your endpoint does not own.

Malformed values for allowed filters, invalid operators, and every limit are still refused in non-strict mode. Only unlisted names are ignored.

## Renaming Parameters

Rename the five query parameters when `filter` or `sort` already means something else in your API. Per endpoint:

```rust
use rupirate::query_builder::{ParameterNames, QueryBuilder};

fn renamed_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model().parameter_names(ParameterNames {
        filter: "where".to_string(),
        sort: "order".to_string(),
        ..ParameterNames::default()
    })
}
```

Clients then send `where[status]=published&order=-votes`. The old names are ignored as parameters the package does not own. Each name must be used for one parameter kind only. A name shared by two kinds is an invalid definition. `builder.names()` returns the names a builder reads.

To rename for the whole application, set the configuration variables below and build endpoints through the injected `QueryBuilders` factory.

## Configuration

Configuration lives in `src/config.rs`. These settings build the injected `QueryBuilders` factory. A `QueryBuilder` built directly with `QueryBuilder::for_model()` uses the same defaults compiled in, and every setting can be overridden per endpoint on the builder.

| Env var | Default | Effect |
|---|---|---|
| `QUERY_BUILDER_FILTER_PARAMETER` | `filter` | The query parameter that carries filters. |
| `QUERY_BUILDER_SORT_PARAMETER` | `sort` | The query parameter that carries sorts. |
| `QUERY_BUILDER_INCLUDE_PARAMETER` | `include` | The query parameter that carries includes. |
| `QUERY_BUILDER_FIELDS_PARAMETER` | `fields` | The query parameter that carries sparse fields. |
| `QUERY_BUILDER_APPEND_PARAMETER` | `append` | The query parameter that carries appends. |
| `QUERY_BUILDER_STRICT` | `true` | Whether unlisted parameters are errors. When `false`, they are ignored. |
| `QUERY_BUILDER_MAX_FILTER_VALUES` | `100` | The most values one filter may carry. |
| `QUERY_BUILDER_MAX_FILTERS` | `50` | The most filters one request may carry. |
| `QUERY_BUILDER_MAX_SORTS` | `10` | The most sorts one request may carry. |
| `QUERY_BUILDER_MAX_INCLUDES` | `20` | The most include paths one request may carry. |
| `QUERY_BUILDER_MAX_APPENDS` | `20` | The most appends one request may carry. |
| `QUERY_BUILDER_MAX_FIELDS` | `100` | The most sparse fields one request may carry. |

Inject the factory and build per endpoint. Builders from the factory carry the configured names, strictness, and limits. The allow-list is still declared per endpoint:

```rust
use laravel::container::Inject;
use laravel::http::Request;
use rupirate::query_builder::{AllowedFilter, AllowedSort, QueryBuilders};

async fn index_from_factory(
    builders: Inject<QueryBuilders>,
    request: Request,
) -> laravel::Result<Vec<Post>> {
    let query_string = request.uri().query().unwrap_or("");
    let posts = builders
        .for_model::<Post>()
        .allowed_filters([AllowedFilter::partial("title", Post::title)])
        .allowed_sorts([AllowedSort::field("created_at", Post::created_at)])
        .default_sort("-created_at")
        .get(query_string)
        .await?;
    Ok(posts)
}
```

`QueryBuilders::from_config(&config)` builds a factory from a `QueryBuilderConfig` value, for tests and manual wiring. `builders.parameter_names()` and `builders.is_strict()` report the factory's settings.

## API Reference

### QueryBuilder

`QueryBuilder<M>` lives in `src/query_builder.rs`. `QueryBuilder::<M>::for_model()` builds one with the compiled-in defaults. `QueryBuilders::for_model::<M>()` builds one from the package configuration.

| Method | What it does |
|---|---|
| `allowed_filters([...])` | Allow filters. Calling again adds more. |
| `allowed_sorts([...])` | Allow sorts. Calling again adds more. |
| `allowed_includes([...])` | Allow includes. Calling again adds more. |
| `allowed_fields([...])` | Allow sparse fields. Calling again adds more. |
| `allowed_appends([...])` | Allow appends. Calling again adds more. |
| `default_sort("-created_at")` / `default_sorts([...])` | Sort applied when the client sends no `sort`. Must also be allowed. |
| `strict(bool)` / `ignore_invalid()` | Refuse or ignore unlisted parameters. Strict is the default. |
| `parameter_names(ParameterNames)` | Rename the five query parameters. |
| `limits(Limits)` | Replace the request limits. |
| `tiebreak_by_key()` | Append the model key as the final ordering whenever a sort applies. |
| `names()` | The parameter names this builder reads. |
| `validate()` | Check the allow-list itself. |
| `parse(query_string)` | Parse into `QueryParams` with this builder's names and limits. |
| `apply(query_string)` | Validate and apply to a fresh query. |
| `apply_to(query, query_string)` | Validate and apply on top of your query. |
| `apply_params(query, &params)` | Validate parsed parameters and apply them. |
| `requested_fields(&params)` | The model's requested columns, aliases resolved, key first, or `None`. |
| `requested_fields_for(&params, table)` | The requested fields for a related table, or `None`. |
| `requested_appends(&params)` | The requested appends, in request order, deduplicated. |
| `get(query_string)` | Apply and fetch every matching model. |
| `paginate(query_string, per_page)` | Apply and paginate with the framework paginator. |

`QueryParams` is the parsed parameter set before any allow-list is applied: `filters()`, `sort()`, `include()`, `fields()`, `append()`, and `is_empty()`. Parse one directly with `QueryParams::parse(query, &names, &limits)`. A leading `?` on the query string is accepted.

### Allow-list types

| Type | Constructors |
|---|---|
| `AllowedFilter<M>` | `exact`, `exact_nullable`, `partial`, `partial_nullable`, `begins_with`, `ends_with`, `operator`, `dynamic_operator`, `callback`, `try_callback`, `relation_exact`, `relation_partial`. Then `default(value)` and `ignore(value)`. |
| `AllowedSort<M>` | `field`, `relation_count`, `callback`. |
| `AllowedInclude<M>` | `relation`, `nested`, `count`, `exists`, `callback`. |
| `AllowedField` | `field`, `alias`, `relation_field`. |
| `AllowedAppend` | `new`. |
| `Operator` | `Equal`, `NotEqual`, `LessThan`, `LessThanOrEqual`, `GreaterThan`, `GreaterThanOrEqual`, with `symbol()`. |
| `SortDirection` | `Ascending`, `Descending`. |
| `FilterValue` | `first()`, `values()`, `split()`. |

Every allow-list type reports its public `name()`. `AllowedInclude::child_names()` reports the nested names under an include, and `AllowedField` reports its `column()` and `table()`.

## Limitations

- Sparse fields do not narrow the `SELECT`, and appends do not toggle accessors. Both are validated and handed back for your serializer, for the hydration reasons given in their sections.
- Filter values parse for the column types listed under Filter value types. A column of another type needs a callback filter.
- Relation filters match through an existence check on the related table. There is no filter on an aggregate of a relation, such as posts with more than five comments. A callback filter with your own clause covers that case.
- Includes load whole relations. There is no way to constrain an included relation's columns through `fields`, for the same hydration reason as sparse fields.
- The package test suite runs on SQLite. The generated clauses go through the framework query builder, but Postgres and MySQL have not been run live.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-query-builder/LICENSE).
