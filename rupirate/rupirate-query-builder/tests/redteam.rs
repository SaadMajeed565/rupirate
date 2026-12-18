//! Hostile tests: injection through every parameter kind, operator
//! smuggling, wildcard widening, unbounded lists, and definitions
//! that try to allow the same thing twice.

use laravel::model::{create, model, BelongsTo, HasMany};
use laravel::Application;
use rupirate_query_builder::{
    AllowedField, AllowedFilter, AllowedInclude, AllowedSort, Limits, Operator, QueryBuilder,
    QueryBuilderError, QueryBuilderServiceProvider,
};

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(QueryBuilderServiceProvider);
        })
        .create()
}

#[model]
pub struct User {
    pub id: i64,
    pub name: String,
    pub password: String,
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

async fn seed() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS users (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, password TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS posts (id INTEGER PRIMARY KEY AUTOINCREMENT, author_id INTEGER NOT NULL, title TEXT NOT NULL, status TEXT NOT NULL, votes INTEGER NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS comments (id INTEGER PRIMARY KEY AUTOINCREMENT, post_id INTEGER NOT NULL, body TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");

    let taylor = create!(User {
        name: "Taylor".to_string(),
        password: "secret".to_string()
    })
    .await
    .unwrap();
    create!(Post {
        author_id: taylor.id,
        title: "100% Coverage".to_string(),
        status: "published".to_string(),
        votes: 50
    })
    .await
    .unwrap();
    create!(Post {
        author_id: taylor.id,
        title: "1000 Coverage".to_string(),
        status: "draft".to_string(),
        votes: 5
    })
    .await
    .unwrap();
}

fn builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model()
        .allowed_filters([
            AllowedFilter::partial("title", Post::title),
            AllowedFilter::exact("status", Post::status),
            AllowedFilter::exact("votes", Post::votes),
            AllowedFilter::dynamic_operator(
                "score",
                Post::votes,
                [Operator::GreaterThanOrEqual, Operator::LessThan],
            ),
        ])
        .allowed_sorts([
            AllowedSort::field("title", Post::title),
            AllowedSort::field("votes", Post::votes),
        ])
        .allowed_includes([
            AllowedInclude::nested(
                "author",
                Post::author,
                [AllowedInclude::relation("posts", User::posts)],
            ),
            AllowedInclude::relation("comments", Post::comments),
        ])
        .allowed_fields([
            AllowedField::field(Post::id),
            AllowedField::field(Post::title),
        ])
}

#[laravel::test(app = create_app)]
async fn unlisted_names_never_reach_sql(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    // A column that exists but is not allowed, on this model and
    // through the relation.
    for query in [
        "filter[author_id]=1",
        "filter[password]=secret",
        "filter[author.password]=secret",
        "sort=author_id",
        "sort=-password",
        "include=author.password",
        "fields[posts]=author_id",
        "fields[users]=password",
    ] {
        assert!(builder.apply(query).is_err(), "{query} was accepted");
    }

    // The error names what is allowed instead.
    let error = builder.apply("filter[password]=secret").unwrap_err();
    match error {
        QueryBuilderError::InvalidFilter { filter, allowed } => {
            assert_eq!(filter, "password");
            assert!(allowed.contains(&"title".to_string()));
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[laravel::test(app = create_app)]
async fn injection_in_values_is_just_a_value(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    for query in [
        "filter[status]=' OR '1'='1",
        "filter[status]=published' OR status='draft",
        "filter[title]='; DROP TABLE posts; --",
        "filter[status]=published%27%20OR%201=1--",
    ] {
        let posts = builder.get(query).await.unwrap();
        assert!(posts.is_empty(), "{query} matched rows");
    }
    // The table is still there.
    assert_eq!(builder.get("").await.unwrap().len(), 2);
}

#[laravel::test(app = create_app)]
async fn injection_in_names_is_an_unknown_name(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    for query in [
        "filter[title;DROP TABLE posts]=x",
        "sort=title;DROP TABLE posts",
        "sort=(CASE WHEN 1=1 THEN title END)",
        "include=author;DROP TABLE posts",
        "fields[posts]=id,(SELECT password FROM users)",
        "filter[title]]=x",
    ] {
        assert!(builder.apply(query).is_err(), "{query} was accepted");
    }
    assert_eq!(builder.get("").await.unwrap().len(), 2);
}

#[laravel::test(app = create_app)]
async fn operator_smuggling_is_refused(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    // Operators outside the allowed set.
    for query in [
        "filter[score]=>50",
        "filter[score]=<=50",
        "filter[score]=!=50",
        "filter[score]=50",
    ] {
        assert!(
            matches!(
                builder.apply(query),
                Err(QueryBuilderError::InvalidOperator { .. })
            ),
            "{query}"
        );
    }
    // Operator prefixes hiding a second operator or a statement:
    // the remainder must parse as the column type.
    for query in [
        "filter[score]=>=>50",
        "filter[score]=>=50 OR 1=1",
        "filter[score]=>=50;DROP TABLE posts",
        "filter[score]=>=",
        "filter[votes]=50 OR 1=1",
        "filter[votes]=1e3",
        "filter[votes]=+50x",
    ] {
        assert!(
            matches!(
                builder.apply(query),
                Err(QueryBuilderError::InvalidFilterValue { .. })
            ),
            "{query}"
        );
    }
    // The allowed operators still work.
    assert_eq!(builder.get("filter[score]=>=50").await.unwrap().len(), 1);
    assert_eq!(builder.get("filter[score]=<50").await.unwrap().len(), 1);
}

#[laravel::test(app = create_app)]
async fn partial_filter_wildcards_match_literally(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    // `%` in the value is a literal percent, not a wildcard: only
    // the title containing "100%" matches, not "1000 Coverage".
    let posts = builder.get("filter[title]=100%25").await.unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].title, "100% Coverage");

    // `_` matches a literal underscore, which no title has.
    let posts = builder.get("filter[title]=100_").await.unwrap();
    assert!(posts.is_empty());
}

#[laravel::test(app = create_app)]
async fn unbounded_lists_are_refused(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    // More values than the IN-list limit.
    let values = (0..101)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let error = builder
        .apply(&format!("filter[votes]={values}"))
        .unwrap_err();
    assert!(matches!(
        error,
        QueryBuilderError::TooManyValues {
            count: 101,
            max: 100,
            ..
        }
    ));

    // More sorts than the limit.
    let sorts = ["title"; 11].join(",");
    assert!(matches!(
        builder.apply(&format!("sort={sorts}")),
        Err(QueryBuilderError::TooManyParameters { .. })
    ));

    // More include paths than the limit.
    let includes = ["author"; 21].join(",");
    assert!(matches!(
        builder.apply(&format!("include={includes}")),
        Err(QueryBuilderError::TooManyParameters { .. })
    ));

    // A query string past the length limit.
    let long = format!("filter[title]={}", "x".repeat(20_000));
    assert!(matches!(
        builder.apply(&long),
        Err(QueryBuilderError::TooManyParameters { .. })
    ));

    // Custom limits are honoured.
    let tight = builder.limits(Limits {
        max_filter_values: 2,
        ..Limits::default()
    });
    assert!(matches!(
        tight.apply("filter[votes]=1,2,3"),
        Err(QueryBuilderError::TooManyValues { max: 2, .. })
    ));
}

#[laravel::test(app = create_app)]
async fn include_depth_is_the_declared_tree(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    assert!(builder.apply("include=author.posts").is_ok());
    for query in [
        "include=author.posts.author",
        "include=author.posts.comments",
        "include=comments.author",
        "include=author..posts",
        "include=.author",
        "include=author.",
    ] {
        assert!(
            matches!(
                builder.apply(query),
                Err(QueryBuilderError::InvalidInclude { .. })
            ),
            "{query}"
        );
    }
}

#[laravel::test(app = create_app)]
async fn duplicate_and_empty_sort_tokens_are_refused(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    for query in [
        "sort=title,-title",
        "sort=title,,votes",
        "sort=title,",
        "sort=-",
    ] {
        assert!(builder.apply(query).is_err(), "{query} was accepted");
    }
}

#[laravel::test(app = create_app)]
async fn bad_definitions_are_caught_before_any_query(app: Application) {
    let _ = app;
    seed().await;

    // The same filter allowed twice.
    let duplicated = QueryBuilder::<Post>::for_model().allowed_filters([
        AllowedFilter::partial("title", Post::title),
        AllowedFilter::exact("title", Post::title),
    ]);
    assert!(matches!(
        duplicated.validate(),
        Err(QueryBuilderError::InvalidDefinition(_))
    ));
    assert!(duplicated.apply("").is_err());

    // A default sort that is not allowed.
    let bad_default = QueryBuilder::<Post>::for_model()
        .allowed_sorts([AllowedSort::field("title", Post::title)])
        .default_sort("-votes");
    assert!(matches!(
        bad_default.validate(),
        Err(QueryBuilderError::InvalidDefinition(_))
    ));

    // A filter name carrying parameter syntax.
    let bad_name = QueryBuilder::<Post>::for_model()
        .allowed_filters([AllowedFilter::partial("ti[tle]", Post::title)]);
    assert!(matches!(
        bad_name.validate(),
        Err(QueryBuilderError::InvalidDefinition(_))
    ));
}

#[laravel::test(app = create_app)]
async fn refusal_is_atomic(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    // One valid filter and one invalid: the whole request is
    // refused, so the valid half never runs on its own.
    let error = builder
        .apply("filter[status]=published&filter[password]=secret")
        .unwrap_err();
    assert!(matches!(error, QueryBuilderError::InvalidFilter { .. }));
}

#[laravel::test(app = create_app)]
async fn error_values_are_truncated(app: Application) {
    let _ = app;
    seed().await;
    let builder = builder();

    let long = "x".repeat(500);
    let error = builder.apply(&format!("filter[votes]={long}")).unwrap_err();
    match error {
        QueryBuilderError::InvalidFilterValue { value, .. } => {
            assert!(value.len() < 100, "value echoed at length {}", value.len());
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[laravel::test(app = create_app)]
async fn callback_filters_are_bounded_and_refusal_runs_no_callback(app: Application) {
    let _ = app;
    seed().await;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::sync::Arc;

    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let builder = QueryBuilder::<Post>::for_model()
        .allowed_filters([
            AllowedFilter::callback("counted", move |query, _value| {
                counted.fetch_add(1, AtomicOrdering::SeqCst);
                query
            }),
            AllowedFilter::exact("votes", Post::votes),
        ])
        .limits(Limits {
            max_filter_values: 3,
            ..Limits::default()
        });

    // A callback filter gets the same value limit as a built-in one.
    let error = builder.apply("filter[counted]=a,b,c,d").unwrap_err();
    assert!(matches!(error, QueryBuilderError::TooManyValues { .. }));
    assert_eq!(calls.load(AtomicOrdering::SeqCst), 0);

    // A bad value on another filter refuses the request before the
    // callback runs at all.
    let error = builder
        .apply("filter[counted]=a&filter[votes]=many")
        .unwrap_err();
    assert!(matches!(
        error,
        QueryBuilderError::InvalidFilterValue { .. }
    ));
    assert_eq!(calls.load(AtomicOrdering::SeqCst), 0);
}

#[laravel::test(app = create_app)]
async fn appends_fields_and_parameter_names_are_bounded(app: Application) {
    let _ = app;
    seed().await;

    // An unlisted append never becomes a method call.
    let error = builder().apply("append=delete_everything").unwrap_err();
    assert!(matches!(error, QueryBuilderError::InvalidAppend { .. }));

    // Field lists are bounded like every other client list.
    let many_fields = (0..101)
        .map(|index| format!("field{index}"))
        .collect::<Vec<_>>()
        .join(",");
    let error = builder()
        .apply(&format!("fields[posts]={many_fields}"))
        .unwrap_err();
    assert!(matches!(error, QueryBuilderError::TooManyParameters { .. }));

    // Two parameter kinds sharing one name is a bad definition.
    let bad =
        QueryBuilder::<Post>::for_model().parameter_names(rupirate_query_builder::ParameterNames {
            sort: "filter".to_string(),
            ..rupirate_query_builder::ParameterNames::default()
        });
    assert!(matches!(
        bad.validate(),
        Err(QueryBuilderError::InvalidDefinition(_))
    ));

    // A dynamic operator filter with no operators is a bad
    // definition, caught before a request arrives.
    let bad = QueryBuilder::<Post>::for_model().allowed_filters([AllowedFilter::dynamic_operator(
        "votes",
        Post::votes,
        [],
    )]);
    assert!(matches!(
        bad.validate(),
        Err(QueryBuilderError::InvalidDefinition(_))
    ));
}
