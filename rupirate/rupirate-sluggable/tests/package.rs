use laravel::http::Response;
use laravel::model::{create, model, update, Changes, Column, Draft, Hooks};
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_sluggable::{
    ReservedWords, SlugOptions, SlugScope, Sluggable, SluggableServiceProvider, Slugs,
};

/// Minimal test application: testing env, in-memory SQLite, the
/// sluggable provider, and one route bound by slug.
fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SluggableServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/posts/{post:slug}", show_post);
            });
        })
        .create()
}

async fn show_post(post: Post) -> Response {
    Response::new(post.title)
}

/// The running example: a blog post slugged from its title.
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

/// Slugged from two source columns.
#[model(hooks)]
pub struct Author {
    pub id: i64,
    pub first_name: String,
    pub last_name: String,
    pub slug: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sluggable for Author {
    type Destination = Column<Author, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Author::slug)
            .generate_slugs_from(Author::first_name)
            .generate_slugs_from(Author::last_name)
    }
}

impl Hooks for Author {
    async fn creating(author: &mut Draft<Self>) -> laravel::Result<()> {
        Author::slug_creating(author).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}

/// Regenerates its slug when the title changes.
#[model(hooks)]
pub struct Article {
    pub id: i64,
    pub title: String,
    pub slug: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sluggable for Article {
    type Destination = Column<Article, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Article::slug)
            .generate_slugs_from(Article::title)
            .generate_slugs_on_update()
    }
}

impl Hooks for Article {
    async fn creating(article: &mut Draft<Self>) -> laravel::Result<()> {
        Article::slug_creating(article).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}

/// Nullable slug, never overwritten once set.
#[model(hooks)]
pub struct Page {
    pub id: i64,
    pub title: String,
    pub slug: Option<String>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sluggable for Page {
    type Destination = Column<Page, Option<String>>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Page::slug)
            .generate_slugs_from(Page::title)
            .prevent_overwrite()
            .generate_slugs_on_update()
    }
}

impl Hooks for Page {
    async fn creating(page: &mut Draft<Self>) -> laravel::Result<()> {
        Page::slug_creating(page).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}

/// Slugs unique per tenant, not across the table.
#[model(hooks)]
pub struct TenantPost {
    pub id: i64,
    pub tenant_id: i64,
    pub title: String,
    pub slug: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sluggable for TenantPost {
    type Destination = Column<TenantPost, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(TenantPost::slug)
            .generate_slugs_from(TenantPost::title)
            .unique_within(SlugScope::by(TenantPost::tenant_id))
    }
}

impl Hooks for TenantPost {
    async fn creating(post: &mut Draft<Self>) -> laravel::Result<()> {
        TenantPost::slug_creating(post).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}

/// Duplicate slugs allowed; a custom reserved word on top.
#[model(hooks)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub slug: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sluggable for Note {
    type Destination = Column<Note, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Note::slug)
            .generate_slugs_from(Note::title)
            .allow_duplicate_slugs()
            .reserve(["Internal Memo"])
    }
}

