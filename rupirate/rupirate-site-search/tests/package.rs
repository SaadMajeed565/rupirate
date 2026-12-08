use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use rupirate_site_search::{
    CrawlConfig, Document, SearchProfile, SiteSearch, SiteSearchConfig, SiteSearchServiceProvider,
};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Minimal test application: testing env + the site-search provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(SiteSearchServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn site_search_service_is_registered(app: Application) {
    let search = app.resolve::<SiteSearch>().await;
    assert!(search.is_empty());
    assert_eq!(search.title_boost(), 3);
    assert_eq!(search.results_limit(), 10);
}

#[laravel::test(app = create)]
async fn config_defaults_come_from_the_section(app: Application) {
    let config = app.config().section::<SiteSearchConfig>();
    assert_eq!(config.title_boost, 3);
    assert_eq!(config.results_limit, 10);
    assert_eq!(config.min_term_length, 2);
}

#[laravel::test(app = create)]
async fn search_route_returns_ranked_results(app: Application) {
    let search = app.resolve::<SiteSearch>().await;
    search.index(Document::new(
        "1",
        "Rust basics",
        "Learn the Rust language.",
        "/rust",
    ));
    search.index(Document::new(
        "2",
        "Laravel Rust",
        "Laravel, now in Rust.",
        "/laravel",
    ));
    search.index(Document::new(
        "3",
        "Cooking",
        "Rustic bread and Rust ovens.",
        "/cooking",
    ));

    app.get("/search?q=rust")
        .await
        .assert_ok()
        .assert_json_path("0.document.id", "2")
        .assert_json_path("1.document.id", "1")
        .assert_json_path("2.document.id", "3");
}

#[laravel::test(app = create)]
async fn search_route_returns_nothing_for_unknown_terms(app: Application) {
    let search = app.resolve::<SiteSearch>().await;
    search.index(Document::new("1", "Rust basics", "Learn Rust.", "/rust"));

    let response = app.get("/search?q=zzzznothing").await;
    response.assert_ok();
    assert_eq!(response.json().as_array().unwrap().len(), 0);
}

#[laravel::test(app = create)]
async fn stats_and_clear_commands_work(app: Application) {
    let search = app.resolve::<SiteSearch>().await;
    search.index(Document::new("1", "Rust basics", "Learn Rust.", "/rust"));

    app.command("site-search:stats")
        .await
        .assert_successful()
        .assert_output_contains("1 document(s)");

    app.command("site-search:clear")
        .await
        .assert_successful()
        .assert_error_output_contains("cleared");
    assert!(search.is_empty());
}

#[laravel::test(app = create)]
async fn search_route_supports_paging_kind_and_snippets(app: Application) {
    let search = app.resolve::<SiteSearch>().await;
    for i in 0..12 {
        search.index(
            Document::new(
                format!("post-{i}"),
                format!("Rust post {i}"),
                "rust content here",
                format!("/posts/{i}"),
            )
            .kind("post"),
        );
    }
    for i in 0..3 {
        search.index(
            Document::new(
                format!("page-{i}"),
                format!("Rust page {i}"),
                "rust content here",
                format!("/pages/{i}"),
            )
            .kind("page"),
        );
    }

    let page1 = app.get("/search?q=rust&limit=5&page=1").await;
    page1.assert_ok();
    assert_eq!(page1.json().as_array().unwrap().len(), 5);
    let page3 = app.get("/search?q=rust&limit=5&page=3").await;
    page3.assert_ok();
    assert_eq!(page3.json().as_array().unwrap().len(), 5);
    let pages_only = app.get("/search?q=rust&kind=page").await;
    pages_only.assert_ok();
    assert_eq!(pages_only.json().as_array().unwrap().len(), 3);

    let one = app.get("/search?q=rust&limit=1").await;
    one.assert_ok();
    one.assert_json_path("0.snippet", "rust content here");
    assert!(one.json().as_array().unwrap()[0]["highlighted_snippet"]
        .as_str()
        .unwrap()
        .contains("<em>rust</em>"));
}

// ---------------------------------------------------------------------------
// Local test site: a tiny HTTP server on loopback. The crawler blocks
// private hosts by default, so every crawl here opts in explicitly.
// ---------------------------------------------------------------------------

struct TestSite {
    generation: AtomicUsize,
}

fn route(site: &TestSite, path: &str) -> (u16, &'static str, &'static str, String) {
    match path {
        "/robots.txt" => (
            200,
            "text/plain",
            "",
            "User-agent: *\nDisallow: /private\n".to_string(),
        ),
        "/" => {
            let gone_link = if site.generation.load(Ordering::SeqCst) == 0 {
                "<a href=\"/gone\">Gone</a>"
            } else {
                ""
            };
            (
                200,
                "text/html",
                "",
                format!(
                    "<html><head><title>Home</title></head><body><p>welcome home</p>\
                     <a href=\"/guide\">Guide</a><a href=\"/private/secret\">Secret</a>\
                     <a href=\"/noindex\">Noindex</a><a href=\"/plain.txt\">Plain</a>\
                     <a href=\"/scripted\">Scripted</a><a href=\"/x-robots\">X Robots</a>{gone_link}</body></html>"
                ),
            )
        }
        "/guide" => (
            200,
            "text/html",
            "",
            "<html><head><title>Rust Guide - My blog</title>\
             <meta name=\"description\" content=\"Learn rust.\"></head>\
             <body><h1 id=\"start\">Getting Started</h1><p>rust intro words</p>\
             <h2>Installation</h2><p>Install rust now.</p></body></html>"
                .to_string(),
        ),
        "/private/secret" => (
            200,
            "text/html",
            "",
            "<html><body><p>vaultword</p></body></html>".to_string(),
        ),
        "/noindex" => (
            200,
            "text/html",
            "",
            "<html><head><meta name=\"robots\" content=\"noindex\"></head>\
             <body><p>noindexword</p></body></html>"
                .to_string(),
        ),
        "/plain.txt" => (200, "text/plain", "", "plaintextword".to_string()),
        "/scripted" => (
            200,
            "text/html",
            "",
            "<html><head><title>Scripted</title></head><body>\
             <script>var scriptword = 1;</script><style>.x { content: \"styleword\"; }</style>\
             <nav>navword links</nav><p>visibleword</p></body></html>"
                .to_string(),
        ),
        "/x-robots" => (
            200,
            "text/html",
            "X-Robots-Tag: noindex\r\n",
            "<html><body><p>xrobotsword</p></body></html>".to_string(),
        ),
        "/gone" => (
            200,
            "text/html",
            "",
            "<html><body><p>goneword</p></body></html>".to_string(),
        ),
        _ => (
            404,
            "text/html",
            "",
            "<html><body><p>not found</p></body></html>".to_string(),
        ),
    }
}

fn start_test_site() -> (u16, Arc<TestSite>) {
    let site = Arc::new(TestSite {
        generation: AtomicUsize::new(0),
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let site_for_thread = site.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let site = site_for_thread.clone();
            let _ = handle_connection(stream, &site);
        }
    });
    (port, site)
}

