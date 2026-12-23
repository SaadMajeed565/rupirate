//! Group E security-audit PoCs (2026-12-23): each test failed
//! before its fix and stays as the regression test.

use std::time::Duration;

use rupirate_crawler::{
    Crawler, CrawlerError, LinkUrlParser, Observer, Page, RobotsRules, UrlParser,
};

struct Noop;
impl Observer for Noop {
    fn on_page(&mut self, _page: &Page) {}
}

#[test]
fn embedded_ipv4_ssrf_forms_are_blocked() {
    // NAT64 / 6to4 / Teredo / ORCHID / SRv6 / benchmarking forms
    // embedding or naming non-public destinations passed the guard
    // (medialibrary's copy of this check already blocked them).
    for url in [
        "http://[64:ff9b::a9fe:a9fe]/",   // NAT64 -> 169.254.169.254
        "http://[64:ff9b:1::a9fe:a9fe]/", // local-use NAT64
        "http://[2002:7f00:1::]/",        // 6to4 -> 127.0.0.1
        "http://[2001:0:7f00:1::]/",      // Teredo server 127.0.0.1
        "http://[2001:10::1]/",           // ORCHID
        "http://[2001:20::1]/",           // ORCHIDv2
        "http://[5f00::1]/",              // SRv6 SID
        "http://[2001:2:1::1]/",          // benchmarking 2001:2::/48
    ] {
        let mut observer = Noop;
        let result = Crawler::new()
            .timeout(Duration::from_millis(200))
            .delay(Duration::ZERO)
            .crawl(url, &mut observer);
        assert!(
            matches!(result, Err(CrawlerError::BlockedHost(_))),
            "{url} was not blocked: {result:?}"
        );
    }
}

#[test]
fn errors_never_echo_url_credentials() {
    // Invalid start URL: the error carried the raw input, password
    // included.
    let mut observer = Noop;
    let result = Crawler::new().crawl("https://user:hunter2@exa mple.com/", &mut observer);
    let message = format!("{:?}", result.unwrap_err());
    assert!(
        !message.contains("hunter2"),
        "start-url error leaked credentials: {message}"
    );

    // Invalid proxy URL: same leak through InvalidConfiguration.
    let mut observer = Noop;
    let result = Crawler::new()
        .proxy("http://user:hunter2@exa mple.com:8080")
        .crawl("https://example.com/", &mut observer);
    let message = format!("{:?}", result.unwrap_err());
    assert!(
        !message.contains("hunter2"),
        "proxy error leaked credentials: {message}"
    );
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
fn link_parser_unclosed_anchors_are_not_quadratic() {
    // Each anchor searched for </a> through the rest of the body:
    // 30k unclosed anchors made extraction O(n^2).
    let mut html = String::new();
    for i in 0..30_000 {
        html.push_str(&format!("<a href=\"/p{i}\">x"));
    }
    let started = std::time::Instant::now();
    let links = LinkUrlParser::new().extract_urls(&html, "https://example.com/");
    assert_eq!(links.len(), 30_000);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "30k unclosed anchors took {:?}",
        started.elapsed()
    );
}

#[test]
fn link_parser_extraction_is_capped() {
    // A 10 MiB body can carry ~500k short links; extraction must
    // stop at a bounded count instead of allocating without limit.
    let mut html = String::new();
    for i in 0..150_000 {
        html.push_str(&format!("<a href=\"/p{i}\">x</a>"));
    }
    let links = LinkUrlParser::new().extract_urls(&html, "https://example.com/");
    assert!(
        links.len() <= 100_000,
        "extracted {} links without a cap",
        links.len()
    );
}

#[test]
fn page_links_and_malformed_errors_never_carry_credentials() {
    use rupirate_crawler::FakeResponse;
    use std::collections::HashMap;

    struct Capture {
        pages: Vec<Page>,
        errors: Vec<String>,
    }
    impl Observer for Capture {
        fn on_page(&mut self, page: &Page) {
            self.pages.push(page.clone());
        }
        fn on_error(&mut self, url: &str, error: &CrawlerError) {
            self.errors.push(format!("{url} {error:?}"));
        }
    }

    let mut pages = HashMap::new();
    pages.insert(
        "https://example.com/".into(),
        FakeResponse::html(
            "<a href=\"https://user:hunter2@example.com/private\">x</a>\
             <a href=\"https://user:hunter2@example.com/\u{1}bad\">y</a>",
        ),
    );
    pages.insert(
        "https://example.com/private".into(),
        FakeResponse::html("<p>hi</p>"),
    );
    let mut capture = Capture {
        pages: Vec::new(),
        errors: Vec::new(),
    };
    Crawler::new()
        .fake(pages)
        .delay(Duration::ZERO)
        .crawl("https://example.com/", &mut capture)
        .unwrap();
    for page in &capture.pages {
        assert!(!page.url.contains("hunter2"), "{}", page.url);
        for link in &page.links {
            assert!(!link.contains("hunter2"), "page link leaked: {link}");
        }
    }
    for error in &capture.errors {
        assert!(!error.contains("hunter2"), "error leaked: {error}");
    }
}
