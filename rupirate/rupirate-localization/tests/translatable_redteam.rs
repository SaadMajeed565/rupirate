#![cfg(feature = "translatable")]

use std::collections::BTreeMap;

use laravel::db::Json;
use laravel::model::{create, model};
use laravel::Application;
use rupirate_localization::{
    FallbackChain, Locale, LocalizationError, LocalizationServiceProvider, Translatable,
    TranslatableOptions, TranslationMap,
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

#[model]
pub struct Post {
    pub id: i64,
    pub slug: String,
    pub title: Json<TranslationMap>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Translatable for Post {
    fn translatable_options() -> TranslatableOptions<Self> {
        TranslatableOptions::create()
            .field(Post::title)
            .fallback_locale("en")
            .max_value_bytes(64)
            .max_locales_per_field(3)
    }
}

/// A credential column declared translatable by mistake.
#[model]
pub struct Secret {
    pub id: i64,
    pub api_token: Json<TranslationMap>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Translatable for Secret {
    fn translatable_options() -> TranslatableOptions<Self> {
        TranslatableOptions::create().field(Secret::api_token)
    }
}

async fn create_tables() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS posts (id INTEGER PRIMARY KEY AUTOINCREMENT, slug TEXT NOT NULL, title TEXT NOT NULL DEFAULT '{{}}', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS secrets (id INTEGER PRIMARY KEY AUTOINCREMENT, api_token TEXT NOT NULL DEFAULT '{{}}', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
}

async fn make_post(slug: &str) -> Post {
    create!(Post {
        slug: slug.to_string(),
        title: empty()
    })
    .await
    .unwrap()
}

#[laravel::test(app = create_app)]
async fn hostile_locales_never_reach_a_query(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("safe").await;
    post.translations().set("title", "en", "Hello").unwrap();
    post.save_translations().await.unwrap();

    for hostile in [
        "en->slug",
        "en' OR '1'='1",
        "en\"; DROP TABLE posts; --",
        "../en",
        "en.*",
        "en title",
        "*",
    ] {
        assert!(matches!(
            post.translation("title", hostile),
            Err(LocalizationError::InvalidLocale { .. })
        ));
        assert!(matches!(
            post.translations().set("title", hostile, "x"),
            Err(LocalizationError::InvalidLocale { .. })
        ));
        assert!(matches!(
            Post::translated().where_translation("title", hostile, "Hello"),
            Err(LocalizationError::InvalidLocale { .. })
        ));
        assert!(matches!(
            Post::translated().where_locale("title", hostile),
            Err(LocalizationError::InvalidLocale { .. })
        ));
    }

    // The table and the row are untouched.
    let posts = Post::query().get().await.unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].translation("title", "en").unwrap(), Some("Hello"));
}

#[laravel::test(app = create_app)]
async fn undeclared_attributes_are_refused(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("allowlist").await;
    for attribute in ["slug", "id", "password", "created_at", "title->en", ""] {
        assert!(matches!(
            post.translation(attribute, "en"),
            Err(LocalizationError::UnknownAttribute { .. })
        ));
        assert!(matches!(
            post.translations().set(attribute, "en", "x"),
            Err(LocalizationError::UnknownAttribute { .. })
        ));
        assert!(matches!(
            Post::translated().where_locale(attribute, "en"),
            Err(LocalizationError::UnknownAttribute { .. })
        ));
    }
}

#[laravel::test(app = create_app)]
async fn credential_field_cannot_be_declared(app: Application) {
    create_tables().await;
    let _ = app;

    let error = Secret::translatable_options().validate().unwrap_err();
    assert!(matches!(error, LocalizationError::InvalidConfiguration(_)));

    let mut secret = create!(Secret { api_token: empty() }).await.unwrap();
    assert!(matches!(
        secret.translations().set("api_token", "en", "x"),
        Err(LocalizationError::InvalidConfiguration(_))
    ));
}

#[laravel::test(app = create_app)]
async fn caps_and_atomic_batches(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("caps").await;

    // Oversized value (cap is 64 bytes on this model).
    let huge = "x".repeat(65);
    assert!(matches!(
        post.translations().set("title", "en", &huge),
        Err(LocalizationError::ValueTooLarge { .. })
    ));
    // A megabyte is refused the same way, before storage.
    let megabyte = "x".repeat(1_000_000);
    assert!(post.translations().set("title", "en", &megabyte).is_err());
    // NUL bytes are refused.
    assert!(post.translations().set("title", "en", "a\0b").is_err());
    assert!(post.translations().all("title").unwrap().is_empty());

    // Locale cap is 3.
    post.translations()
        .set_many("title", [("en", "a"), ("fr", "b"), ("de", "c")])
        .unwrap();
    assert!(matches!(
        post.translations().set("title", "es", "d"),
        Err(LocalizationError::TooManyLocales { .. })
    ));
    // Rewriting an existing locale at the cap is fine.
    post.translations().set("title", "EN", "a2").unwrap();

    // A batch with one bad entry writes nothing.
    let mut other = make_post("atomic").await;
    assert!(other
        .translations()
        .set_many("title", [("en", "ok"), ("bad locale!", "no")])
        .is_err());
    assert!(other.translations().all("title").unwrap().is_empty());

    // Duplicate locales in one batch, across casings.
    assert!(matches!(
        other
            .translations()
            .set_many("title", [("en", "a"), ("EN", "b")]),
        Err(LocalizationError::DuplicateLocale { .. })
    ));
    assert!(other.translations().all("title").unwrap().is_empty());
}

#[laravel::test(app = create_app)]
async fn like_wildcards_in_needles_match_literally(app: Application) {
    create_tables().await;
    let _ = app;

    let mut percent = make_post("percent").await;
    percent
        .translations()
        .set("title", "en", "100% done")
        .unwrap();
    percent.save_translations().await.unwrap();

    let mut plain = make_post("plain").await;
    plain
        .translations()
        .set("title", "en", "1000 done")
        .unwrap();
    plain.save_translations().await.unwrap();

    let found = Post::translated()
        .where_translation_contains("title", "en", "100%")
        .unwrap()
        .get()
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].slug, "percent");

    // Underscore is literal too.
    let found = Post::translated()
        .where_translation_contains("title", "en", "100_")
        .unwrap()
        .get()
        .await
        .unwrap();
    assert!(found.is_empty());
}

