//! Hostile tests: injection through source fields, unicode and empty
//! slugs, collision races, and configuration attacks.

use laravel::model::{create, model, Changes, Column, Draft, Hooks};
use laravel::Application;
use rupirate_sluggable::{
    ReservedWords, SlugOptions, Sluggable, SluggableServiceProvider, Slugifier, Slugs,
};

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SluggableServiceProvider);
        })
        .create()
}

#[model(hooks)]
pub struct Post {
    pub id: i64,
    pub title: String,
    pub slug: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sluggable for Post {
    type Destination = Column<Post, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Post::slug).generate_slugs_from(Post::title)
    }
}

impl Hooks for Post {
    async fn creating(post: &mut Draft<Self>) -> laravel::Result<()> {
        Post::slug_creating(post).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}

async fn create_posts_table(unique: bool) {
    laravel::db::query!(
        "CREATE TABLE IF NOT EXISTS posts (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, slug TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)"
    )
    .statement()
    .await
    .unwrap();
    if unique {
        laravel::db::query!("CREATE UNIQUE INDEX IF NOT EXISTS posts_slug_unique ON posts (slug)")
            .statement()
            .await
            .unwrap();
    }
}

#[test]
fn slugifier_neutralizes_injection_and_markup() {
    let slugifier = Slugifier::new();
    // SQL and HTML metacharacters never survive into a slug.
    assert_eq!(
        slugifier.slugify("'; DROP TABLE posts; --").unwrap(),
        "drop-table-posts"
    );
    assert_eq!(
        slugifier.slugify("<script>alert(1)</script>").unwrap(),
        "scriptalert1script"
    );
    assert_eq!(slugifier.slugify("../../etc/passwd").unwrap(), "etcpasswd");
    assert_eq!(slugifier.slugify("a/b?c=d&e=f#g").unwrap(), "abcdefg");
    assert_eq!(slugifier.slugify("user@host").unwrap(), "user-at-host");
    // Control characters and newlines are dropped, not kept.
    assert_eq!(slugifier.slugify("a\r\nb\tc\0d").unwrap(), "a-b-cd");
}

#[test]
fn slugifier_handles_unicode() {
    let slugifier = Slugifier::new();
    assert_eq!(slugifier.slugify("Café Über").unwrap(), "cafe-uber");
    assert_eq!(slugifier.slugify("naïve résumé").unwrap(), "naive-resume");
    // Emoji and symbols vanish; the words remain.
    assert_eq!(slugifier.slugify("Hello 🌍 World").unwrap(), "hello-world");
    // Right-to-left and CJK text transliterates or drops, never panics.
    let _ = slugifier.slugify("مرحبا بالعالم").unwrap();
    let _ = slugifier.slugify("你好世界").unwrap();
    // Combining marks do not split words.
    assert_eq!(slugifier.slugify("cafe\u{301}").unwrap(), "cafe");
    // Very long input is capped, not kept whole.
    let long = "word ".repeat(500);
    let slug = slugifier.slugify(&long).unwrap();
    assert!(slug.chars().count() <= 250);
    assert!(!slug.ends_with('-'));
}

#[test]
fn slugifier_without_transliteration_keeps_letters() {
    let slugifier = Slugifier::new().without_transliteration();
    assert_eq!(slugifier.slugify("Café Über").unwrap(), "café-über");
}

#[test]
fn slugifier_rejects_bad_separators() {
    for separator in ["/", " ", "", "--", "\\", "?", "#", "\n", "é"] {
        let slugifier = Slugifier::new().with_separator(separator);
        assert!(
            slugifier.slugify("hello world").is_err(),
            "separator {separator:?} must be rejected"
        );
    }
    for separator in ["-", "_", "."] {
        let slugifier = Slugifier::new().with_separator(separator);
        assert_eq!(
            slugifier.slugify("hello world").unwrap(),
            format!("hello{separator}world")
        );
    }
}

#[test]
fn slugifier_truncates_on_word_boundaries() {
    let slugifier = Slugifier::new().with_max_length(12);
    // A boundary near the end wins, so no word is sliced.
    assert_eq!(
        Slugifier::new()
            .with_max_length(17)
            .slugify("hello beautiful world")
            .unwrap(),
        "hello-beautiful"
    );
    // A boundary far from the end does not waste most of the cap.
    assert_eq!(
        slugifier.slugify("hello beautiful world").unwrap(),
        "hello-beauti"
    );
    // One very long word keeps its full allowance.
    assert_eq!(
        slugifier.slugify("supercalifragilistic").unwrap(),
        "supercalifra"
    );
    // Zero means the default cap, never an unlimited slug.
    let uncapped = Slugifier::new().with_max_length(0);
    assert!(uncapped.slugify(&"a ".repeat(300)).unwrap().len() <= 250);
}

#[laravel::test(app = create_app)]
async fn empty_and_symbol_titles_get_the_fallback(app: Application) {
    create_posts_table(true).await;
    let _ = app;

    let symbols = create!(Post {
        title: "!!! ???".to_string()
    })
    .await
    .unwrap();
    assert_eq!(symbols.slug, "post");

    let empty = create!(Post {
        title: "".to_string()
    })
    .await
    .unwrap();
    assert_eq!(empty.slug, "post-2");

    let emoji = create!(Post {
        title: "🌍🌍🌍".to_string()
    })
    .await
    .unwrap();
    assert_eq!(emoji.slug, "post-3");
}

#[laravel::test(app = create_app)]
async fn injection_title_cannot_touch_the_table(app: Application) {
    create_posts_table(true).await;
    let _ = app;

    let post = create!(Post {
        title: "x'; DROP TABLE posts; --".to_string()
    })
    .await
    .unwrap();
    assert_eq!(post.slug, "x-drop-table-posts");

    // The table is still there and still slug-generating.
    let next = create!(Post {
        title: "Still Alive".to_string()
    })
    .await
    .unwrap();
    assert_eq!(next.slug, "still-alive");
    assert!(Post::find_by_slug("x-drop-table-posts")
        .await
        .unwrap()
        .is_some());
}

#[laravel::test(app = create_app)]
async fn concurrent_creates_never_duplicate_with_a_unique_index(app: Application) {
    create_posts_table(true).await;
    let _ = app;

    // Eight racing creates with the same title. Uniqueness is
    // check-then-write, so racers may pick the same candidate; the
    // unique index is the backstop that turns a duplicate into an
    // error instead of a second row with the same slug.
    // Polled together on one task so the application context (a
    // task-local) is present in every create; the futures still
    // interleave at every await, which is where the race lives.
    macro_rules! race {
        () => {
            create!(Post {
                title: "Race Me".to_string()
            })
        };
    }
    let results = tokio::join!(
        race!(),
        race!(),
        race!(),
        race!(),
        race!(),
        race!(),
        race!(),
        race!()
    );
    let mut slugs = Vec::new();
    let mut errors = 0;
    for result in [
        results.0, results.1, results.2, results.3, results.4, results.5, results.6, results.7,
    ] {
        match result {
            Ok(post) => slugs.push(post.slug),
            Err(_) => errors += 1,
        }
    }
    let mut unique = slugs.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), slugs.len(), "duplicate slugs: {slugs:?}");
    assert!(!slugs.is_empty());
    assert_eq!(slugs.len() + errors, 8);
}

