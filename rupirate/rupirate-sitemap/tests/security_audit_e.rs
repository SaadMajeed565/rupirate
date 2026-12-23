//! Group E security-audit PoCs (2026-12-23): each test failed
//! before its fix and stays as the regression test.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use laravel::Application;
use rupirate_sitemap::crawler::{crawl, extract_links};
use rupirate_sitemap::{
    RobotsRules, Sitemap, SitemapServiceProvider, SitemapTag, Sitemapable, Url,
};

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(SitemapServiceProvider);
        })
        .create()
}

#[test]
fn robots_anchored_pattern_matches_later_occurrence() {
    // /*.pdf$ must disallow /x.pdf.pdf via its second .pdf; the
    // greedy matcher checked only the first occurrence.
    let rules = RobotsRules::parse("User-agent: *\nDisallow: /*.pdf$\n");
    assert!(!rules.is_allowed("bot", "/x.pdf"));
    assert!(
        !rules.is_allowed("bot", "/x.pdf.pdf"),
        "anchored robots pattern bypassed"
    );
    assert!(rules.is_allowed("bot", "/x.pdf.html"));
}

#[test]
fn robots_encoded_path_cannot_bypass_disallow() {
    let rules = RobotsRules::parse("User-agent: *\nDisallow: /private/\n");
    assert!(!rules.is_allowed("bot", "/private/secret"));
    assert!(
        !rules.is_allowed("bot", "/%70rivate/secret"),
        "percent-encoded path bypassed robots"
    );
    assert!(
        !rules.is_allowed("bot", "//private/secret"),
        "double-slash path bypassed robots"
    );
}

#[test]
fn robots_crawl_delay_never_panics() {
    for delay in ["-1", "inf", "NaN", "1e30"] {
        let rules = RobotsRules::parse(&format!(
            "User-agent: *\nCrawl-delay: {delay}\nDisallow: /x\n"
        ));
        // Must not panic (Duration::from_secs_f64 panics on
        // negative/infinite/huge), and must stay bounded.
        if let Some(delay) = rules.crawl_delay("bot") {
            assert!(delay.as_secs() <= 3600, "crawl delay unbounded: {delay:?}");
        }
    }
}

#[test]
fn extract_links_survives_non_ascii_attributes() {
    // attr_value sliced the lowercased tag at byte offsets, landing
    // inside multibyte chars and panicking on hostile HTML.
    let links = extract_links(r#"<a title="ééé" href="/x">y</a><a href="/z">w</a>"#);
    assert_eq!(links, vec!["/x".to_string(), "/z".to_string()]);
}

#[test]
fn render_refuses_dangerous_and_credential_urls() {
    for loc in [
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "https://user:pass@example.com/secret",
        "//example.com/protocol-relative",
        "/relative/path",
    ] {
        let sitemap = Sitemap::new("https://example.com").add(Url::new(loc));
        assert!(sitemap.to_xml().is_err(), "{loc} rendered into the sitemap");
    }
    let ok = Sitemap::new("https://example.com").add_url("/about");
    assert!(ok.to_xml().is_ok());
}

#[test]
fn render_sanitizes_non_finite_priority() {
    let mut url = Url::new("https://example.com/a");
    url.priority = Some(f32::NAN);
    let sitemap = Sitemap::new("https://example.com").add(url);
    let xml = sitemap.to_xml().unwrap();
    assert!(!xml.contains("NaN"), "NaN priority rendered: {xml}");
    let mut url = Url::new("https://example.com/b");
    url.priority = Some(f32::INFINITY);
    let sitemap = Sitemap::new("https://example.com").add(url);
    let xml = sitemap.to_xml().unwrap();
    assert!(!xml.contains("inf"), "infinite priority rendered: {xml}");
}

struct DeepTag;
impl Sitemapable for DeepTag {
    fn to_sitemap_tag(&self) -> SitemapTag {
        // Move the tag out through a raw pointer-free trick: clone
        // is not available, so build the nesting here instead.
        let mut tag = SitemapTag::Url(Url::new("https://example.com/deep"));
        for _ in 0..100_000 {
            tag = SitemapTag::Many(vec![tag]);
        }
        tag
    }
}

#[test]
fn deeply_nested_sitemap_tag_does_not_overflow_stack() {
    let sitemap = Sitemap::new("https://example.com");
    sitemap.add_sitemapable(&DeepTag);
    // The leaf is past the nesting cap and dropped, or kept; either
    // way the process must survive.
    let _ = sitemap.len();
}

#[test]
fn adding_many_urls_is_not_quadratic() {
    let sitemap = Sitemap::new("https://example.com");
    let started = std::time::Instant::now();
    for i in 0..30_000 {
        sitemap.add_mut(Url::new(format!("https://example.com/{i}")));
    }
    assert_eq!(sitemap.len(), 30_000);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "30k adds took {:?} (quadratic dedup)",
        started.elapsed()
    );
}