#[laravel::test(app = create_app)]
async fn stored_garbage_is_reported_and_ignored_on_read(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("garbage").await;
    post.translations().set("title", "en", "Hello").unwrap();
    post.save_translations().await.unwrap();

    // Write around the package: an invalid key and a casing variant.
    let id = post.id;
    laravel::db::query!(
        "UPDATE posts SET title = '{{\"en->slug\":\"x\",\"EN\":\"Casing\",\"fr\":\"Bonjour\"}}' WHERE id = {id}"
    )
    .statement()
    .await
    .unwrap();

    let mut post = Post::query()
        .filter(Post::id.eq(id))
        .first()
        .await
        .unwrap()
        .unwrap();
    // Validation names the problem.
    assert!(matches!(
        post.validate_translations(),
        Err(LocalizationError::InvalidStoredData(_))
    ));
    // Reads still work: EN answers en, the garbage key is invisible.
    assert_eq!(post.translation("title", "en").unwrap(), Some("Casing"));
    assert_eq!(post.translation("title", "fr").unwrap(), Some("Bonjour"));
    let all = post.translations().all("title").unwrap();
    assert_eq!(all.len(), 2);
    // Saving refuses while the garbage is stored, so it cannot be
    // laundered into canonical form silently. Removing the field
    // content is the explicit fix.
    assert!(post.save_translations().await.is_err());
    post.translations()
        .replace("title", [("en", "Clean")])
        .unwrap();
    post.save_translations().await.unwrap();
    post.validate_translations().unwrap();
}

