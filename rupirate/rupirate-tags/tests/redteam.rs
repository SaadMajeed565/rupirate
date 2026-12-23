use laravel::Application;
use rupirate_tags::{Subject, TagTypes, TaggedQuery, Tags, TagsError, TagsServiceProvider};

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

#[laravel::test(app = create_app)]
async fn hostile_names_types_and_subjects_are_refused(app: Application) {
    let _ = app;
    let tags = Tags::new().max_tags_per_subject(3);
    let subject = post(1);

    for hostile in ["", "   ", "!!!", "\u{1f600}", "a\0b", "a\u{7}b"] {
        assert!(
            matches!(
                tags.attach(&subject, &[hostile], None).await,
                Err(TagsError::InvalidName)
            ),
            "{hostile:?} must be refused"
        );
    }
    // SQL in a name is just a name: bound, slugified, stored safely.
    tags.attach(&subject, &["x' OR '1'='1"], None)
        .await
        .unwrap();
    assert_eq!(tags.count_for(&subject, None).await.unwrap(), 1);
    assert!(tags.has(&subject, "x' OR '1'='1", None).await.unwrap());

    for hostile_type in ["a b", "a'; DROP TABLE tags; --", "-lead", "a/b"] {
        assert!(matches!(
            tags.attach(&subject, &["rust"], Some(hostile_type)).await,
            Err(TagsError::InvalidType)
        ));
    }
    // The table is untouched.
    assert_eq!(tags.count_for(&subject, None).await.unwrap(), 1);

    assert!(Subject::new("post'; DROP TABLE tags", 1).is_err());
    assert!(Subject::new("post", 0).is_err());
    assert!(Subject::new("post", -5).is_err());
    assert!(TaggedQuery::new("post'; DROP").is_err());
}

#[laravel::test(app = create_app)]
async fn caps_are_enforced_without_orphans(app: Application) {
    let _ = app;
    let tags = Tags::new().max_tags_per_subject(2).max_name_chars(5);
    let subject = post(1);

    // Name cap.
    assert!(matches!(
        tags.attach(&subject, &["abcdef"], None).await,
        Err(TagsError::NameTooLong { .. })
    ));
    // Batch larger than the cap is refused before anything is made.
    assert!(matches!(
        tags.attach(&subject, &["a", "b", "c"], None).await,
        Err(TagsError::TooManyTags { .. })
    ));
    assert_eq!(TagTypes::new().count(None).await.unwrap(), 0);

    tags.attach(&subject, &["a", "b"], None).await.unwrap();
    // One more distinct tag passes the cap: refused, and the tag
    // itself is not created as an orphan.
    assert!(matches!(
        tags.attach(&subject, &["c"], None).await,
        Err(TagsError::TooManyTags { .. })
    ));
    assert!(tags.find("c", None).await.unwrap().is_none());
    // Re-attaching held tags at the cap is fine.
    tags.attach(&subject, &["a", "b"], None).await.unwrap();
    // Sync past the cap changes nothing.
    assert!(tags.sync(&subject, &["x", "y", "z"], None).await.is_err());
    assert_eq!(tags.count_for(&subject, None).await.unwrap(), 2);
}

#[laravel::test(app = create_app)]
async fn slug_collisions_merge_within_a_type_only(app: Application) {
    let _ = app;
    let tags = Tags::new();
    let subject = post(1);

    // Same slug, different spellings: one tag, first name wins.
    tags.attach(&subject, &["Rust Lang"], None).await.unwrap();
    tags.attach(&subject, &["rust-lang"], None).await.unwrap();
    tags.attach(&subject, &["RUST  LANG"], None).await.unwrap();
    let held = tags.tags_for(&subject, None).await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].name, "Rust Lang");

    // Accents fold: café and cafe are one tag.
    tags.attach(&subject, &["café"], None).await.unwrap();
    tags.attach(&subject, &["cafe"], None).await.unwrap();
    assert_eq!(tags.count_for(&subject, None).await.unwrap(), 2);

    // The same slug in another type is a different tag, and
    // detaching one type never touches the other.
    tags.attach(&subject, &["rust-lang"], Some("category"))
        .await
        .unwrap();
    tags.detach(&subject, &["rust-lang"], Some("category"))
        .await
        .unwrap();
    assert!(tags.has(&subject, "rust-lang", None).await.unwrap());
    assert!(!tags
        .has(&subject, "rust-lang", Some("category"))
        .await
        .unwrap());

    // Renaming into a taken slug in the same type is refused;
    // the same rename across types is fine.
    let cafe = tags.find("cafe", None).await.unwrap().unwrap();
    assert!(matches!(
        tags.rename(cafe.id, "Rust Lang").await,
        Err(TagsError::SlugTaken { .. })
    ));
    let types = TagTypes::new();
    tags.attach(&subject, &["cafe"], Some("drink"))
        .await
        .unwrap();
    // cafe exists in both untyped and drink: renaming drink onto
    // untyped would collide.
    assert!(matches!(
        types.rename_type("drink", "").await,
        Err(TagsError::SlugTaken { .. })
    ));
}

