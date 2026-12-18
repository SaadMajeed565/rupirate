//! Integration tests for the `Robots` page checker. The checker is
//! exercised against local files only; the live test at the bottom is
//! ignored by default because it needs network access.
use rupirate_robots_txt::{Robots, RobotsTxt};
use std::io::Write;

fn temp_html(name: &str, contents: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(name);
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(contents.as_bytes()).unwrap();
    path
}

#[test]
fn may_index_with_local_txt_and_page() {
    let txt = RobotsTxt::parse("User-agent: *\nDisallow: /admin\n");
    let page = temp_html(
        "rupirate-robots-txt-page.html",
        "<html><head><title>Hi</title></head><body>hello</body></html>",
    );
    let robots = Robots::new().with_txt(txt).allow_local_files(true);
    assert!(robots.may_index(page.to_str().unwrap()).unwrap());
    assert!(robots.may_follow_on(page.to_str().unwrap()).unwrap());
    std::fs::remove_file(&page).unwrap();
}

#[test]
fn may_index_short_circuits_on_robots_txt_denial() {
    // The page is unreadable, but robots.txt denies first, so no page
    // request happens and the answer is false without an error.
    let txt = RobotsTxt::parse("User-agent: *\nDisallow: /\n");
    let robots = Robots::new().with_txt(txt).allow_local_files(true);
    assert!(!robots.may_index("/no/such/page.html").unwrap());
    // Without the opt-in, a local path is refused before any read.
    let strict = Robots::new().with_txt(RobotsTxt::parse("User-agent: *\nDisallow:\n"));
    assert!(strict.may_index("/etc/passwd").is_err());
    assert!(strict.may_follow_on("/etc/passwd").is_err());
}

#[test]
fn may_index_honours_a_noindex_meta_tag() {
    let txt = RobotsTxt::parse("User-agent: *\nDisallow:\n");
    let page = temp_html(
        "rupirate-robots-txt-noindex.html",
        "<html><head><meta name=\"robots\" content=\"noindex\"></head></html>",
    );
    let robots = Robots::new().with_txt(txt).allow_local_files(true);
    assert!(!robots.may_index(page.to_str().unwrap()).unwrap());
    // may_follow_on only checks the meta tag's nofollow, not noindex.
    assert!(robots.may_follow_on(page.to_str().unwrap()).unwrap());
    std::fs::remove_file(&page).unwrap();
}

#[test]
fn may_index_for_overrides_the_rule_agent_only() {
    let page = temp_html(
        "rupirate-robots-txt-agent.html",
        "<html><head><title>Hi</title></head></html>",
    );
    // Deny this exact page path for Googlebot only.
    let txt = RobotsTxt::parse(&format!(
        "User-agent: Googlebot\nDisallow: {}\n\nUser-agent: *\nDisallow:\n",
        page.to_str().unwrap()
    ));
    let robots = Robots::new().with_txt(txt).allow_local_files(true);
    assert!(!robots
        .may_index_for(page.to_str().unwrap(), "Googlebot")
        .unwrap());
    assert!(robots
        .may_index_for(page.to_str().unwrap(), "Bingbot")
        .unwrap());
    std::fs::remove_file(&page).unwrap();
}

#[test]
fn unreadable_page_errors() {
    let txt = RobotsTxt::parse("User-agent: *\nDisallow:\n");
    let robots = Robots::new().with_txt(txt).allow_local_files(true);
    assert!(robots.may_index("/no/such/page.html").is_err());
    assert!(robots.may_follow_on("/no/such/page.html").is_err());
}

#[test]
fn invalid_discovery_url_errors() {
    let robots = Robots::new();
    assert!(robots.may_index("not a url at all ::").is_err());
}

#[test]
#[ignore = "needs network access to example.com"]
fn live_example_com_allows_indexing() {
    // example.com has no robots.txt (404, treated as empty) and no
    // noindex meta tag, so indexing is allowed.
    let robots = Robots::new();
    assert!(robots.may_index("https://example.com/").unwrap());
}
