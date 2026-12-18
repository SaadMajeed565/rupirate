//! Hostile-input regression tests (Phase A quality sweep).

use rupirate_crawler::{
    Crawler, CrawlerError, FakeResponse, LinkUrlParser, Observer, Page, UrlParser,
};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

struct Collector(Vec<Page>);
impl Observer for Collector {
    fn on_page(&mut self, page: &Page) {
        self.0.push(page.clone());
    }
}

fn serve<F>(handler: F, max: usize) -> (u16, Arc<AtomicUsize>)
where
    F: Fn(&str, &str) -> (u16, Vec<(String, String)>, String) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    thread::spawn(move || {
        for mut stream in listener.incoming().take(max).flatten() {
            counter.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (status, headers, body) = handler(&path, &request);
            let mut response = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (name, value) in headers {
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            response.push_str("\r\n");
            response.push_str(&body);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (port, hits)
}

#[test]
fn redirect_loop_stops_at_the_limit() {
    let (port, hits) = serve(
        |path, _| {
            if path == "/robots.txt" {
                (404, vec![], String::new())
            } else {
                (
                    302,
                    vec![("Location".into(), "/loop".into())],
                    String::new(),
                )
            }
        },
        64,
    );
    let mut seen = Collector(vec![]);
    let report = Crawler::new()
        .allow_private_hosts(true)
        .delay(Duration::ZERO)
        .max_redirects(3)
        .crawl(&format!("http://127.0.0.1:{port}/loop"), &mut seen)
        .unwrap();
    assert_eq!(report.pages_crawled, 1);
    assert!(seen.0[0].is_redirect());
    // robots.txt + initial + 3 follows, not an unbounded loop.
    assert!(
        hits.load(Ordering::SeqCst) <= 6,
        "hits={}",
        hits.load(Ordering::SeqCst)
    );
}

#[test]
fn credentials_in_urls_are_never_stored_or_reported() {
    let mut pages = HashMap::new();
    pages.insert(
        "https://example.com/".into(),
        FakeResponse::html(r#"<a href="https://user:secret@example.com/private">x</a>"#),
    );
    pages.insert(
        "https://example.com/private".into(),
        FakeResponse::html("<p>hi</p>"),
    );
    let mut seen = Collector(vec![]);
    Crawler::new()
        .fake(pages)
        .delay(Duration::ZERO)
        .crawl("https://admin:hunter2@example.com/", &mut seen)
        .unwrap();
    assert_eq!(seen.0.len(), 2);
    for page in &seen.0 {
        assert!(!page.url.contains("secret"), "{}", page.url);
        assert!(!page.url.contains("hunter2"), "{}", page.url);
        assert!(!page.url.contains('@'), "{}", page.url);
    }
}

#[test]
fn basic_auth_and_headers_are_scoped_to_the_start_origin() {
    // Two servers: start origin and a "third party" it links to.
    let other_saw_secret = Arc::new(std::sync::Mutex::new(false));
    let other_recorder = other_saw_secret.clone();
    let (other_port, _) = serve(
        move |_, request| {
            let lower = request.to_ascii_lowercase();
            if lower.contains("authorization:") || lower.contains("x-api-key:") {
                *other_recorder.lock().unwrap() = true;
            }
            (
                200,
                vec![("Content-Type".into(), "text/html".into())],
                "<p>other</p>".into(),
            )
        },
        16,
    );
    let seen_auth = Arc::new(std::sync::Mutex::new(Vec::<bool>::new()));
    let recorder = seen_auth.clone();
    let (port, _) = serve(
        move |path, request| {
            if path != "/robots.txt" {
                recorder
                    .lock()
                    .unwrap()
                    .push(request.to_ascii_lowercase().contains("authorization:"));
            }
            (
                200,
                vec![("Content-Type".into(), "text/html".into())],
                format!(r#"<a href="http://127.0.0.1:{other_port}/x">x</a>"#),
            )
        },
        16,
    );
    let mut seen = Collector(vec![]);
    Crawler::new()
        .allow_private_hosts(true)
        .same_host_only(false)
        .delay(Duration::ZERO)
        .basic_auth("user", "secret")
        .header("X-Api-Key", "key")
        .max_pages(2)
        .crawl(&format!("http://127.0.0.1:{port}/"), &mut seen)
        .unwrap();
    assert_eq!(seen.0.len(), 2);
    assert!(seen_auth.lock().unwrap().iter().all(|v| *v));
    assert!(
        !*other_saw_secret.lock().unwrap(),
        "credentials leaked to third party"
    );
}

#[test]
fn parser_honours_base_entities_srcset_and_empty_href() {
    let parser = LinkUrlParser::new().with_resource_types(vec![
        rupirate_crawler::ResourceType::Link,
        rupirate_crawler::ResourceType::Image,
    ]);
    let html = r#"<base href="https://cdn.example.com/sub/">
        <a href="page?a=1&amp;b=2">x</a>
        <a href="">empty</a>
        <img srcset="/small.png 480w, /large.png 1024w">"#;
    let urls = parser.extract_urls(html, "https://example.com/index.html");
    let strings: Vec<&str> = urls.iter().map(|u| u.url.as_str()).collect();
    assert!(
        strings.contains(&"https://cdn.example.com/sub/page?a=1&b=2"),
        "{strings:?}"
    );
    assert!(
        strings.contains(&"https://cdn.example.com/small.png"),
        "{strings:?}"
    );
    assert!(
        strings.contains(&"https://cdn.example.com/large.png"),
        "{strings:?}"
    );
    assert!(urls.iter().all(|u| !u.is_malformed()));
}

#[test]
fn discovered_url_cap_bounds_link_spam() {
    let mut body = String::new();
    for i in 0..500 {
        body.push_str(&format!(r#"<a href="/p{i}">x</a>"#));
    }
    let mut pages = HashMap::new();
    pages.insert("https://example.com/".into(), FakeResponse::html(body));
    let mut seen = Collector(vec![]);
    let report = Crawler::new()
        .fake(pages)
        .delay(Duration::ZERO)
        .max_discovered_urls(10)
        .max_pages(5)
        .crawl("https://example.com/", &mut seen)
        .unwrap();
    assert!(report.urls_seen <= 10, "urls_seen={}", report.urls_seen);
}

#[test]
fn invalid_configuration_is_rejected_before_any_request() {
    struct Noop;
    impl Observer for Noop {
        fn on_page(&mut self, _page: &Page) {}
    }
    let err = Crawler::new()
        .default_scheme("file")
        .crawl("example.com", &mut Noop)
        .unwrap_err();
    assert!(matches!(err, CrawlerError::InvalidConfiguration(_)));
    let err = Crawler::new()
        .timeout(Duration::ZERO)
        .crawl("https://example.com/", &mut Noop)
        .unwrap_err();
    assert!(matches!(err, CrawlerError::InvalidConfiguration(_)));
}