type Route = (u16, Vec<(String, String)>, String);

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
            let (status, headers, body) = routes.get(&path).cloned().unwrap_or((
                404,
                vec![("Content-Type".to_string(), "text/html".to_string())],
                String::new(),
            ));
            let mut response =
                format!("HTTP/1.1 {status} OK\r\nContent-Length: {}\r\n", body.len());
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

fn html(body: String) -> Route {
    (
        200,
        vec![("Content-Type".to_string(), "text/html".to_string())],
        body,
    )
}

#[laravel::test(app = create)]
async fn crawl_does_not_cross_to_another_port_or_carry_credentials(_app: Application) {
    // Same hostname, different port = a different service (the
    // classic internal-admin-port SSRF shape). The default profile
    // compared hostnames only.
    let (admin_port, admin_hits) = serve(
        HashMap::from([("/admin".to_string(), html("<p>admin</p>".to_string()))]),
        5,
    );
    let (port, _hits) = serve(
        HashMap::from([
            (
                "/".to_string(),
                html(format!(
                    "<a href=\"http://127.0.0.1:{admin_port}/admin\">admin</a>"
                )),
            ),
            ("/robots.txt".to_string(), (404, vec![], String::new())),
        ]),
        10,
    );
    let sitemap = Sitemap::new(format!("http://127.0.0.1:{port}"));
    let _report = crawl(&sitemap, 10).await;
    assert_eq!(
        admin_hits.load(Ordering::SeqCst),
        0,
        "crawler crossed to another port on the same host"
    );
    let xml = sitemap.to_xml().unwrap();
    assert!(!xml.contains("/admin"), "cross-port URL in sitemap: {xml}");
}

#[laravel::test(app = create)]
async fn crawl_body_cap_aborts_streaming_instead_of_loading_whole(_app: Application) {
    use rupirate_sitemap::crawler::{crawl_with_options, CrawlOptions};
    // Server sends far more than max_body_bytes, then holds the
    // connection open. A capped streaming read aborts at the cap;
    // loading the whole body first waits for the server (or the
    // full client timeout).
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut stream in listener.incoming().take(4).flatten() {
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            if request.contains("/robots.txt") {
                let _ = stream
                    .write_all(b"HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n",
            );
            let chunk = vec![b'a'; 64 * 1024];
            for _ in 0..16 {
                if stream.write_all(&chunk).is_err() {
                    break;
                }
            }
            thread::sleep(std::time::Duration::from_secs(15));
        }
    });
    let sitemap = Sitemap::new(format!("http://127.0.0.1:{port}"));
    let options = CrawlOptions::new()
        .max_body_bytes(1024)
        .timeout_secs(20)
        .concurrency(1);
    let started = std::time::Instant::now();
    let _report = crawl_with_options(&sitemap, &options).await;
    assert!(
        started.elapsed() < std::time::Duration::from_secs(8),
        "crawl waited {:?} for an over-cap body instead of aborting at the cap",
        started.elapsed()
    );
}

#[test]
fn deeply_nested_sitemap_tag_clone_debug_drop() {
    let mut tag = SitemapTag::Loc("/x".to_string());
    for _ in 0..100_000 {
        tag = SitemapTag::Many(vec![tag]);
    }
    let cloned = tag.clone();
    let debug = format!("{cloned:?}");
    assert!(debug.len() < 2000, "{}", debug.len());
    drop(cloned);
    drop(tag);
}

#[test]
fn stylesheet_protocol_relative_disguises_refused() {
    for href in [
        "/\\evil.example/x.xsl",
        "\\\\evil.example/x.xsl",
        " //evil.example/x.xsl",
        "\t//evil.example/x.xsl",
        "//evil.example/x.xsl",
    ] {
        let sitemap = Sitemap::new("https://example.com")
            .set_stylesheet(href)
            .add(Url::new("https://example.com/"));
        assert!(sitemap.to_xml().is_err(), "{href:?}");
    }
    let ok = Sitemap::new("https://example.com")
        .set_stylesheet("/sitemap.xsl")
        .add(Url::new("https://example.com/"));
    assert!(ok.to_xml().is_ok());
}

#[test]
fn render_enforces_url_count_cap() {
    let mut sitemap = Sitemap::new("https://example.com");
    for i in 0..=50_000 {
        sitemap = sitemap.add(Url::new(format!("https://example.com/{i}")));
    }
    assert!(sitemap.to_xml().is_err());
}

#[test]
fn robots_backslash_and_tab_paths_normalized() {
    let robots = RobotsRules::parse("User-agent: *\nDisallow: /private\n");
    assert!(!robots.is_allowed("*", "/\\private"));
    assert!(!robots.is_allowed("*", "/pri\tvate"));
    assert!(!robots.is_allowed("*", "/private\\page"));
    assert!(robots.is_allowed("*", "/public"));
}