#[laravel::test(app = create_app)]
async fn unique_service_rejects_bad_columns_and_empty_base(app: Application) {
    create_posts_table(true).await;

    let slugs = app.resolve::<Slugs>().await;
    // A column the model does not have is refused before any query,
    // so it cannot be used to probe other columns or inject SQL.
    assert!(slugs
        .unique::<Post>("hello", "title; DROP TABLE posts", None)
        .await
        .is_err());
    assert!(slugs
        .unique::<Post>("hello", "password", None)
        .await
        .is_err());
    assert!(slugs.unique::<Post>("", "slug", None).await.is_err());

    // Reserved and taken candidates are suffixed.
    assert_eq!(
        slugs.unique::<Post>("admin", "slug", None).await.unwrap(),
        "admin-2"
    );
    let post = create!(Post {
        title: "Hello".to_string()
    })
    .await
    .unwrap();
    assert_eq!(
        slugs.unique::<Post>("hello", "slug", None).await.unwrap(),
        "hello-2"
    );
    // Excluding the owner frees its own slug.
    assert_eq!(
        slugs
            .unique::<Post>("hello", "slug", Some(&post.id))
            .await
            .unwrap(),
        "hello"
    );
}

#[test]
fn reserved_words_cannot_be_bypassed_by_case_or_punctuation() {
    // Reservation is checked on the finished slug, and slugifying
    // lowercases, so case and punctuation variants land on the
    // reserved word and are refused.
    let slugifier = Slugifier::new();
    let reserved = ReservedWords::defaults();
    for title in ["ADMIN", "Admin!", " admin ", "aDmIn"] {
        let slug = slugifier.slugify(title).unwrap();
        assert!(reserved.contains(&slug), "{title:?} -> {slug:?}");
    }
}

