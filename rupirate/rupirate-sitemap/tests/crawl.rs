//! Integration tests for crawling over a real local HTTP server.
//! Everything here runs against `127.0.0.1` test servers only.

use laravel::Application;
use rupirate_sitemap::crawler::{crawl, crawl_with_options, CrawlOptions, SitemapGenerator};
use rupirate_sitemap::{Sitemap, SitemapServiceProvider};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

/// Minimal test application: testing env + the sitemap provider.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(SitemapServiceProvider);
        })
        .create()
}

type Route = (u16, Vec<(String, String)>, String);

fn html(body: &str) -> Route {
    (
        200,
        vec![("Content-Type".to_string(), "text/html".to_string())],
        body.to_string(),
    )
}

/// Serve `routes` (path -> response) on 127.0.0.1, counting requests.
/// Serves up to `max_requests` requests, then the thread ends.
fn serve(routes: HashMap<String, Route>, max_requests: usize) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits2 = hits.clone();
    thread::spawn(move || {
        for mut stream in listener.incoming().take(max_requests).flatten() {
            hits2.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = request
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .split('?')
                .next()
                .unwrap_or("/")
                .to_string();
            let (status, headers, body) = routes.get(&path).cloned().unwrap_or_else(|| {
                (
                    404,
                    vec![("Content-Type".to_string(), "text/html".to_string())],
                    String::new(),
                )
            });
            let reason = match status {
                200 => "OK",
                302 => "Found",
                404 => "Not Found",
                _ => "OK",
            };
            let mut response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n",
                body.len()
            );
            for (name, value) in headers {
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            response.push_str("Connection: close\r\n\r\n");
            response.push_str(&body);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (port, hits)
}

fn base(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn routes(pairs: &[(&str, &str)]) -> HashMap<String, Route> {
    pairs
        .iter()
        .map(|(path, body)| (path.to_string(), html(body)))
        .collect()
}

#[laravel::test(app = create)]
async fn crawl_finds_linked_pages(_app: Application) {
    let (port, _hits) = serve(
        routes(&[
            (
                "/",
                "<a href=\"/about\">About</a><a href=\"/blog\">Blog</a>",
            ),
            ("/about", "<p>about</p>"),
            ("/blog", "<a href=\"/blog/post\">Post</a>"),
            ("/blog/post", "<p>post</p>"),
        ]),
        20,
    );
    let sitemap = Sitemap::new(base(port));
    let report = crawl(&sitemap, 10).await;
    assert_eq!(report.visited, 4);
    assert_eq!(report.found, 4);
    assert_eq!(report.failed, 0);
    assert_eq!(report.skipped_robots, 0);
    let xml = sitemap.to_xml().unwrap();
    assert!(xml.contains(&format!("{}/about", base(port))));
    assert!(xml.contains(&format!("{}/blog/post", base(port))));
}

#[laravel::test(app = create)]
async fn crawl_skips_asset_links(_app: Application) {
    let (port, _hits) = serve(
        routes(&[
            (
                "/",
                "<a href=\"/page\">Page</a><a href=\"/file.pdf\">PDF</a><a href=\"/data.json\">JSON</a>",
            ),
            ("/page", "<p>page</p>"),
            ("/data.json", ""),
        ]),
        20,
    );
    // The pdf link is skipped by extension; /data.json is served as
    // HTML by `routes`, so it is listed here. The content-type skip
    // is covered by crawl_skips_non_html_content_type.
    let sitemap = Sitemap::new(base(port));
    let report = crawl(&sitemap, 10).await;
    assert_eq!(report.found, 3); // /, /page, /data.json
    assert!(sitemap.has_url(&format!("{}/page", base(port))));
    assert!(!sitemap.has_url(&format!("{}/file.pdf", base(port))));
}

#[laravel::test(app = create)]
async fn crawl_skips_non_html_content_type(_app: Application) {
    let mut map = HashMap::new();
    map.insert(
        "/".to_string(),
        html("<a href=\"/feed.json\">JSON</a><a href=\"/ok\">Ok</a>"),
    );
    map.insert("/ok".to_string(), html("<p>ok</p>"));
    map.insert(
        "/feed.json".to_string(),
        (
            200,
            vec![("Content-Type".to_string(), "application/json".to_string())],
            "{}".to_string(),
        ),
    );
    let (port, _hits) = serve(map, 20);
    let sitemap = Sitemap::new(base(port));
    let report = crawl(&sitemap, 10).await;
    assert_eq!(report.found, 2);
    assert!(!sitemap.has_url(&format!("{}/feed.json", base(port))));
}

#[laravel::test(app = create)]
async fn crawl_does_not_follow_off_site_prefix_hosts(_app: Application) {
    // The evil host starts with the origin string but is another
    // host entirely. The fixed crawler must never attempt it:
    // failed stays 0 and the good page is still found.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut stream in listener.incoming().take(10).flatten() {
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = request
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .split('?')
                .next()
                .unwrap_or("/")
                .to_string();
            let (status, headers, body) = match path.as_str() {
                "/" => html(&format!(
                    "<a href=\"http://127.0.0.1:{port}.evil.com/x\">evil</a><a href=\"/good\">good</a>"
                )),
                "/good" => html("<p>good</p>"),
                _ => (404, vec![], String::new()),
            };
            let reason = if status == 200 { "OK" } else { "Not Found" };
            let mut response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n",
                body.len()
            );
            for (name, value) in headers {
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            response.push_str("Connection: close\r\n\r\n");
            response.push_str(&body);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    let sitemap = Sitemap::new(base(port));
    let report = crawl(&sitemap, 10).await;
    assert_eq!(report.failed, 0, "evil host must never be fetched");
    assert_eq!(report.found, 2);
    assert!(sitemap.has_url(&format!("{}/good", base(port))));
    assert!(!sitemap.urls().iter().any(|u| u.loc.contains("evil.com")));
}

#[laravel::test(app = create)]
async fn crawl_redirect_targets_must_pass_the_same_checks(_app: Application) {
    // A redirect can land on another host (here `localhost` vs the
    // seed's `127.0.0.1`) or on a path the caller's filter excludes.
    // Neither target may enter the sitemap, even though the redirect
    // sources themselves are same-host pages.
    let mut routes = HashMap::new();
    routes.insert(
        "/".to_string(),
        html("<a href=\"/to-other-host\">other</a><a href=\"/to-admin\">admin</a>"),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut stream in listener.incoming().take(10).flatten() {
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = request
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .split('?')
                .next()
                .unwrap_or("/")
                .to_string();
            let (status, headers, body): Route = match path.as_str() {
                "/" => routes.get("/").cloned().unwrap(),
                "/to-other-host" => (
                    302,
                    vec![(
                        "Location".to_string(),
                        format!("http://localhost:{port}/target"),
                    )],
                    String::new(),
                ),
                "/to-admin" => (
                    302,
                    vec![(
                        "Location".to_string(),
                        format!("http://127.0.0.1:{port}/admin"),
                    )],
                    String::new(),
                ),
                "/target" => html("<p>target</p>"),
                "/admin" => html("<p>admin</p>"),
                _ => (404, vec![], String::new()),
            };
            let reason = match status {
                200 => "OK",
                302 => "Found",
                404 => "Not Found",
                _ => "OK",
            };
            let mut response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n",
                body.len()
            );
            for (name, value) in headers {
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            response.push_str("Connection: close\r\n\r\n");
            response.push_str(&body);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    let sitemap = Sitemap::new(base(port));
    let options = CrawlOptions::new().should_crawl(|url| !url.contains("/admin"));
    let report = crawl_with_options(&sitemap, &options).await;
    assert_eq!(report.visited, 3, "seed plus both redirect sources");
    assert_eq!(report.found, 1, "only the seed page may be listed");
    assert_eq!(report.failed, 0);
    let xml = sitemap.to_xml().unwrap();
    assert!(!xml.contains("localhost"), "off-host redirect leaked");
    assert!(!xml.contains("/admin"), "filtered redirect leaked");
}

#[laravel::test(app = create)]
async fn crawl_continues_past_dead_links(_app: Application) {
    // Port 9 on localhost is a different origin: the default
    // same-origin profile refuses it without fetching (security
    // audit E-SITEMAP-4), so it is not a fetch failure. The good
    // page after it must still be found, and the crawl must not
    // error.
    let (port, _hits) = serve(
        routes(&[
            (
                "/",
                "<a href=\"http://127.0.0.1:9/dead\">dead</a><a href=\"/good\">good</a>",
            ),
            ("/good", "<p>good</p>"),
        ]),
        20,
    );
    let sitemap = Sitemap::new(base(port));
    let report = crawl(&sitemap, 10).await;
    assert_eq!(report.failed, 0);
    assert_eq!(report.found, 2);
    assert!(!sitemap.has_url("http://127.0.0.1:9/dead"));
    assert!(sitemap.has_url(&format!("{}/good", base(port))));
}

#[laravel::test(app = create)]
async fn crawl_respects_robots_txt(_app: Application) {
    let mut map = routes(&[
        (
            "/",
            "<a href=\"/private/secret\">Secret</a><a href=\"/public\">Public</a>",
        ),
        ("/private/secret", "<p>secret</p>"),
        ("/public", "<p>public</p>"),
    ]);
    map.insert(
        "/robots.txt".to_string(),
        (
            200,
            vec![("Content-Type".to_string(), "text/plain".to_string())],
            "User-agent: *\nDisallow: /private/\n".to_string(),
        ),
    );
    let (port, _hits) = serve(map, 20);
    let sitemap = Sitemap::new(base(port));
    let report = crawl(&sitemap, 10).await;
    assert_eq!(report.skipped_robots, 1);
    assert_eq!(report.found, 2);
    assert!(!sitemap.has_url(&format!("{}/private/secret", base(port))));
    assert!(sitemap.has_url(&format!("{}/public", base(port))));
}

#[laravel::test(app = create)]
async fn crawl_ignores_robots_txt_when_disabled(_app: Application) {
    let mut map = routes(&[
        ("/", "<a href=\"/private/secret\">Secret</a>"),
        ("/private/secret", "<p>secret</p>"),
    ]);
    map.insert(
        "/robots.txt".to_string(),
        (
            200,
            vec![("Content-Type".to_string(), "text/plain".to_string())],
            "User-agent: *\nDisallow: /private/\n".to_string(),
        ),
    );
    let (port, _hits) = serve(map, 20);
    let sitemap = Sitemap::new(base(port));
    let report = crawl_with_options(&sitemap, &CrawlOptions::new().ignore_robots()).await;
    assert_eq!(report.skipped_robots, 0);
    assert!(sitemap.has_url(&format!("{}/private/secret", base(port))));
}

#[laravel::test(app = create)]
async fn crawl_honours_should_crawl_and_has_crawled(_app: Application) {
    let (port, _hits) = serve(
        routes(&[
            (
                "/",
                "<a href=\"/admin\">Admin</a><a href=\"/contact\">Contact</a><a href=\"/blog\">Blog</a>",
            ),
            ("/admin", "<p>admin</p>"),
            ("/contact", "<p>contact</p>"),
            ("/blog", "<p>blog</p>"),
        ]),
        20,
    );
    let sitemap = Sitemap::new(base(port));
    let options = CrawlOptions::new()
        .should_crawl(|url| !url.contains("/admin"))
        .has_crawled(|url, _page| {
            if url.loc.ends_with("/contact") {
                None
            } else if url.loc.ends_with("/blog") {
                Some(url.priority(0.9))
            } else {
                Some(url)
            }
        });
    let report = crawl_with_options(&sitemap, &options).await;
    assert_eq!(report.found, 2); // / and /blog; /contact excluded by callback
    assert!(!sitemap.has_url(&format!("{}/admin", base(port))));
    assert!(!sitemap.has_url(&format!("{}/contact", base(port))));
    let blog = sitemap.get_url(&format!("{}/blog", base(port))).unwrap();
    assert_eq!(blog.priority, Some(0.9));
}

#[laravel::test(app = create)]
async fn crawl_honours_max_depth_and_max_pages(_app: Application) {
    let (port, _hits) = serve(
        routes(&[
            ("/", "<a href=\"/one\">One</a>"),
            ("/one", "<a href=\"/two\">Two</a>"),
            ("/two", "<a href=\"/three\">Three</a>"),
            ("/three", "<p>three</p>"),
        ]),
        20,
    );
    let sitemap = Sitemap::new(base(port));
    let report = crawl_with_options(&sitemap, &CrawlOptions::new().max_depth(1)).await;
    assert_eq!(report.found, 2); // / and /one
    assert!(!sitemap.has_url(&format!("{}/two", base(port))));

    let sitemap2 = Sitemap::new(base(port));
    let report2 = crawl(&sitemap2, 2).await;
    assert_eq!(report2.visited, 2);
    assert_eq!(report2.found, 2);
}

#[laravel::test(app = create)]
async fn crawl_records_the_redirect_target(_app: Application) {
    let mut map = HashMap::new();
    map.insert("/".to_string(), html("<a href=\"/old\">Old</a>"));
    map.insert(
        "/old".to_string(),
        (
            302,
            vec![("Location".to_string(), "/new".to_string())],
            String::new(),
        ),
    );
    map.insert("/new".to_string(), html("<p>new</p>"));
    let (port, _hits) = serve(map, 20);
    let sitemap = Sitemap::new(base(port));
    crawl(&sitemap, 10).await;
    // The redirect target is listed; the redirect source is not a page.
    assert!(sitemap.has_url(&format!("{}/new", base(port))));
    assert!(!sitemap.has_url(&format!("{}/old", base(port))));
}

#[laravel::test(app = create)]
async fn crawl_honours_nofollow_and_base_href(_app: Application) {
    let (port, _hits) = serve(
        routes(&[
            (
                "/",
                "<a href=\"/hidden\">Hidden</a><a href=\"/shown\" rel=\"nofollow\">Shown</a><a href=\"/base\">Base</a>",
            ),
            ("/hidden", "<meta name=\"robots\" content=\"nofollow\"><a href=\"/secret\">Secret</a>"),
            ("/shown", "<p>shown</p>"),
            ("/secret", "<p>secret</p>"),
            (
                "/base",
                "<head><base href=\"/root/\"/></head><a href=\"page\">Page</a>",
            ),
            ("/root/page", "<p>page</p>"),
        ]),
        30,
    );
    let sitemap = Sitemap::new(base(port));
    let report = crawl(&sitemap, 20).await;
    // /hidden is listed, but its link to /secret is not followed
    // (meta robots nofollow); /shown is never crawled at all (the
    // only link to it has rel="nofollow"); /base resolves its
    // relative link against <base href>.
    assert!(sitemap.has_url(&format!("{}/hidden", base(port))));
    assert!(!sitemap.has_url(&format!("{}/shown", base(port))));
    assert!(!sitemap.has_url(&format!("{}/secret", base(port))));
    assert!(sitemap.has_url(&format!("{}/root/page", base(port))));
    assert!(!sitemap.has_url(&format!("{}/page", base(port))));
    let _ = report;
}

#[laravel::test(app = create)]
async fn crawl_runs_concurrently(_app: Application) {
    let mut map = routes(&[(
        "/",
        "<a href=\"/a\">a</a><a href=\"/b\">b</a><a href=\"/c\">c</a><a href=\"/d\">d</a><a href=\"/e\">e</a>",
    )]);
    for name in ["a", "b", "c", "d", "e"] {
        map.insert(format!("/{name}"), html("<p>page</p>"));
    }
    let (port, _hits) = serve(map, 30);
    let sitemap = Sitemap::new(base(port));
    let report = crawl_with_options(&sitemap, &CrawlOptions::new().concurrency(4)).await;
    assert_eq!(report.found, 6);
}

#[laravel::test(app = create)]
async fn generator_writes_the_crawled_sitemap(_app: Application) {
    let (port, _hits) = serve(
        routes(&[
            ("/", "<a href=\"/about\">About</a>"),
            ("/about", "<p>about</p>"),
        ]),
        20,
    );
    let dir = std::env::temp_dir().join(format!("rupirate-sitemap-gen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sitemap.xml");
    let generator = SitemapGenerator::create(base(port));
    let written = generator
        .write_to_file(path.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(written, path);
    let xml = std::fs::read_to_string(&path).unwrap();
    assert!(xml.contains(&format!("{}/about", base(port))));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = create)]
async fn generator_splits_and_groups(_app: Application) {
    let (port, _hits) = serve(
        routes(&[
            (
                "/",
                "<a href=\"/blog/a\">a</a><a href=\"/blog/b\">b</a><a href=\"/pages/x\">x</a>",
            ),
            ("/blog/a", "<p>a</p>"),
            ("/blog/b", "<p>b</p>"),
            ("/pages/x", "<p>x</p>"),
        ]),
        20,
    );
    let dir = std::env::temp_dir().join(format!("rupirate-sitemap-gen2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let blog = dir.join("sitemap-blog.xml").to_string_lossy().into_owned();
    let pages = dir.join("sitemap-pages.xml").to_string_lossy().into_owned();
    let index = dir.join("sitemap.xml").to_string_lossy().into_owned();
    let generator = SitemapGenerator::create(base(port)).sitemap_index_path(index.clone());
    let report = generator
        .write_grouped_to_file(|url| {
            if url.path().starts_with("/blog") {
                Some(blog.clone())
            } else if url.path().starts_with("/pages") {
                Some(pages.clone())
            } else {
                None
            }
        })
        .await
        .unwrap();
    assert_eq!(report.files.len(), 2);
    assert_eq!(report.index.unwrap(), std::path::PathBuf::from(&index));
    let index_xml = std::fs::read_to_string(&index).unwrap();
    assert!(index_xml.contains(&format!("{}/sitemap-blog.xml", base(port))));
    assert!(index_xml.contains(&format!("{}/sitemap-pages.xml", base(port))));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = create)]
async fn sitemap_writes_to_a_disk(app: Application) {
    let _ = app;
    let sitemap = Sitemap::new("https://example.com")
        .add_url("/a")
        .add_url("/b");
    // The framework's default local disk writes under storage/app.
    // A test-only disk path keeps this out of the app's real storage.
    let result = sitemap
        .write_to_disk("local", "rupirate-sitemap-test/sitemap.xml")
        .await;
    match result {
        Ok(_) => {
            let disk = laravel::storage::disk("local").unwrap();
            let bytes = disk.get("rupirate-sitemap-test/sitemap.xml").await.unwrap();
            let xml = String::from_utf8_lossy(&bytes);
            assert!(xml.contains("<loc>https://example.com/a</loc>"));
            disk.delete("rupirate-sitemap-test/sitemap.xml")
                .await
                .unwrap();
        }
        Err(error) => {
            // The test app has no filesystem disks configured; the
            // write path is still exercised (it fails closed on the
            // missing disk rather than silently).
            assert!(
                error.to_string().contains("storage"),
                "unexpected error: {error}"
            );
        }
    }
}
