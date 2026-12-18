//! Phase A hostile/DX tests.
use rupirate_robots_txt::{BuildError, RobotsTxt, RobotsTxtBuilder, RuleKind};

#[test]
fn builder_rejects_injection_and_bad_values() {
    // `#` would comment out the rest of the rendered line.
    assert!(matches!(
        RobotsTxtBuilder::new()
            .try_group("*")
            .unwrap()
            .try_disallow("/a #x"),
        Err(BuildError::InvalidValue { .. })
    ));
    assert!(RobotsTxtBuilder::new()
        .try_group("Bot\nDisallow: /x")
        .is_err());
    assert!(RobotsTxtBuilder::new().try_group("Bad Bot").is_err());
    assert!(RobotsTxtBuilder::new()
        .try_group("*")
        .unwrap()
        .try_disallow("admin")
        .is_err());
    assert!(RobotsTxtBuilder::new()
        .try_group("*")
        .unwrap()
        .try_allow("")
        .is_err());
    assert!(RobotsTxtBuilder::new()
        .try_group("*")
        .unwrap()
        .try_crawl_delay(-1.0)
        .is_err());
    assert!(RobotsTxtBuilder::new().try_sitemap("not a url").is_err());
    assert!(RobotsTxtBuilder::new()
        .try_sitemap("ftp://example.com/s.xml")
        .is_err());
    // Empty Disallow stays legal: it means allow everything.
    let text = RobotsTxtBuilder::new().group("*").disallow("").build();
    assert!(RobotsTxt::parse(&text).allows("/anything"));
}

#[test]
fn dot_segments_cannot_bypass_a_rule() {
    let robots = RobotsTxt::parse("User-agent: *\nDisallow: /admin\n");
    assert!(!robots.allows("/public/../admin"));
    assert!(!robots.allows("/public/%2e%2e/admin"));
    assert!(!robots.allows("https://example.com/public/../admin"));
    assert!(!robots.allows("https:example.com/admin"));
    assert!(robots.allows("/public/./page"));
    assert!(!RobotsTxt::parse("User-agent: *\nDisallow: /$\n").allows(""));
}

#[test]
fn check_reports_the_deciding_rule() {
    let robots = RobotsTxt::parse(
        "User-agent: *\nDisallow: /admin\nAllow: /admin/login\n\nHost: example.com\n",
    );
    let denied = robots.check("*", "/admin/panel");
    assert!(!denied.allowed);
    assert_eq!(denied.matched_rule.unwrap().kind, RuleKind::Disallow);
    let allowed = robots.check("*", "/admin/login");
    assert!(allowed.allowed);
    assert_eq!(allowed.matched_rule.unwrap().pattern, "/admin/login");
    assert!(robots.check("*", "/blog").matched_rule.is_none());
    assert!(robots.is_disallowed("*", "/admin/panel"));
    assert_eq!(robots.host(), Some("example.com"));
    assert_eq!(robots.agents(), ["*"]);
    assert_eq!(robots.groups()[0].rules.len(), 2);
    assert!(robots.group_for("GOOGLEBOT").is_none());
}

#[test]
fn crawl_delay_seconds_validates() {
    assert_eq!(
        RobotsTxt::parse("User-agent: *\nCrawl-delay: 1.5\n").crawl_delay_seconds(),
        Some(1.5)
    );
    assert_eq!(
        RobotsTxt::parse("User-agent: *\nCrawl-delay: -5\n").crawl_delay_seconds(),
        None
    );
    assert_eq!(
        RobotsTxt::parse("User-agent: *\nCrawl-delay: abc\n").crawl_delay_seconds(),
        None
    );
}

#[test]
fn strict_source_variants_refuse_the_other_kind() {
    assert!(RobotsTxt::try_read_from_url("/etc/passwd").is_err());
    assert!(RobotsTxt::try_read_from_file("https://example.com/robots.txt").is_err());
}

#[test]
fn builder_document_and_group_chaining() {
    let doc = RobotsTxt::builder()
        .group("*")
        .disallow("/admin")
        .group("Googlebot")
        .disallow("/nogooglebot/")
        .sitemap("https://example.com/sitemap.xml")
        .build_document();
    assert!(!doc.is_allowed("*", "/admin/x"));
    assert!(!doc.is_allowed("Googlebot", "/nogooglebot/x"));
    assert_eq!(doc.sitemaps().len(), 1);
    assert!(doc.content().contains("Disallow: /admin"));
}

#[test]
fn bom_and_percent_spellings_cannot_evade_rules() {
    use rupirate_robots_txt::RobotsTxt;
    let robots = RobotsTxt::parse("\u{feff}User-agent: *\nDisallow: /admin\n");
    assert!(!robots.is_allowed("*", "/admin/panel"));
    // %61 is 'a': encoded spelling of a disallowed path still matches,
    // and an encoded rule matches the plain spelling.
    assert!(!robots.is_allowed("*", "/%61dmin/panel"));
    let encoded = RobotsTxt::parse("User-agent: *\nDisallow: /%61dmin\n");
    assert!(!encoded.is_allowed("*", "/admin/panel"));
    // Reserved escapes stay encoded: %2F is not a separator.
    assert!(robots.is_allowed("*", "/public%2Fadmin"));
}

#[test]
fn meta_script_entities_and_repeated_tags() {
    use rupirate_robots_txt::RobotsMeta;
    // A meta string inside a script is text, not a directive.
    let meta =
        RobotsMeta::parse("<script>var x = '<meta name=\"robots\" content=\"noindex\">';</script>");
    assert!(meta.may_index());
    // Entities decode as a browser would read them.
    let meta = RobotsMeta::parse("<meta name=\"robots\" content=\"noindex&#44;nofollow\">");
    assert!(!meta.may_index());
    assert!(!meta.may_follow());
    // Standard meta names are not agents.
    let meta = RobotsMeta::parse("<meta name=\"viewport\" content=\"width=device-width\">");
    assert!(meta.agents().is_empty());
}

#[test]
fn header_directive_head_is_not_an_agent() {
    use rupirate_robots_txt::RobotsHeaders;
    let headers = RobotsHeaders::parse(["X-Robots-Tag: noindex: something"]);
    assert!(!headers.may_index());
}