impl Hooks for Note {
    async fn creating(note: &mut Draft<Self>) -> laravel::Result<()> {
        Note::slug_creating(note).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}

/// No slug generation on create; the slug is set by hand.
#[model(hooks)]
pub struct Manual {
    pub id: i64,
    pub title: String,
    pub slug: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sluggable for Manual {
    type Destination = Column<Manual, String>;

    fn slug_options() -> SlugOptions<Self, Self::Destination> {
        SlugOptions::create(Manual::slug)
            .generate_slugs_from(Manual::title)
            .do_not_generate_slugs_on_create()
    }
}

impl Hooks for Manual {
    async fn creating(manual: &mut Draft<Self>) -> laravel::Result<()> {
        Manual::slug_creating(manual).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        self.slug_updating(changes).await
    }
}

async fn create_tables() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS posts (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, slug TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS posts_slug_unique ON posts (slug)");
    ddl!("CREATE TABLE IF NOT EXISTS authors (id INTEGER PRIMARY KEY AUTOINCREMENT, first_name TEXT NOT NULL, last_name TEXT NOT NULL, slug TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS articles (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, slug TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS pages (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, slug TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS tenant_posts (id INTEGER PRIMARY KEY AUTOINCREMENT, tenant_id INTEGER NOT NULL, title TEXT NOT NULL, slug TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS tenant_posts_slug_unique ON tenant_posts (tenant_id, slug)");
    ddl!("CREATE TABLE IF NOT EXISTS notes (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, slug TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS manuals (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, slug TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
}

#[laravel::test(app = create_app)]
async fn create_generates_a_unique_slug(app: Application) {
    create_tables().await;

    let first = create!(Post {
        title: "Hello World!".to_string()
    })
    .await
    .unwrap();
    assert_eq!(first.slug, "hello-world");
    assert_eq!(first.current_slug(), Some("hello-world"));

    let second = create!(Post {
        title: "Hello World".to_string()
    })
    .await
    .unwrap();
    assert_eq!(second.slug, "hello-world-2");

    let third = create!(Post {
        title: "hello world".to_string()
    })
    .await
    .unwrap();
    assert_eq!(third.slug, "hello-world-3");

    // The injected service agrees with the model options.
    let slugs = app.resolve::<Slugs>().await;
    assert_eq!(slugs.slugify("Hello World!").unwrap(), "hello-world");
    assert!(slugs.is_reserved("admin"));
}

#[laravel::test(app = create_app)]
async fn explicit_slug_is_kept_and_made_unique(app: Application) {
    create_tables().await;
    let _ = app;

    let first = create!(Post {
        title: "Something Else".to_string(),
        slug: "My Custom Slug".to_string()
    })
    .await
    .unwrap();
    // Kept as typed, not slugified.
    assert_eq!(first.slug, "My Custom Slug");

    let second = create!(Post {
        title: "Another".to_string(),
        slug: "My Custom Slug".to_string()
    })
    .await
    .unwrap();
    assert_eq!(second.slug, "My Custom Slug-2");
}

#[laravel::test(app = create_app)]
async fn reserved_words_are_suffixed(app: Application) {
    create_tables().await;
    let _ = app;

    let post = create!(Post {
        title: "Admin".to_string()
    })
    .await
    .unwrap();
    assert_eq!(post.slug, "admin-2");

    let login = create!(Post {
        title: "Login".to_string(),
        slug: "login".to_string()
    })
    .await
    .unwrap();
    assert_eq!(login.slug, "login-2");
}

#[laravel::test(app = create_app)]
async fn multiple_source_columns_join_in_order(app: Application) {
    create_tables().await;
    let _ = app;

    let author = create!(Author {
        first_name: "Ada".to_string(),
        last_name: "Lovelace".to_string()
    })
    .await
    .unwrap();
    assert_eq!(author.slug, "ada-lovelace");
}

#[laravel::test(app = create_app)]
async fn update_keeps_slug_by_default(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = create!(Post {
        title: "First Title".to_string()
    })
    .await
    .unwrap();
    update!(post {
        title: "Renamed Completely".to_string()
    })
    .await
    .unwrap();
    assert_eq!(post.slug, "first-title");

    // Setting the slug by hand on update is kept and uniquified
    // against other rows, not against itself.
    let other = create!(Post {
        title: "Other".to_string(),
        slug: "taken".to_string()
    })
    .await
    .unwrap();
    assert_eq!(other.slug, "taken");
    update!(post {
        slug: "taken".to_string()
    })
    .await
    .unwrap();
    assert_eq!(post.slug, "taken-2");

    // Clearing the slug regenerates it from the current title.
    update!(post {
        slug: "".to_string()
    })
    .await
    .unwrap();
    assert_eq!(post.slug, "renamed-completely");
}

#[laravel::test(app = create_app)]
async fn generate_on_update_follows_the_source(app: Application) {
    create_tables().await;
    let _ = app;

    let mut article = create!(Article {
        title: "First Title".to_string()
    })
    .await
    .unwrap();
    assert_eq!(article.slug, "first-title");

    update!(article {
        title: "Second Title".to_string()
    })
    .await
    .unwrap();
    assert_eq!(article.slug, "second-title");

    // An update that does not touch the source keeps the slug.
    let slug = article.slug.clone();
    update!(article {
        title: "Second Title".to_string()
    })
    .await
    .unwrap();
    assert_eq!(article.slug, slug);
}

#[laravel::test(app = create_app)]
async fn prevent_overwrite_protects_an_existing_slug(app: Application) {
    create_tables().await;
    let _ = app;

    let mut page = create!(Page {
        title: "About Us".to_string()
    })
    .await
    .unwrap();
    // `about` alone is reserved; `about-us` is fine.
    assert_eq!(page.slug.as_deref(), Some("about-us"));

    update!(page {
        title: "Who We Are".to_string()
    })
    .await
    .unwrap();
    assert_eq!(page.slug.as_deref(), Some("about-us"));

    // Force generation bypasses prevent_overwrite.
    let slug = page.generate_slug().await.unwrap();
    assert_eq!(slug, "who-we-are");
    assert_eq!(page.slug.as_deref(), Some("who-we-are"));
}

#[laravel::test(app = create_app)]
async fn uniqueness_can_be_scoped_per_tenant(app: Application) {
    create_tables().await;
    let _ = app;

    let one = create!(TenantPost {
        tenant_id: 1,
        title: "Hello".to_string()
    })
    .await
    .unwrap();
    let two = create!(TenantPost {
        tenant_id: 2,
        title: "Hello".to_string()
    })
    .await
    .unwrap();
    let again = create!(TenantPost {
        tenant_id: 1,
        title: "Hello".to_string()
    })
    .await
    .unwrap();
    assert_eq!(one.slug, "hello");
    assert_eq!(two.slug, "hello");
    assert_eq!(again.slug, "hello-2");
}

#[laravel::test(app = create_app)]
async fn duplicates_allowed_but_reserved_still_refused(app: Application) {
    create_tables().await;
    let _ = app;

    let first = create!(Note {
        title: "Shopping List".to_string()
    })
    .await
    .unwrap();
    let second = create!(Note {
        title: "Shopping List".to_string()
    })
    .await
    .unwrap();
    assert_eq!(first.slug, "shopping-list");
    assert_eq!(second.slug, "shopping-list");

    let reserved = create!(Note {
        title: "Internal Memo".to_string()
    })
    .await
    .unwrap();
    assert_eq!(reserved.slug, "internal-memo-2");
}

#[laravel::test(app = create_app)]
async fn do_not_generate_on_create_leaves_the_slug_alone(app: Application) {
    create_tables().await;
    let _ = app;

    let manual = create!(Manual {
        title: "No Slug Please".to_string(),
        slug: "hand-picked".to_string()
    })
    .await
    .unwrap();
    assert_eq!(manual.slug, "hand-picked");

    // A hand-picked reserved slug is still refused.
    let reserved = create!(Manual {
        title: "Sneaky".to_string(),
        slug: "admin".to_string()
    })
    .await
    .unwrap();
    assert_eq!(reserved.slug, "admin-2");
}

#[laravel::test(app = create_app)]
async fn find_by_slug_and_route_binding(app: Application) {
    create_tables().await;

    let post = create!(Post {
        title: "Bound By Slug".to_string()
    })
    .await
    .unwrap();

    let found = Post::find_by_slug("bound-by-slug").await.unwrap();
    assert_eq!(found.map(|found| found.id), Some(post.id));
    assert!(Post::find_by_slug("nope").await.unwrap().is_none());
    assert!(Post::find_by_slug_or_fail("nope").await.is_err());

    app.get("/posts/bound-by-slug")
        .await
        .assert_ok()
        .assert_see("Bound By Slug");
    app.get("/posts/nope").await.assert_not_found();
}

#[test]
fn reserved_words_defaults_and_custom() {
    let reserved = ReservedWords::defaults();
    assert!(reserved.contains("admin"));
    assert!(!reserved.contains("hello-world"));
    let reserved = reserved.allow("admin").reserve(["checkout"]);
    assert!(!reserved.contains("admin"));
    assert!(reserved.contains("checkout"));
    assert!(ReservedWords::none().is_empty());
}