#[test]
fn options_without_a_source_fail_validation() {
    let options = SlugOptions::create(Post::slug);
    assert!(options.validate().is_err());
    let options = SlugOptions::create(Post::slug)
        .generate_slugs_from(Post::title)
        .using_separator("/");
    assert!(options.validate().is_err());
}

#[laravel::test(app = create_app)]
async fn explicit_reserved_slug_cannot_bypass_by_case(app: Application) {
    create_posts_table(true).await;
    let _ = app;
    // A slug set by hand is kept as typed, but reserved words are
    // refused case-insensitively: `ADMIN` collides with the /admin
    // route exactly like `admin` does.
    let post = create!(Post {
        title: "Panel".to_string(),
        slug: "ADMIN".to_string()
    })
    .await
    .unwrap();
    assert_eq!(post.slug, "ADMIN-2");
    assert!(ReservedWords::defaults().contains("Admin"));
    assert!(Slugs::default().is_reserved("LOGIN"));
}

#[model(hooks)]
pub struct Panel {
    pub id: i64,
    pub title: String,
    pub slug: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sluggable for Panel {
    type Destination = Column<Panel, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        // Reserve first, separator second: the reserved form must
        // still be the underscore form generation produces.
        SlugOptions::create(Panel::slug)
            .generate_slugs_from(Panel::title)
            .reserve(["Admin Panel"])
            .using_separator("_")
    }
}

impl Hooks for Panel {
    async fn creating(panel: &mut Draft<Self>) -> laravel::Result<()> {
        Panel::slug_creating(panel).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}

#[laravel::test(app = create_app)]
async fn reserve_before_separator_still_reserves_the_final_form(app: Application) {
    laravel::db::query!(
        "CREATE TABLE IF NOT EXISTS panels (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, slug TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)"
    )
    .statement()
    .await
    .unwrap();
    let _ = app;
    let panel = create!(Panel {
        title: "Admin Panel".to_string()
    })
    .await
    .unwrap();
    assert_eq!(panel.slug, "admin_panel_2");

    // The dotted defaults are slugified with the final separator
    // too: `robots.txt` must reserve `robotstxt` here (the form
    // generation produces with `_`), or a post titled
    // "Robots.txt" would take the route's slug.
    let robots = create!(Panel {
        title: "Robots.txt".to_string()
    })
    .await
    .unwrap();
    assert_eq!(robots.slug, "robotstxt_2");
}

#[test]
fn reserved_words_reserve_the_slugified_form() {
    // Reserving user-facing text reserves the slug it produces,
    // and allowing it back by the same text works.
    let reserved = ReservedWords::none().reserve(["Admin Panel", "!!!"]);
    assert!(reserved.contains("admin-panel"));
    assert_eq!(reserved.len(), 1);
    assert!(!reserved.allow("Admin Panel").contains("admin-panel"));
    // The service slugifies the defaults with its separator.
    let slugs = Slugs::new(
        Slugifier::new().with_separator("_"),
        ReservedWords::defaults(),
    );
    assert!(slugs.is_reserved("robotstxt"));
    assert!(Slugs::default().is_reserved("robotstxt"));
    assert!(Slugs::default().is_reserved("robots.txt"));
}

// --- Security audit 2026-12-23 (group G) ---

#[laravel::test(app = create_app)]
async fn audit_explicit_slug_traversal_and_markup_refused(app: Application) {
    create_posts_table(false).await;
    let _ = app;
    for evil in [
        "../../etc/passwd",
        "..",
        ".",
        "a/b",
        "a\\b",
        "<script>alert(1)</script>",
        "x\u{1b}[31m",
        ".hidden/..",
        "My Custom Slug",
        " admin",
        "admin ",
        "a&b=c+d;e:f@g[h]{i}|j^k~l",
        "a\\b",
        "adm\u{200b}in",
        "adm\u{202e}in",
    ] {
        let result = create!(Post {
            title: "T".to_string(),
            slug: evil.to_string()
        })
        .await;
        assert!(result.is_err(), "explicit slug {evil:?} was stored");
    }
    // Typed slugs keep their case; spaces are refused (below).
    let ok = create!(Post {
        title: "T".to_string(),
        slug: "MyCustomSlug".to_string()
    })
    .await
    .unwrap();
    assert_eq!(ok.slug, "MyCustomSlug");
}
