use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use rupirate_sitemap::{CrawlOptions, Sitemap, SitemapConfig, SitemapServiceProvider, Url};

/// Minimal test application: testing env + the sitemap provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(SitemapServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn sitemap_service_is_registered(app: Application) {
    let sitemap = app.resolve::<Sitemap>().await;
    assert_eq!(sitemap.base_url(), "http://localhost");
    assert!(sitemap.is_empty());
}

#[laravel::test(app = create)]
async fn config_defaults_come_from_the_section(app: Application) {
    let config = app.config().section::<SitemapConfig>();
    assert_eq!(config.base_url, "http://localhost");
    assert_eq!(config.default_changefreq, "weekly");
    assert_eq!(config.path, "public/sitemap.xml");
    assert_eq!(config.crawl_max_pages, 200);
    assert_eq!(config.crawl_timeout_secs, 10);
    assert_eq!(config.crawl_concurrency, 10);
    assert_eq!(config.crawl_max_depth, 0);
    assert!(config.respect_robots);
    // The default User-Agent tracks the crate version.
    let expected_agent = format!("rupirate-sitemap/{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(config.user_agent, expected_agent);
    assert_eq!(CrawlOptions::default().user_agent, expected_agent);
    assert_eq!(rupirate_sitemap::DEFAULT_USER_AGENT, expected_agent);
    assert_eq!(config.max_tags_per_sitemap, 0);
    assert_eq!(config.stylesheet, None);
    assert!(!config.serve_index);
}

#[laravel::test(app = create)]
async fn sitemap_route_serves_xml(app: Application) {
    let sitemap = app.resolve::<Sitemap>().await;
    sitemap.add_url_mut("/about");
    sitemap.add_mut(Url::new("http://localhost/pricing").priority(0.9));

    app.get("/sitemap.xml")
        .await
        .assert_ok()
        .assert_header("content-type", "application/xml")
        .assert_see("http://localhost/about")
        .assert_see("http://localhost/pricing")
        .assert_see("<priority>0.9</priority>");
}

#[laravel::test(app = create)]
async fn generate_command_writes_the_file(app: Application) {
    let sitemap = app.resolve::<Sitemap>().await;
    sitemap.add_url_mut("/");
    sitemap.add_url_mut("/about");

    let dir = std::env::temp_dir().join(format!("rupirate-sitemap-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("sitemap.xml");
    app.command(&format!("sitemap:generate --output {}", output.display()))
        .await
        .assert_successful()
        .assert_error_output_contains("Sitemap written");

    let xml = std::fs::read_to_string(&output).unwrap();
    assert!(xml.contains("<loc>http://localhost/</loc>"));
    assert!(xml.contains("<loc>http://localhost/about</loc>"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = create)]
async fn generate_command_sorts_with_flag(app: Application) {
    let sitemap = app.resolve::<Sitemap>().await;
    sitemap.add_url_mut("/zoo");
    sitemap.add_url_mut("/apple");
    sitemap.add_url_mut("/middle");

    let dir = std::env::temp_dir().join(format!("rupirate-sitemap-sort-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("sitemap.xml");
    app.command(&format!(
        "sitemap:generate --sort --output {}",
        output.display()
    ))
    .await
    .assert_successful();

    let xml = std::fs::read_to_string(&output).unwrap();
    let apple = xml.find("/apple").unwrap();
    let middle = xml.find("/middle").unwrap();
    let zoo = xml.find("/zoo").unwrap();
    assert!(apple < middle && middle < zoo);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = create)]
async fn sitemap_route_returns_500_when_rendering_fails(app: Application) {
    use rupirate_sitemap::{tags::Video, Url};

    let sitemap = app.resolve::<Sitemap>().await;
    sitemap.add_mut(
        Url::new("http://localhost/broken-video").add_video(Video::new(
            "http://localhost/t.jpg",
            "T",
            "D",
        )),
    );

    // The route answers 500 instead of serving broken XML.
    app.get("/sitemap.xml")
        .await
        .assert_status(500)
        .assert_see("could not be rendered");
}

#[laravel::test(app = create)]
async fn index_and_generator_services_are_registered(app: Application) {
    use rupirate_sitemap::{SitemapGenerator, SitemapIndex};

    let index = app.resolve::<SitemapIndex>().await;
    assert!(index.is_empty());
    let generator = app.resolve::<SitemapGenerator>().await;
    assert_eq!(generator.sitemap().base_url(), "http://localhost");
}
