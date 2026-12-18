use laravel::Application;
use rupirate_tags::{
    parse_tag_list, Subject, TagTypes, Taggable, TaggedQuery, Tags, TagsResult, TagsServiceProvider,
};

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(TagsServiceProvider);
        })
        .create()
}

fn post(id: i64) -> Subject {
    Subject::new("post", id).unwrap()
}

fn names(tags: Vec<rupirate_tags::Tag>) -> Vec<String> {
    tags.into_iter().map(|tag| tag.name).collect()
}

#[laravel::test(app = create_app)]
async fn attach_list_and_query(app: Application) {
    let _ = app;
    let tags = Tags::new();
    let subject = post(1);

    let attached = tags
        .attach(&subject, &["Rust", "Laravel Rust"], None)
        .await
        .unwrap();
    assert_eq!(names(attached), vec!["Rust", "Laravel Rust"]);

    // Re-attaching is a no-op and keeps position; new tags append.
    let attached = tags
        .attach(&subject, &["rust", "Databases"], None)
        .await
        .unwrap();
    assert_eq!(names(attached), vec!["Rust", "Laravel Rust", "Databases"]);
    assert!(tags.has(&subject, "RUST", None).await.unwrap());
    assert_eq!(tags.count_for(&subject, None).await.unwrap(), 3);

    tags.attach(&post(2), &["Rust"], None).await.unwrap();
    tags.attach(&post(3), &["PHP"], None).await.unwrap();

    let query = TaggedQuery::new("post").unwrap();
    assert_eq!(
        query.ids_with_any(&["rust", "php"], None).await.unwrap(),
        vec![1, 2, 3]
    );
    assert_eq!(
        query
            .ids_with_all(&["rust", "databases"], None)
            .await
            .unwrap(),
        vec![1]
    );
    assert_eq!(
        query
            .ids_with_all(&["rust", "missing"], None)
            .await
            .unwrap(),
        Vec::<i64>::new()
    );
    assert_eq!(query.ids_tagged(None).await.unwrap(), vec![1, 2, 3]);
    assert_eq!(query.count_with_any(&["rust"], None).await.unwrap(), 2);
}

#[laravel::test(app = create_app)]
async fn types_are_separate_namespaces(app: Application) {
    let _ = app;
    let tags = Tags::new();
    let subject = post(1);

    tags.attach(&subject, &["Rust"], Some("category"))
        .await
        .unwrap();
    tags.attach(&subject, &["Rust"], Some("skill"))
        .await
        .unwrap();
    tags.attach(&subject, &["Rust"], Some("")).await.unwrap();

    // One slug, three tags, one per namespace.
    assert_eq!(tags.all_tags_for(&subject).await.unwrap().len(), 3);
    assert_eq!(tags.count_for(&subject, Some("category")).await.unwrap(), 1);

    // Syncing one type leaves the others untouched.
    tags.sync(&subject, &["Go"], Some("skill")).await.unwrap();
    assert_eq!(
        names(tags.tags_for(&subject, Some("skill")).await.unwrap()),
        vec!["Go"]
    );
    assert_eq!(
        names(tags.tags_for(&subject, Some("category")).await.unwrap()),
        vec!["Rust"]
    );

    // Lookup is scoped to the type too.
    let query = TaggedQuery::new("post").unwrap();
    assert_eq!(
        query
            .ids_with_any(&["rust"], Some("category"))
            .await
            .unwrap(),
        vec![1]
    );
    assert_eq!(
        query.ids_with_any(&["rust"], Some("skill")).await.unwrap(),
        Vec::<i64>::new()
    );

    let types = TagTypes::new();
    let listed = types.list().await.unwrap();
    assert_eq!(listed.len(), 3);
    assert_eq!(types.count(Some("category")).await.unwrap(), 1);
}