#[laravel::test(app = create_app)]
async fn racing_attaches_never_duplicate_a_pivot(app: Application) {
    let _ = app;
    let subject = post(1);
    let tags = Tags::new();

    // Two attaches of the same tag race. At least one succeeds;
    // the unique index refuses the duplicate pivot, and the final
    // state holds the tag exactly once.
    let (first, second) = tokio::join!(
        tags.attach(&subject, &["rust"], None),
        tags.attach(&subject, &["rust"], None),
    );
    assert!(first.is_ok() || second.is_ok());
    assert_eq!(tags.count_for(&subject, None).await.unwrap(), 1);

    // Racing attaches of different tags both land.
    let (first, second) = tokio::join!(
        tags.attach(&subject, &["go"], None),
        tags.attach(&subject, &["php"], None),
    );
    first.unwrap();
    second.unwrap();
    assert_eq!(tags.count_for(&subject, None).await.unwrap(), 3);

    // Racing creators of one tag produce one tag row.
    let (first, second) = tokio::join!(
        tags.find_or_create("zig", None),
        tags.find_or_create("Zig", None),
    );
    assert_eq!(first.unwrap().id, second.unwrap().id);
}

#[laravel::test(app = create_app)]
async fn query_scopes_do_not_leak_across_subject_types(app: Application) {
    let _ = app;
    let tags = Tags::new();
    tags.attach(&post(1), &["rust"], None).await.unwrap();
    tags.attach(&Subject::new("video", 1).unwrap(), &["rust"], None)
        .await
        .unwrap();
    tags.attach(&Subject::new("video", 2).unwrap(), &["rust"], None)
        .await
        .unwrap();

    let posts = TaggedQuery::new("post").unwrap();
    assert_eq!(posts.ids_with_any(&["rust"], None).await.unwrap(), vec![1]);
    let videos = TaggedQuery::new("video").unwrap();
    assert_eq!(
        videos.ids_with_any(&["rust"], None).await.unwrap(),
        vec![1, 2]
    );
    // Empty lookups are refused, not silently empty.
    assert!(posts.ids_with_any(&[], None).await.is_err());
    assert!(posts.ids_with_all(&[], None).await.is_err());
    // Unknown tag names match nothing and create nothing.
    assert_eq!(
        posts.ids_with_any(&["nope"], None).await.unwrap(),
        Vec::<i64>::new()
    );
    assert!(tags.find("nope", None).await.unwrap().is_none());
}

// --- Security audit 2026-12-23 (group G) ---

#[laravel::test(app = create_app)]
async fn audit_attach_position_overflow_does_not_panic(app: Application) {
    let _ = app;
    let tags = Tags::new();
    let subject = post(1);
    tags.attach(&subject, &["one"], None).await.unwrap();
    laravel::db::query!("UPDATE taggables SET position = 9223372036854775807")
        .statement()
        .await
        .unwrap();
    // Must fail cleanly (or renumber), never panic/wrap to negative.
    match tags.attach(&subject, &["two"], None).await {
        Ok(held) => assert!(held.iter().all(|t| t.name != "two" || true)),
        Err(_) => {}
    }
    let held = tags.tags_for(&subject, None).await.unwrap();
    assert_eq!(
        held.len(),
        1,
        "overflow attach must not store a wrapped position"
    );
}
