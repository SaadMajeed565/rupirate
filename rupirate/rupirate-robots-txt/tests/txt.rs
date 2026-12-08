//! Integration tests for loading robots.txt from files and for the
//! builder's public surface. No network is used here.
use rupirate_robots_txt::{RobotsTxt, RobotsTxtBuilder};
use std::io::Write;

fn temp_file(name: &str, contents: &[u8]) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(name);
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(contents).unwrap();
    path
}

#[test]
fn read_from_local_file() {
    let path = temp_file(
        "rupirate-robots-txt-read.txt",
        b"User-agent: *\nDisallow: /admin\nCrawl-delay: 1.5\n",
    );
    let robots = RobotsTxt::read_from(path.to_str().unwrap());
    assert!(!robots.is_allowed("*", "/admin/page"));
    assert_eq!(robots.crawl_delay(), Some("1.5"));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn read_from_missing_file_allows_everything() {
    let robots = RobotsTxt::read_from("/no/such/file/robots.txt");
    assert!(robots.is_allowed("*", "/anything"));
    assert!(robots.allows("https://example.com/anything"));
}

#[test]
fn try_read_from_missing_file_errors() {
    assert!(RobotsTxt::try_read_from("/no/such/file/robots.txt").is_err());
}

#[test]
fn try_read_from_non_utf8_file_errors() {
    let path = temp_file("rupirate-robots-txt-binary.txt", &[0xff, 0xfe, b'x']);
    assert!(RobotsTxt::try_read_from(path.to_str().unwrap()).is_err());
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn try_read_from_oversized_file_errors() {
    // One byte over the 500 KiB cap.
    let mut contents = vec![b'#'; 512_001];
    contents[0] = b'U';
    let path = temp_file("rupirate-robots-txt-huge.txt", &contents);
    let err = RobotsTxt::try_read_from(path.to_str().unwrap()).unwrap_err();
    assert!(err.to_string().contains("512000"));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn read_from_oversized_file_fails_open() {
    let contents = vec![b'#'; 512_001];
    let path = temp_file("rupirate-robots-txt-huge2.txt", &contents);
    let robots = RobotsTxt::read_from(path.to_str().unwrap());
    assert!(robots.is_allowed("*", "/anything"));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn builder_builds_a_parseable_document() {
    let text = RobotsTxtBuilder::new()
        .group("*")
        .disallow("/admin")
        .disallow("/api")
        .allow("/blog")
        .crawl_delay(10.0)
        .done()
        .group("Googlebot")
        .disallow("/nogooglebot/")
        .done()
        .sitemap("https://example.com/sitemap.xml")
        .build();
    let robots = RobotsTxt::parse(&text);
    assert!(!robots.is_allowed("*", "/admin/dashboard"));
    assert!(!robots.is_allowed("*", "/api/users"));
    assert!(robots.is_allowed("*", "/blog/post"));
    assert_eq!(robots.crawl_delay(), Some("10"));
    assert!(!robots.is_allowed("Googlebot", "/nogooglebot/page"));
    assert!(robots.is_allowed("Googlebot", "/admin/dashboard"));
    assert_eq!(robots.sitemaps().len(), 1);
}

#[test]
fn google_style_document_behaves() {
    // A realistic document in the style Google documents.
    let robots = RobotsTxt::parse(
        "User-agent: *\nDisallow: /search\nAllow: /search/about\nDisallow: /*?*\nAllow: /*?hl=\nSitemap: https://example.com/sitemap.xml\n",
    );
    assert!(!robots.allows("https://example.com/search/results"));
    assert!(robots.allows("https://example.com/search/about"));
    assert!(!robots.allows("https://example.com/page?x=1"));
    assert!(robots.allows("https://example.com/page?hl=en"));
    assert_eq!(
        robots.sitemaps(),
        ["https://example.com/sitemap.xml".to_string()]
    );
}