#[laravel::test(app = create_app)]
async fn saving_a_deleted_row_is_refused(app: Application) {
    create_tables().await;
    let _ = app;

    let mut post = make_post("gone").await;
    post.translations().set("title", "en", "Hello").unwrap();
    let id = post.id;
    laravel::db::query!("DELETE FROM posts WHERE id = {id}")
        .statement()
        .await
        .unwrap();

    assert!(matches!(
        post.save_translations().await,
        Err(LocalizationError::RowMissing { .. })
    ));
}

#[test]
fn chain_and_options_limits() {
    // Fallback chain cap.
    let mut chain = FallbackChain::new();
    for locale in ["en", "fr", "de", "es", "it", "pt", "nl", "sv", "da", "no"] {
        chain = chain.with_fallback(locale).unwrap();
    }
    assert!(chain.with_fallback("fi").is_err());

    // Invalid fallback locale in options surfaces at validation.
    let options = TranslatableOptions::<Post>::create()
        .field(Post::title)
        .fallback_locale("not a locale");
    assert!(matches!(
        options.validate(),
        Err(LocalizationError::InvalidConfiguration(_))
    ));

    // No fields, duplicated fields, zero caps.
    assert!(TranslatableOptions::<Post>::create().validate().is_err());
    assert!(TranslatableOptions::<Post>::create()
        .field(Post::title)
        .field(Post::title)
        .validate()
        .is_err());
    assert!(TranslatableOptions::<Post>::create()
        .field(Post::title)
        .max_value_bytes(0)
        .validate()
        .is_err());

    assert_eq!(Locale::parse("pt-BR").unwrap().language(), "pt");
}

#[laravel::test(app = create_app)]
async fn hostile_batches_and_searches_are_bounded(app: Application) {
    create_tables().await;
    let _ = app;
    let mut post = make_post("bounds").await;
    // Locale cap on this model is 3: a batch past it is refused
    // while reading, and writes nothing.
    assert!(matches!(
        post.translations().set_many(
            "title",
            [("en", "a"), ("fr", "b"), ("de", "c"), ("es", "d")]
        ),
        Err(LocalizationError::TooManyLocales { .. })
    ));
    assert!(post.translations().all("title").unwrap().is_empty());
    // where_locales list is bounded and deduplicated.
    let many: Vec<&str> = vec!["en"; 101];
    assert!(Post::translated().where_locales("title", &many).is_err());
    assert!(Post::translated().where_locales("title", &[]).is_err());
    assert!(Post::translated()
        .where_locales("title", &["en", "EN"])
        .is_ok());
    // missing_locales list is bounded.
    assert!(post.translations().missing_locales("title", &many).is_err());
    // Search values past the write cap (64 bytes here) are refused.
    let huge = "x".repeat(65);
    assert!(Post::translated()
        .where_translation("title", "en", &huge)
        .is_err());
    assert!(Post::translated()
        .where_translation_contains("title", "en", &huge)
        .is_err());
    assert!(Post::translated()
        .where_translation_contains("title", "en", "a\0b")
        .is_err());
}

#[laravel::test(app = create_app)]
async fn duplicate_stored_locale_keys_are_invalid(app: Application) {
    create_tables().await;
    let _ = app;
    let mut post = make_post("dupkeys").await;
    post.translations().set("title", "en", "Hello").unwrap();
    post.save_translations().await.unwrap();
    let id = post.id;
    laravel::db::query!("UPDATE posts SET title = '{{\"en\":\"A\",\"EN\":\"B\"}}' WHERE id = {id}")
        .statement()
        .await
        .unwrap();
    let post = Post::query()
        .filter(Post::id.eq(id))
        .first()
        .await
        .unwrap()
        .unwrap();
    // One locale under two keys must not be silently merged on save.
    assert!(matches!(
        post.validate_translations(),
        Err(LocalizationError::InvalidStoredData(_))
    ));
}
