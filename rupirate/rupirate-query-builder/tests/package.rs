use laravel::model::{create, model, BelongsTo, HasMany};
use laravel::Application;
use rupirate_query_builder::{
    AllowedAppend, AllowedField, AllowedFilter, AllowedInclude, AllowedSort, Operator,
    QueryBuilder, QueryBuilderError, QueryBuilderServiceProvider, QueryBuilders,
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
    #[has_many(foreign_key = "author_id")]
    pub posts: HasMany<Post>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

/// The running example: a blog post.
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

async fn create_tables() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS users (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS posts (id INTEGER PRIMARY KEY AUTOINCREMENT, author_id INTEGER NOT NULL, title TEXT NOT NULL, status TEXT NOT NULL, votes INTEGER NOT NULL, published INTEGER NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS comments (id INTEGER PRIMARY KEY AUTOINCREMENT, post_id INTEGER NOT NULL, body TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
}

struct Seed {
    taylor: User,
    ada: User,
    _hello: Post,
    _rust: Post,
    _draft: Post,
}

async fn seed() -> Seed {
    create_tables().await;
    let taylor = create!(User {
        name: "Taylor".to_string()
    })
    .await
    .unwrap();
    let ada = create!(User {
        name: "Ada".to_string()
    })
    .await
    .unwrap();
    let hello = create!(Post {
        author_id: taylor.id,
        title: "Hello World".to_string(),
        status: "published".to_string(),
        votes: 50,
        published: true
    })
    .await
    .unwrap();
    let rust = create!(Post {
        author_id: ada.id,
        title: "Rust Tips".to_string(),
        status: "published".to_string(),
        votes: 120,
        published: true
    })
    .await
    .unwrap();
    let draft = create!(Post {
        author_id: taylor.id,
        title: "Hello Draft".to_string(),
        status: "draft".to_string(),
        votes: 5,
        published: false
    })
    .await
    .unwrap();
    for body in ["First!", "Great post"] {
        create!(Comment {
            post_id: hello.id,
            body: body.to_string()
        })
        .await
        .unwrap();
    }
    create!(Comment {
        post_id: rust.id,
        body: "Nice".to_string()
    })
    .await
    .unwrap();
    Seed {
        taylor,
        ada,
        _hello: hello,
        _rust: rust,
        _draft: draft,
    }
}

fn posts_builder() -> QueryBuilder<Post> {
    QueryBuilder::<Post>::for_model()
        .allowed_filters([
            AllowedFilter::partial("title", Post::title),
            AllowedFilter::begins_with("title_prefix", Post::title),
            AllowedFilter::ends_with("title_suffix", Post::title),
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
}

async fn titles(query: &str) -> Vec<String> {
    posts_builder()
        .get(query)
        .await
        .unwrap()
        .into_iter()
        .map(|post| post.title)
        .collect()
}

#[laravel::test(app = create_app)]
async fn partial_and_exact_filters(app: Application) {
    let _ = app;
    let seed = seed().await;

    assert_eq!(
        titles("filter[title]=hello").await,
        vec!["Hello World", "Hello Draft"]
    );
    assert_eq!(
        titles("filter[title]=hello&filter[status]=published").await,
        vec!["Hello World"]
    );
    // Comma-separated exact values are an IN list.
    assert_eq!(
        titles("filter[status]=draft,published&sort=title").await,
        vec!["Hello Draft", "Hello World", "Rust Tips"]
    );
    assert_eq!(
        titles(&format!("filter[author_id]={}", seed.ada.id)).await,
        vec!["Rust Tips"]
    );
    assert_eq!(titles("filter[published]=true&sort=title").await.len(), 2);
    assert_eq!(titles("filter[published]=0").await, vec!["Hello Draft"]);
    // Empty alternatives must not widen a text match to all rows.
    assert_eq!(
        titles("filter[title]=hello,&sort=title").await,
        vec!["Hello Draft", "Hello World"]
    );
    assert_eq!(
        titles("filter[title_prefix]=Hello,&sort=title").await,
        vec!["Hello Draft", "Hello World"]
    );
    assert_eq!(
        titles("filter[title_suffix]=,World").await,
        vec!["Hello World"]
    );
    assert!(posts_builder().get("filter[title]=").await.is_err());
    assert!(posts_builder().get("filter[title_prefix]=,").await.is_err());
    let _ = seed.taylor;
}

#[laravel::test(app = create_app)]
async fn dynamic_operator_filter(app: Application) {
    let _ = app;
    seed().await;

    assert_eq!(
        titles("filter[votes]=>=50").await,
        vec!["Rust Tips", "Hello World"]
    );
    assert_eq!(
        titles("filter[votes]=<=50&sort=votes").await,
        vec!["Hello Draft", "Hello World"]
    );
    // A range in one filter.
    assert_eq!(
        titles("filter[votes]=>=10,<=100").await,
        vec!["Hello World"]
    );
    // No prefix means equality when Equal is allowed.
    assert_eq!(titles("filter[votes]=120").await, vec!["Rust Tips"]);
}

#[laravel::test(app = create_app)]
async fn relation_filter(app: Application) {
    let _ = app;
    seed().await;

    assert_eq!(
        titles("filter[author_name]=Taylor&sort=title").await,
        vec!["Hello Draft", "Hello World"]
    );
    assert_eq!(titles("filter[author_name]=Nobody").await.len(), 0);
}

#[laravel::test(app = create_app)]
async fn sorts_and_default_sort(app: Application) {
    let _ = app;
    seed().await;

    // No sort sent: the default (-votes) applies.
    assert_eq!(
        titles("").await,
        vec!["Rust Tips", "Hello World", "Hello Draft"]
    );
    assert_eq!(
        titles("sort=title").await,
        vec!["Hello Draft", "Hello World", "Rust Tips"]
    );
    assert_eq!(
        titles("sort=-title").await,
        vec!["Rust Tips", "Hello World", "Hello Draft"]
    );
    assert_eq!(
        titles("sort=comments_count,title").await,
        vec!["Hello Draft", "Rust Tips", "Hello World"]
    );
    assert_eq!(titles("sort=-comments_count").await[0], "Hello World");
}

#[laravel::test(app = create_app)]
async fn includes_load_relations_counts_and_nested(app: Application) {
    let _ = app;
    let seed = seed().await;

    let posts = posts_builder()
        .get("include=author,comments&sort=title")
        .await
        .unwrap();
    assert_eq!(posts[1].author.name, "Taylor");
    assert_eq!(posts[1].comments.iter().count(), 2);

    let posts = posts_builder()
        .get("include=comments_count,comments_exists&sort=title")
        .await
        .unwrap();
    assert_eq!(posts[0].comments.count(), 0);
    assert!(!posts[0].comments.exists());
    assert_eq!(posts[1].comments.count(), 2);
    assert!(posts[1].comments.exists());

    // Nested: author with each author's posts.
    let posts = posts_builder()
        .get(&format!(
            "include=author.posts&filter[author_id]={}",
            seed.taylor.id
        ))
        .await
        .unwrap();
    assert_eq!(posts[0].author.posts.iter().count(), 2);

    // Parent and nested path together still load the nested level.
    let posts = posts_builder()
        .get(&format!(
            "include=author,author.posts&filter[author_id]={}",
            seed.taylor.id
        ))
        .await
        .unwrap();
    assert_eq!(posts[0].author.name, "Taylor");
    assert_eq!(posts[0].author.posts.iter().count(), 2);
}

#[laravel::test(app = create_app)]
async fn apply_to_keeps_existing_clauses(app: Application) {
    let _ = app;
    seed().await;

    let posts = posts_builder()
        .apply_to(
            Post::query().filter(Post::published.eq(true)),
            "filter[title]=hello",
        )
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].title, "Hello World");
}

#[laravel::test(app = create_app)]
async fn sparse_fields_validate_and_report(app: Application) {
    let _ = app;
    seed().await;

    let builder = posts_builder();
    let params = builder
        .parse("fields[posts]=headline,votes&fields[author]=name")
        .unwrap();
    assert_eq!(
        builder.requested_fields(&params).unwrap(),
        Some(vec![
            "id".to_string(),
            "title".to_string(),
            "votes".to_string()
        ])
    );
    assert_eq!(
        builder.requested_fields_for(&params, "author").unwrap(),
        Some(vec!["name".to_string()])
    );
    // No fieldset: None, meaning every field.
    let params = builder.parse("").unwrap();
    assert_eq!(builder.requested_fields(&params).unwrap(), None);
    // The query still runs and hydrates whole models.
    assert_eq!(titles("fields[posts]=id,title").await.len(), 3);
}

#[laravel::test(app = create_app)]
async fn callback_filter_and_sort(app: Application) {
    let _ = app;
    seed().await;

    let builder = QueryBuilder::<Post>::for_model()
        .allowed_filters([AllowedFilter::callback("popular", |query, value| {
            if value.first() == "yes" {
                query.filter(Post::votes.ge(50))
            } else {
                query
            }
        })])
        .allowed_sorts([AllowedSort::callback(
            "popularity",
            |query, direction| match direction {
                rupirate_query_builder::SortDirection::Ascending => {
                    query.order_by(laravel::db::col("votes").asc())
                }
                rupirate_query_builder::SortDirection::Descending => {
                    query.order_by(laravel::db::col("votes").desc())
                }
            },
        )]);

    let posts = builder
        .get("filter[popular]=yes&sort=-popularity")
        .await
        .unwrap();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0].title, "Rust Tips");
}

#[laravel::test(app = create_app)]
async fn default_and_ignored_filter_values(app: Application) {
    let _ = app;
    seed().await;

    let builder = QueryBuilder::<Post>::for_model().allowed_filters([AllowedFilter::exact(
        "status",
        Post::status,
    )
    .default("published")
    .ignore("all")]);

    // Absent: the default applies.
    assert_eq!(builder.get("").await.unwrap().len(), 2);
    // Sent: replaces the default.
    assert_eq!(builder.get("filter[status]=draft").await.unwrap().len(), 1);
    // The ignore value: no filtering.
    assert_eq!(builder.get("filter[status]=all").await.unwrap().len(), 3);
}

#[laravel::test(app = create_app)]
async fn paginate_uses_the_framework_paginator(app: Application) {
    let _ = app;
    seed().await;

    let page = posts_builder()
        .paginate("sort=title", 2)
        .unwrap()
        .await
        .unwrap();
    assert_eq!(page.items().len(), 2);
    assert_eq!(page.last_page(), 2);
}

#[laravel::test(app = create_app)]
async fn factory_carries_config_defaults(app: Application) {
    create_tables().await;

    let factory = app.resolve::<QueryBuilders>().await;
    assert!(factory.is_strict());
    assert_eq!(factory.parameter_names().filter, "filter");
    let builder = factory
        .for_model::<Post>()
        .allowed_filters([AllowedFilter::partial("title", Post::title)]);
    assert!(builder.apply("filter[title]=hello").is_ok());
    assert!(matches!(
        builder.apply("filter[secret]=x"),
        Err(QueryBuilderError::InvalidFilter { .. })
    ));
}

#[laravel::test(app = create_app)]
async fn renamed_parameters(app: Application) {
    let _ = app;
    seed().await;

    let builder = QueryBuilder::<Post>::for_model()
        .parameter_names(rupirate_query_builder::ParameterNames {
            filter: "f".to_string(),
            sort: "s".to_string(),
            include: "with".to_string(),
            fields: "only".to_string(),
            append: "with_append".to_string(),
        })
        .allowed_filters([AllowedFilter::partial("title", Post::title)])
        .allowed_sorts([AllowedSort::field("title", Post::title)]);

    let posts = builder.get("f[title]=hello&s=-title").await.unwrap();
    assert_eq!(posts[0].title, "Hello World");
    // The old names are now just unrelated parameters.
    let posts = builder.get("filter[title]=hello").await.unwrap();
    assert_eq!(posts.len(), 3);
}

#[laravel::test(app = create_app)]
async fn ignore_invalid_skips_unlisted(app: Application) {
    let _ = app;
    seed().await;

    let builder = posts_builder().ignore_invalid();
    let posts = builder
        .get("filter[secret]=x&sort=secret&include=secret&filter[status]=draft")
        .await
        .unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].title, "Hello Draft");
}

