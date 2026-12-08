//! Integration tests over a real local HTTP server.

use rupirate_crawler::{extract_links, Crawler, CrawlerError, FinishReason, Observer, Page};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use url::Url;

struct Noop;

impl Observer for Noop {
    fn on_page(&mut self, _page: &Page) {}
}

struct Collector {
    pages: Vec<Page>,
    errors: Vec<String>,
}

impl Observer for Collector {
    fn on_page(&mut self, page: &Page) {
        self.pages.push(page.clone());
    }
    fn on_error(&mut self, url: &str, _error: &CrawlerError) {
        self.errors.push(url.to_string());
    }
}

/// Serve requests with `handler(path, raw_request)`, which returns
/// `(status, headers, body)`. Serves up to `max_requests` requests.
fn serve<F>(handler: F, max_requests: usize) -> (u16, thread::JoinHandle<()>)
where
    F: Fn(&str, &str) -> (u16, Vec<(String, String)>, String) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        for mut stream in listener.incoming().take(max_requests).flatten() {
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
            let (status, headers, body) = handler(&path, &request);
            let reason = match status {
                200 => "OK",
                302 => "Found",
                401 => "Unauthorized",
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
    (port, handle)
}

fn html(body: &str) -> (u16, Vec<(String, String)>, String) {
    (
        200,
        vec![("Content-Type".to_string(), "text/html".to_string())],
        body.to_string(),
    )
}

fn base(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

#[test]
fn public_link_extraction() {
    let base = Url::parse("https://example.com/a/b.html").unwrap();
    let links = extract_links(r#"<a href="/c">c</a><a href="d.html">d</a>"#, &base);
    assert_eq!(
        links,
        vec![
            "https://example.com/c".to_string(),
            "https://example.com/a/d.html".to_string(),
        ]
    );
}

#[test]
fn invalid_start_url_errors() {
    let err = Crawler::new().crawl("::bad url::", &mut Noop).unwrap_err();
    assert!(matches!(err, CrawlerError::InvalidUrl(..)));
}

#[test]
fn robots_txt_is_respected() {
    let mut routes: HashMap<String, String> = HashMap::new();
    routes.insert(
        "/robots.txt".to_string(),
        "User-agent: *\nDisallow: /private/\n".to_string(),
    );
    routes.insert(
        "/".to_string(),
        "<a href=\"/private/secret\">Secret</a><a href=\"/public\">Public</a>".to_string(),
    );
    routes.insert("/private/secret".to_string(), "<p>secret</p>".to_string());
    routes.insert("/public".to_string(), "<p>public</p>".to_string());
    let (port, server) = serve(
        move |path, _| match routes.get(path) {
            Some(body) => html(body),
            None => (404, vec![], "not found".to_string()),
        },
        16,
    );
    let mut collector = Collector {
        pages: vec![],
        errors: vec![],
    };
    let report = Crawler::new()
        .max_depth(2)
        .delay(Duration::from_millis(0))
        .allow_private_hosts(true)
        .crawl(&base(port), &mut collector)
        .unwrap();
    assert_eq!(report.pages_crawled, 2);
    assert!(collector.pages.iter().any(|p| p.url.ends_with("/public")));
    assert!(!collector.pages.iter().any(|p| p.url.contains("/private/")));
    drop(server);
}

#[test]
fn robots_txt_opt_out_crawls_disallowed_paths() {
    let mut routes: HashMap<String, String> = HashMap::new();
    routes.insert(
        "/robots.txt".to_string(),
        "User-agent: *\nDisallow: /private/\n".to_string(),
    );
    routes.insert(
        "/".to_string(),
        "<a href=\"/private/secret\">Secret</a><a href=\"/public\">Public</a>".to_string(),
    );
    routes.insert("/private/secret".to_string(), "<p>secret</p>".to_string());
    routes.insert("/public".to_string(), "<p>public</p>".to_string());
    let (port, server) = serve(
        move |path, _| match routes.get(path) {
            Some(body) => html(body),
            None => (404, vec![], "not found".to_string()),
        },
        16,
    );
    let mut collector = Collector {
        pages: vec![],
        errors: vec![],
    };
    let report = Crawler::new()
        .max_depth(2)
        .delay(Duration::from_millis(0))
        .respect_robots(false)
        .allow_private_hosts(true)
        .crawl(&base(port), &mut collector)
        .unwrap();
    assert_eq!(report.pages_crawled, 3);
    assert!(collector.pages.iter().any(|p| p.url.contains("/private/")));
    drop(server);
}

#[test]
fn meta_robots_nofollow_page_is_not_followed() {
    let mut routes: HashMap<String, String> = HashMap::new();
    routes.insert("/".to_string(), "<a href=\"/gated\">Gated</a>".to_string());
    routes.insert(
        "/gated".to_string(),
        "<meta name=\"robots\" content=\"nofollow\"><a href=\"/hidden\">Hidden</a>".to_string(),
    );
    routes.insert("/hidden".to_string(), "<p>hidden</p>".to_string());
    let (port, server) = serve(
        move |path, _| match routes.get(path) {
            Some(body) => html(body),
            None => (404, vec![], "not found".to_string()),
        },
        16,
    );
    let mut collector = Collector {
        pages: vec![],
        errors: vec![],
    };
    let report = Crawler::new()
        .max_depth(3)
        .delay(Duration::from_millis(0))
        .allow_private_hosts(true)
        .crawl(&base(port), &mut collector)
        .unwrap();
    assert_eq!(report.pages_crawled, 2);
    assert!(!collector.pages.iter().any(|p| p.url.ends_with("/hidden")));
    drop(server);
}

#[test]
fn basic_auth_is_sent() {
    // "user:pass" base64 is dXNlcjpwYXNz.
    let (port, server) = serve(
        |path, request| {
            if path == "/secret" {
                // reqwest writes header names lowercase; match the
                // name case-insensitively, the token exactly.
                let authed = request.lines().any(|l| {
                    l.to_ascii_lowercase().starts_with("authorization:")
                        && l.contains("dXNlcjpwYXNz")
                });
                if authed {
                    return html("<p>secret</p>");
                }
                return (401, vec![], "unauthorized".to_string());
            }
            html("<a href=\"/secret\">Secret</a>")
        },
        16,
    );
    let mut plain = Collector {
        pages: vec![],
        errors: vec![],
    };
    Crawler::new()
        .delay(Duration::from_millis(0))
        .allow_private_hosts(true)
        .crawl(&base(port), &mut plain)
        .unwrap();
    let secret = plain
        .pages
        .iter()
        .find(|p| p.url.ends_with("/secret"))
        .unwrap();
    assert_eq!(secret.status, 401);

    let mut authed = Collector {
        pages: vec![],
        errors: vec![],
    };
    Crawler::new()
        .delay(Duration::from_millis(0))
        .basic_auth("user", "pass")
        .allow_private_hosts(true)
        .crawl(&base(port), &mut authed)
        .unwrap();
    let secret = authed
        .pages
        .iter()
        .find(|p| p.url.ends_with("/secret"))
        .unwrap();
    assert_eq!(secret.status, 200);
    drop(server);
}

#[test]
fn custom_header_is_sent() {
    let (port, server) = serve(
        |_path, request| {
            let value = request
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("x-custom:"))
                .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
                .unwrap_or_default();
            html(&format!("<p>header was {value}</p>"))
        },
        16,
    );
    let mut collector = Collector {
        pages: vec![],
        errors: vec![],
    };
    Crawler::new()
        .delay(Duration::from_millis(0))
        .header("X-Custom", "hello-header")
        .allow_private_hosts(true)
        .crawl(&base(port), &mut collector)
        .unwrap();
    assert_eq!(collector.pages.len(), 1);
    assert!(collector.pages[0].body.contains("hello-header"));
    drop(server);
}

#[test]
fn redirect_to_unreachable_host_fails_when_private_hosts_allowed() {
    // With private hosts allowed the redirect is followed, and the
    // dead target fails the request. (The blocked case, where the
    // redirect is stopped, is covered by the redirect_allowed unit
    // test: it needs a public start host, which a local test cannot
    // provide.)
    let (port, server) = serve(
        |path, _| {
            if path == "/redir" {
                return (
                    302,
                    vec![("Location".to_string(), "http://127.0.0.1:9/x".to_string())],
                    String::new(),
                );
            }
            html("<a href=\"/redir\">Redirect</a>")
        },
        16,
    );
    let mut collector = Collector {
        pages: vec![],
        errors: vec![],
    };
    let report = Crawler::new()
        .delay(Duration::from_millis(0))
        .timeout(Duration::from_millis(500))
        .allow_private_hosts(true)
        .crawl(&base(port), &mut collector)
        .unwrap();
    assert_eq!(report.pages_crawled, 1); // only "/"
    assert_eq!(report.pages_failed, 1); // "/redir" -> dead target
    assert_eq!(collector.errors.len(), 1);
    drop(server);
}

#[test]
fn robots_txt_is_not_fetched_when_disabled() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_in_handler = Arc::clone(&hits);
    let (port, server) = serve(
        move |path, _| {
            if path == "/robots.txt" {
                hits_in_handler.fetch_add(1, Ordering::SeqCst);
                return (404, vec![], "not found".to_string());
            }
            html("<p>page</p>")
        },
        16,
    );
    let mut collector = Collector {
        pages: vec![],
        errors: vec![],
    };
    Crawler::new()
        .delay(Duration::from_millis(0))
        .respect_robots(false)
        .allow_private_hosts(true)
        .crawl(&base(port), &mut collector)
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    drop(server);
}

#[test]
fn time_limit_reports_when_the_last_request_overruns() {
    let (port, server) = serve(
        |path, _| {
            if path == "/slow" {
                thread::sleep(Duration::from_millis(400));
                return html("<p>slow</p>");
            }
            html("<a href=\"/slow\">Slow</a>")
        },
        16,
    );
    let mut collector = Collector {
        pages: vec![],
        errors: vec![],
    };
    let report = Crawler::new()
        .delay(Duration::from_millis(0))
        .time_limit_per_execution(Duration::from_millis(100))
        .allow_private_hosts(true)
        .crawl(&base(port), &mut collector)
        .unwrap();
    assert_eq!(report.pages_crawled, 2);
    assert_eq!(report.finish_reason, FinishReason::TimeLimitReached);
    drop(server);
}

#[test]
fn concurrent_crawl_over_a_real_server() {
    let mut routes: HashMap<String, String> = HashMap::new();
    routes.insert(
        "/".to_string(),
        "<a href=\"/a\">A</a><a href=\"/b\">B</a><a href=\"/c\">C</a><a href=\"/d\">D</a>"
            .to_string(),
    );
    for name in ["a", "b", "c", "d"] {
        routes.insert(format!("/{name}"), "<p>page</p>".to_string());
    }
    let (port, server) = serve(
        move |path, _| match routes.get(path) {
            Some(body) => html(body),
            None => (404, vec![], "not found".to_string()),
        },
        32,
    );
    let mut collector = Collector {
        pages: vec![],
        errors: vec![],
    };
    let report = Crawler::new()
        .delay(Duration::from_millis(0))
        .concurrency(4)
        .allow_private_hosts(true)
        .crawl(&base(port), &mut collector)
        .unwrap();
    assert_eq!(report.pages_crawled, 5);
    assert_eq!(report.pages_failed, 0);
    assert_eq!(collector.pages.len(), 5);
    drop(server);
}