fn handle_connection(mut stream: std::net::TcpStream, site: &TestSite) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 8192];
    let mut request = Vec::new();
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        request.extend_from_slice(&buf[..n]);
        if request.windows(4).any(|w| w == b"\r\n\r\n") || request.len() > 16384 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&request);
    let path = text
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let (status, content_type, extra_headers, body) = route(site, &path);
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()?;
    Ok(())
}

fn local_crawl_config(port: u16) -> CrawlConfig {
    CrawlConfig::new(format!("http://127.0.0.1:{port}/"))
        .unwrap()
        .allow_private_hosts(true)
        .max_pages(50)
        .delay(Duration::from_millis(0))
        .strip_title_suffixes([" - My blog"])
}

#[test]
fn crawl_indexes_a_local_site_and_honors_exclusions() {
    let (port, _site) = start_test_site();
    let search = SiteSearch::new();
    let outcome = search.crawl(&local_crawl_config(port)).unwrap();
    // Home, guide, scripted, gone.
    assert_eq!(outcome.pages_indexed, 4);
    // noindex page, plain text, X-Robots-Tag page.
    assert_eq!(outcome.pages_skipped, 3);

    let guide = search
        .get(&format!("http://127.0.0.1:{port}/guide"))
        .unwrap();
    assert_eq!(guide.title, "Rust Guide");
    assert_eq!(guide.description, "Learn rust.");
    assert_eq!(guide.kind, "page");
    assert_eq!(guide.entries.len(), 2);
    assert_eq!(guide.entries[0].anchor, "start");
    assert_eq!(guide.entries[0].heading, "Getting Started");
    assert_eq!(guide.entries[1].anchor, "installation");

    assert_eq!(search.search("rust").len(), 1); // the guide only
    assert!(search
        .search("rust")
        .iter()
        .any(|hit| hit.document.url.ends_with("/guide")));
    assert_eq!(search.search("visibleword").len(), 1);

    // Every exclusion marker stays out of the index.
    for word in [
        "vaultword",
        "noindexword",
        "plaintextword",
        "scriptword",
        "styleword",
        "navword",
        "xrobotsword",
    ] {
        assert_eq!(search.search(word).len(), 0, "{word} leaked into the index");
    }
    // Section deep links work on crawled pages.
    let install = search.search("install");
    assert_eq!(install.len(), 1);
    assert!(install[0]
        .url_with_anchor()
        .ends_with("/guide#installation"));
}