#[laravel::test(app = create_app)]
async fn appends_validate_and_report(app: Application) {
    let _ = app;
    seed().await;
    let builder = posts_builder();

    let params = builder
        .parse("append=excerpt,reading_time,excerpt")
        .unwrap();
    assert_eq!(
        builder.requested_appends(&params).unwrap(),
        vec!["excerpt".to_string(), "reading_time".to_string()]
    );

    // No append parameter means no computed attributes.
    let params = builder.parse("").unwrap();
    assert!(builder.requested_appends(&params).unwrap().is_empty());

    // An unlisted append is refused, and the query still applies
    // the rest of a valid request alongside appends.
    let error = builder.apply("append=password_hash").unwrap_err();
    assert!(matches!(error, QueryBuilderError::InvalidAppend { .. }));
    assert_eq!(
        titles("append=excerpt&filter[status]=published").await,
        vec!["Rust Tips".to_string(), "Hello World".to_string()]
    );
}

#[laravel::test(app = create_app)]
async fn timestamp_operator_filter(app: Application) {
    let _ = app;
    seed().await;
    let builder = QueryBuilder::<Post>::for_model().allowed_filters([AllowedFilter::operator(
        "since",
        Post::created_at,
        Operator::GreaterThanOrEqual,
    )]);

    let all = builder
        .get("filter[since]=2000-01-01T00:00:00Z")
        .await
        .unwrap();
    assert_eq!(all.len(), 3);
    let none = builder
        .get("filter[since]=2999-01-01T00:00:00Z")
        .await
        .unwrap();
    assert!(none.is_empty());
    let error = builder.apply("filter[since]=yesterday").unwrap_err();
    assert!(matches!(
        error,
        QueryBuilderError::InvalidFilterValue { .. }
    ));
}
