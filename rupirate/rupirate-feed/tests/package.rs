use chrono::{TimeZone, Utc};
use laravel::http::Method;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_feed::{Feed, FeedFormat, FeedItem, FeedRegistry, FeedServiceProvider};

/// Minimal test application: testing env and the feed provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(FeedServiceProvider);
        })
        .create()
}

fn blog_feed() -> Feed {
    let at = Utc.with_ymd_and_hms(2026, 12, 2, 11, 5, 38).unwrap();
    Feed::new("My Blog", "Posts & news", "https://example.com")
        .feed_url("https://example.com/feed")
        .item(
            FeedItem::new("post-1", "Hello World", "https://example.com/hello")
                .summary("First post")
                .content("<p>Hello</p>")
                .author("Taylor")
                .author_email("taylor@example.com")
                .updated(at)
                .published(at),
        )
}

#[laravel::test(app = create)]
async fn feed_route_serves_rss_by_default(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register("blog", blog_feed);
    let response = app.get("/feed/blog").await;
    response
        .assert_ok()
        .assert_header("content-type", "application/rss+xml; charset=utf-8")
        .assert_see("Hello World")
        .assert_see("Wed, 02 Dec 2026 11:05:38 GMT")
        .assert_see("https://example.com/post-1")
        .assert_see("Taylor &lt;taylor@example.com&gt;");
}

#[laravel::test(app = create)]
async fn feed_route_serves_atom_and_json(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register("blog", blog_feed);
    let response = app.get("/feed/blog?format=atom").await;
    response
        .assert_ok()
        .assert_header("content-type", "application/atom+xml; charset=utf-8")
        .assert_see("2026-12-02T11:05:38+00:00")
        .assert_see("https://example.com/feed");
    let response = app.get("/feed/blog?format=json").await;
    response
        .assert_ok()
        .assert_header("content-type", "application/feed+json; charset=utf-8");
    let parsed: serde_json::Value = serde_json::from_str(&response.text()).unwrap();
    assert_eq!(parsed["version"], "https://jsonfeed.org/version/1.1");
    assert_eq!(parsed["feed_url"], "https://example.com/feed");
    assert_eq!(parsed["home_page_url"], "https://example.com/");
    assert_eq!(parsed["items"][0]["title"], "Hello World");
    assert_eq!(parsed["items"][0]["id"], "https://example.com/post-1");
}

#[laravel::test(app = create)]
async fn unknown_feed_is_404(app: Application) {
    app.get("/feed/nope").await.assert_not_found();
}

#[laravel::test(app = create)]
async fn feed_format_comes_from_the_feed_itself(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register("blog", || blog_feed().format(FeedFormat::Json));
    let response = app.get("/feed/blog").await;
    response.assert_ok();
    let parsed: serde_json::Value = serde_json::from_str(&response.text()).unwrap();
    assert_eq!(parsed["version"], "https://jsonfeed.org/version/1.1");
    // An explicit ?format= still wins over the feed's own format.
    app.get("/feed/blog?format=rss")
        .await
        .assert_ok()
        .assert_see("<rss");
}

#[laravel::test(app = create)]
async fn async_loader_builds_the_feed_per_request(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register_items(
        "blog",
        Feed::new("My Blog", "Posts", "https://example.com"),
        || async {
            Ok(vec![FeedItem::new(
                "post-1",
                "Hello World",
                "https://example.com/hello",
            )])
        },
    );
    app.get("/feed/blog")
        .await
        .assert_ok()
        .assert_see("Hello World");
}

#[laravel::test(app = create)]
async fn loader_error_keeps_its_status(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register_fallible("blog", || async { laravel::abort!(503, "upstream down") });
    let response = app.get("/feed/blog").await;
    assert_eq!(response.status().as_u16(), 503);
}

#[laravel::test(app = create)]
async fn rendering_error_becomes_500(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    // An empty Atom feed with no explicit updated timestamp cannot render.
    registry.register("blog", || {
        Feed::new("My Blog", "Posts", "https://example.com").format(FeedFormat::Atom)
    });
    let response = app.get("/feed/blog").await;
    assert_eq!(response.status().as_u16(), 500);
}

#[laravel::test(app = create)]
async fn head_request_is_served(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register("blog", blog_feed);
    let response = app.request(Method::HEAD, "/feed/blog").await;
    response.assert_ok();
    assert!(response.text().is_empty());
    assert_eq!(
        response.header("content-type"),
        Some("application/rss+xml; charset=utf-8")
    );
}

#[laravel::test(app = create)]
async fn registry_has_and_unregister(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    assert!(!registry.has("blog"));
    registry.register("blog", blog_feed);
    assert!(registry.has("blog"));
    assert!(registry.names().contains(&"blog".to_string()));
    assert!(registry.unregister("blog"));
    assert!(!registry.has("blog"));
    assert!(!registry.unregister("blog"));
    app.get("/feed/blog").await.assert_not_found();
}

#[laravel::test(app = create_with_atom_default)]
async fn config_default_format_is_used(app: Application) {
    let registry = app.resolve::<FeedRegistry>().await;
    registry.register("blog", blog_feed);
    let response = app.get("/feed/blog").await;
    response
        .assert_ok()
        .assert_header("content-type", "application/atom+xml; charset=utf-8")
        .assert_see("2026-12-02T11:05:38+00:00");
}

fn create_with_atom_default() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("FEED_DEFAULT_FORMAT", "atom")
        .with_providers(|providers| {
            providers.add(FeedServiceProvider);
        })
        .create()
}