#[test]
fn crawl_blocks_private_hosts_by_default() {
    let (port, _site) = start_test_site();
    let search = SiteSearch::new();
    let config = CrawlConfig::new(format!("http://127.0.0.1:{port}/")).unwrap();
    let error = search.crawl(&config).unwrap_err();
    assert!(search.is_empty());
    assert!(format!("{error}").contains("non-public"));
}

#[test]
fn crawl_rejects_non_http_start_urls() {
    assert!(CrawlConfig::new("ftp://example.com").is_err());
    assert!(CrawlConfig::new("javascript:alert(1)").is_err());
    assert!(CrawlConfig::new("https://").is_err());
}

#[test]
fn failed_crawl_preserves_the_old_index() {
    let search = SiteSearch::new();
    search.index(Document::new("keep", "Keep me", "keepword", "/keep"));
    let config = CrawlConfig::new("http://127.0.0.1:1/")
        .unwrap()
        .allow_private_hosts(true)
        .delay(Duration::from_millis(0));
    let outcome = search.crawl(&config);
    // Either the crawl errors, or it reports the failure: the index
    // must be untouched either way.
    if let Ok(outcome) = outcome {
        assert_eq!(outcome.pages_indexed, 0);
    }
    assert_eq!(search.search("keepword").len(), 1);
}

#[test]
fn profile_crawl_removes_stale_pages_on_re_crawl() {
    let (port, site) = start_test_site();
    let dir = std::env::temp_dir().join(format!(
        "rupirate-site-search-profiles-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let profiles_path = dir.join("profiles.json");
    let search = SiteSearch::from_config(&SiteSearchConfig {
        title_boost: 3,
        results_limit: 10,
        min_term_length: 2,
        index_path: dir.join("index.json").to_string_lossy().into_owned(),
        profiles_path: profiles_path.to_string_lossy().into_owned(),
        max_crawl_pages: 50,
        crawl_user_agent: "rupirate-site-search-test".to_string(),
    });
    let mut profile = SearchProfile::new("local", format!("http://127.0.0.1:{port}/")).unwrap();
    profile.crawl = local_crawl_config(port);
    search.register_profile(profile).unwrap();
    assert_eq!(search.profiles().len(), 1);

    let first = search.crawl_profile("local").unwrap();
    assert_eq!(first.pages_indexed, 4);
    assert_eq!(search.search("goneword").len(), 1);

    // The site drops /gone; the second crawl must remove it.
    site.generation.store(1, Ordering::SeqCst);
    let second = search.crawl_profile("local").unwrap();
    assert_eq!(second.pages_indexed, 3);
    assert_eq!(search.search("goneword").len(), 0);
    assert_eq!(search.search("rust").len(), 1);

    // Profiles survive a reload from the file.
    let reloaded = SiteSearch::from_config(&SiteSearchConfig {
        title_boost: 3,
        results_limit: 10,
        min_term_length: 2,
        index_path: dir.join("index.json").to_string_lossy().into_owned(),
        profiles_path: profiles_path.to_string_lossy().into_owned(),
        max_crawl_pages: 50,
        crawl_user_agent: "rupirate-site-search-test".to_string(),
    });
    assert_eq!(reloaded.profiles().len(), 1);
    assert_eq!(
        reloaded.profile("local").unwrap().url,
        format!("http://127.0.0.1:{port}/")
    );
    assert!(!reloaded
        .profile("local")
        .unwrap()
        .indexed_urls
        .iter()
        .any(|url| url.ends_with("/gone")));

    assert!(search.remove_profile("local").unwrap());
    assert!(!search.remove_profile("local").unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = create)]
async fn crawl_command_crawls_a_url(app: Application) {
    let (port, _site) = start_test_site();
    let search = app.resolve::<SiteSearch>().await;
    app.command(&format!(
        "site-search:crawl --url http://127.0.0.1:{port}/ --allow-private-hosts"
    ))
    .await
    .assert_successful()
    .assert_output_contains("indexed 4");
    assert_eq!(search.search("visibleword").len(), 1);
    assert_eq!(search.search("vaultword").len(), 0);
}

#[laravel::test(app = create)]
async fn create_profile_and_profiles_commands_work(app: Application) {
    // The command persists profiles to the default profiles file;
    // remove it again so the test leaves no files behind.
    let profiles_file = "storage/app/site-search-profiles.json";
    let _ = std::fs::remove_file(profiles_file);
    app.command("site-search:create-profile blog https://example.com/blog")
        .await
        .assert_successful()
        .assert_error_output_contains("Profile `blog` created");
    app.command("site-search:profiles")
        .await
        .assert_successful()
        .assert_output_contains("blog: https://example.com/blog");
    app.command("site-search:create-profile BAD NAME https://example.com")
        .await
        .assert_failed();
    let _ = std::fs::remove_file(profiles_file);
    let _ = std::fs::remove_dir("storage/app");
    let _ = std::fs::remove_dir("storage");
}
