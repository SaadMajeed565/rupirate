#![cfg(feature = "translatable")]

use std::collections::BTreeMap;

use laravel::db::Json;
use laravel::model::{create, model};
use laravel::Application;
use rupirate_localization::{
    Catalog, Locale, LocaleNegotiator, LocalizationServiceProvider, Translatable,
    TranslatableOptions, TranslationDefaults, TranslationMap, Translator,
};

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        .create()
}

fn empty() -> Json<TranslationMap> {
    Json(BTreeMap::new())
}

/// The running example: a post translated into several languages.
#[model]
pub struct Post {
    pub id: i64,
    pub slug: String,
    pub title: Json<TranslationMap>,
    pub body: Json<TranslationMap>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Translatable for Post {
    fn translatable_options() -> TranslatableOptions<Self> {
        TranslatableOptions::create()
            .field(Post::title)
            .field(Post::body)
            .fallback_locale("en")
    }
}

/// Exact-locale reads only.
#[model]
pub struct Page {
    pub id: i64,
    pub title: Json<TranslationMap>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Translatable for Page {
    fn translatable_options() -> TranslatableOptions<Self> {
        TranslatableOptions::create()
            .field(Page::title)
            .without_fallback()
    }
}

async fn create_tables() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS posts (id INTEGER PRIMARY KEY AUTOINCREMENT, slug TEXT NOT NULL, title TEXT NOT NULL DEFAULT '{{}}', body TEXT NOT NULL DEFAULT '{{}}', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS pages (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL DEFAULT '{{}}', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
}

async fn make_post(slug: &str) -> Post {
    create!(Post {
        slug: slug.to_string(),
        title: empty(),
        body: empty()
    })
    .await
    .unwrap()
}

async fn reload(id: i64) -> Post {
    Post::query()
        .filter(Post::id.eq(id))
        .first()
        .await
        .unwrap()
        .unwrap()
}

#[laravel::test(app = create_app)]
async fn set_save_and_read_back_with_fallback(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("hello").await;
    {
        let mut translations = post.translations();
        translations.set("title", "en", "Hello").unwrap();
        translations.set("title", "pt", "Ola").unwrap();
        translations.set("body", "en", "Welcome").unwrap();
        translations.save().await.unwrap();
    }

    let post = reload(post.id).await;
    assert_eq!(post.translation("title", "en").unwrap(), Some("Hello"));
    assert_eq!(post.translation("title", "pt").unwrap(), Some("Ola"));
    // pt-BR has no exact translation: parent pt answers.
    assert_eq!(post.translation("title", "pt-BR").unwrap(), Some("Ola"));
    // fr has nothing: the fallback locale en answers.
    assert_eq!(post.translation("title", "fr").unwrap(), Some("Hello"));
    // Exact reads do not fall back.
    assert_eq!(post.translation_exact("title", "pt-BR").unwrap(), None);
    assert!(post.has_translation("body", "fr").unwrap());
}

#[laravel::test(app = create_app)]
async fn empty_translation_falls_back_but_exact_read_sees_it(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("blank").await;
    post.translations().set("title", "en", "Hello").unwrap();
    post.translations().set("title", "fr", "").unwrap();
    post.save_translations().await.unwrap();

    let post = reload(post.id).await;
    assert_eq!(post.translation("title", "fr").unwrap(), Some("Hello"));
    assert_eq!(post.translation_exact("title", "fr").unwrap(), Some(""));
}

#[laravel::test(app = create_app)]
async fn locales_are_normalized_on_write(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("case").await;
    post.translations().set("title", "EN", "Hello").unwrap();
    post.translations().set("title", "pt_br", "Ola").unwrap();
    // Rewriting under another casing replaces, never duplicates.
    post.translations().set("title", "en", "Hi").unwrap();
    post.save_translations().await.unwrap();

    let mut post = reload(post.id).await;
    let all = post.translations().all("title").unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all.get("en").map(String::as_str), Some("Hi"));
    assert_eq!(all.get("pt-BR").map(String::as_str), Some("Ola"));
    let locales: Vec<String> = post
        .translations()
        .locales("title")
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(locales, vec!["en", "pt-BR"]);
}

#[laravel::test(app = create_app)]
async fn batch_replace_and_forget(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("batch").await;
    post.translations()
        .set_many(
            "title",
            [("en", "Hello"), ("fr", "Bonjour"), ("de", "Hallo")],
        )
        .unwrap();
    post.translations().set("body", "fr", "Corps").unwrap();

    assert_eq!(
        post.translations()
            .missing_locales("title", &["en", "fr", "es"])
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        vec!["es"]
    );

    assert!(post.translations().forget("title", "de").unwrap());
    assert!(!post.translations().forget("title", "de").unwrap());
    // Retiring a language removes it from every field.
    assert_eq!(post.translations().forget_locale("fr").unwrap(), 2);

    post.translations()
        .replace("title", [("en", "Only")])
        .unwrap();
    assert_eq!(post.translations().all("title").unwrap().len(), 1);
    assert_eq!(post.translations().forget_all("title").unwrap(), 1);
    assert!(post.translations().all("title").unwrap().is_empty());
}

#[laravel::test(app = create_app)]
async fn for_locale_resolves_every_attribute(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("shape").await;
    post.translations().set("title", "en", "Hello").unwrap();
    post.translations().set("title", "fr", "Bonjour").unwrap();

    let resolved = post.translations_for_locale("fr").unwrap();
    assert_eq!(resolved.get("title"), Some(&Some("Bonjour".to_string())));
    // Body has no translation anywhere in the chain.
    assert_eq!(resolved.get("body"), Some(&None));
}

#[laravel::test(app = create_app)]
async fn without_fallback_reads_exact_only(app: Application) {
    create_tables().await;
    let _ = app;

    let mut page = create!(Page { title: empty() }).await.unwrap();
    page.translations().set("title", "pt", "Ola").unwrap();
    page.translations().set("title", "en", "Hello").unwrap();
    page.save_translations().await.unwrap();

    let page = Page::query()
        .filter(Page::id.eq(page.id))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(page.translation("title", "pt").unwrap(), Some("Ola"));
    // No parent fallback, no chain fallback.
    assert_eq!(page.translation("title", "pt-BR").unwrap(), None);
    assert_eq!(page.translation("title", "fr").unwrap(), None);
}

#[laravel::test(app = create_app)]
async fn query_scopes_filter_in_the_database(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_post("alpha").await;
    alpha.translations().set("title", "en", "Alpha").unwrap();
    alpha.translations().set("title", "pt", "Alfa").unwrap();
    alpha.save_translations().await.unwrap();

    let mut beta = make_post("beta").await;
    beta.translations().set("title", "en", "Beta").unwrap();
    beta.save_translations().await.unwrap();

    let slugs = |posts: Vec<Post>| posts.into_iter().map(|post| post.slug).collect::<Vec<_>>();

    assert_eq!(
        slugs(
            Post::translated()
                .where_locale("title", "pt")
                .unwrap()
                .get()
                .await
                .unwrap()
        ),
        vec!["alpha"]
    );
    assert_eq!(
        slugs(
            Post::translated()
                .where_missing_locale("title", "pt")
                .unwrap()
                .get()
                .await
                .unwrap()
        ),
        vec!["beta"]
    );
    assert_eq!(
        slugs(
            Post::translated()
                .where_locales("title", &["pt", "fr"])
                .unwrap()
                .get()
                .await
                .unwrap()
        ),
        vec!["alpha"]
    );
    assert_eq!(
        slugs(
            Post::translated()
                .where_translation("title", "en", "Beta")
                .unwrap()
                .get()
                .await
                .unwrap()
        ),
        vec!["beta"]
    );
    assert_eq!(
        slugs(
            Post::translated()
                .where_translation_contains("title", "en", "lph")
                .unwrap()
                .get()
                .await
                .unwrap()
        ),
        vec!["alpha"]
    );
    // Ordering by the English title, both directions.
    assert_eq!(
        slugs(
            Post::translated()
                .order_by_translation("title", "en")
                .unwrap()
                .get()
                .await
                .unwrap()
        ),
        vec!["alpha", "beta"]
    );
    assert_eq!(
        slugs(
            Post::translated()
                .order_by_translation_desc("title", "en")
                .unwrap()
                .get()
                .await
                .unwrap()
        ),
        vec!["beta", "alpha"]
    );
    // Scopes compose with the framework builder.
    let found = Post::translated()
        .where_locale("title", "en")
        .unwrap()
        .into_builder()
        .filter(Post::slug.eq("beta".to_string()))
        .get()
        .await
        .unwrap();
    assert_eq!(slugs(found), vec!["beta"]);
}

#[laravel::test(app = create_app)]
async fn defaults_service_carries_config(app: Application) {
    create_tables().await;

    let defaults = app.resolve::<TranslationDefaults>().await;
    assert_eq!(defaults.fallback_locale(), "en");
    let options = defaults.options::<Post>().unwrap();
    assert_eq!(options.value_byte_cap(), 65_536);
    assert_eq!(options.locale_cap(), 100);
    let options = options.field(Post::title);
    options.validate().unwrap();
    assert_eq!(options.attribute_names(), vec!["title"]);
}

#[laravel::test(app = create_app)]
async fn negotiated_locale_reads_catalog_and_model(app: Application) {
    create_tables().await;
    let _ = app;

    // One Locale type end to end: the locale negotiation chooses
    // is the locale the catalog answers in and the model field is
    // read in, with no re-parsing between them.
    let mut post = make_post("ola").await;
    {
        let mut translations = post.translations();
        translations.set("title", "en", "Hello").unwrap();
        translations.set("title", "pt", "Ola").unwrap();
        translations.save().await.unwrap();
    }
    let post = reload(post.id).await;

    let negotiator = LocaleNegotiator::new(
        vec![
            Locale::parse("en").unwrap(),
            Locale::parse("pt-BR").unwrap(),
        ],
        Locale::parse("en").unwrap(),
    )
    .unwrap();
    let negotiated = negotiator.negotiate(Some("/pt-BR/posts"), None, None);
    assert_eq!(negotiated.locale.as_str(), "pt-BR");

    let mut translator = Translator::new(Locale::parse("en").unwrap());
    let mut pt = Catalog::new();
    pt.text("welcome", "Bem-vindo").unwrap();
    translator.add_catalog(Locale::parse("pt").unwrap(), pt);
    assert_eq!(
        translator.translate(&negotiated.locale, "welcome", &[]),
        "Bem-vindo"
    );
    assert_eq!(
        post.translation("title", negotiated.locale.as_str())
            .unwrap(),
        Some("Ola")
    );
}