#[laravel::test(app = create_app)]
async fn sync_detach_toggle_and_order(app: Application) {
    let _ = app;
    let tags = Tags::new();
    let subject = post(1);

    let synced = tags
        .sync(&subject, &["beta", "alpha", "gamma"], None)
        .await
        .unwrap();
    assert_eq!(names(synced), vec!["beta", "alpha", "gamma"]);

    // Sync renumbers positions in the order given.
    let synced = tags.sync(&subject, &["gamma", "beta"], None).await.unwrap();
    assert_eq!(names(synced), vec!["gamma", "beta"]);

    assert_eq!(
        tags.detach(&subject, &["beta", "missing"], None)
            .await
            .unwrap(),
        1
    );
    assert_eq!(tags.detach(&subject, &["beta"], None).await.unwrap(), 0);

    assert!(tags.toggle(&subject, "delta", None).await.unwrap());
    assert!(!tags.toggle(&subject, "delta", None).await.unwrap());
    assert_eq!(
        names(tags.tags_for(&subject, None).await.unwrap()),
        vec!["gamma"]
    );

    assert_eq!(tags.detach_all(&subject, None).await.unwrap(), 1);
    assert!(tags.tags_for(&subject, None).await.unwrap().is_empty());
}

#[laravel::test(app = create_app)]
async fn rename_order_delete_and_type_admin(app: Application) {
    let _ = app;
    let tags = Tags::new();
    let subject = post(1);
    tags.attach(&subject, &["rust", "go"], Some("skill"))
        .await
        .unwrap();

    let rust = tags.find("rust", Some("skill")).await.unwrap().unwrap();
    let renamed = tags.rename(rust.id, "Rust Lang").await.unwrap();
    assert_eq!(renamed.slug, "rust-lang");
    // The subject keeps the tag under its new identity.
    assert!(tags
        .has(&subject, "rust lang", Some("skill"))
        .await
        .unwrap());

    // Display order among the type.
    let go = tags.find("go", Some("skill")).await.unwrap().unwrap();
    tags.set_order(go.id, -1).await.unwrap();
    assert_eq!(
        names(tags.all(Some("skill"), 100, 0).await.unwrap()),
        vec!["go", "Rust Lang"]
    );

    // Renaming a namespace moves its tags and pivots.
    let types = TagTypes::new();
    assert_eq!(types.rename_type("skill", "expertise").await.unwrap(), 2);
    assert_eq!(
        tags.count_for(&subject, Some("expertise")).await.unwrap(),
        2
    );
    assert_eq!(tags.count_for(&subject, Some("skill")).await.unwrap(), 0);

    // Deleting a tag removes its pivots; deleting a type removes all.
    assert!(tags.delete(go.id).await.unwrap());
    assert!(!tags.delete(go.id).await.unwrap());
    assert_eq!(
        tags.count_for(&subject, Some("expertise")).await.unwrap(),
        1
    );
    assert_eq!(types.delete_type("expertise").await.unwrap(), 1);
    assert!(tags.all_tags_for(&subject).await.unwrap().is_empty());
}

struct Post {
    id: i64,
}

impl Taggable for Post {
    fn tag_subject(&self) -> TagsResult<Subject> {
        Subject::new("post", self.id)
    }
}

#[laravel::test(app = create_app)]
async fn taggable_trait_and_tag_list(app: Application) {
    let _ = app;
    let post = Post { id: 9 };
    post.attach_tags(&["rust"], None).await.unwrap();
    assert!(post.has_tag("Rust", None).await.unwrap());
    assert_eq!(names(post.tags(None).await.unwrap()), vec!["rust"]);
    post.sync_tags(&["go", "rust"], None).await.unwrap();
    assert_eq!(names(post.tags(None).await.unwrap()), vec!["go", "rust"]);
    assert_eq!(post.detach_tags(&["go"], None).await.unwrap(), 1);

    // A comma-separated field value parses into attachable names.
    let parsed = parse_tag_list("alpha, Beta,, alpha", 100, 100).unwrap();
    let subject = Subject::new("post", 10).unwrap();
    let parsed_refs: Vec<&str> = parsed.iter().map(String::as_str).collect();
    Tags::new()
        .attach(&subject, &parsed_refs, None)
        .await
        .unwrap();
    assert_eq!(Tags::new().count_for(&subject, None).await.unwrap(), 2);
}

#[laravel::test(app = create_app)]
async fn services_resolve_from_the_container(app: Application) {
    let tags = app.resolve::<Tags>().await;
    tags.attach(&post(1), &["rust"], None).await.unwrap();
    let types = app.resolve::<TagTypes>().await;
    assert_eq!(types.count(None).await.unwrap(), 1);
    let query = app
        .resolve::<TaggedQuery>()
        .await
        .for_subject_type("post")
        .unwrap();
    assert_eq!(query.ids_with_any(&["rust"], None).await.unwrap(), vec![1]);
}
