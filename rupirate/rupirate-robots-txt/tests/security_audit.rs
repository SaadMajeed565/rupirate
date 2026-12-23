use rupirate_robots_txt::RobotsTxt;
#[test]
fn strict_url_refuses_private_literal() {
    let e = RobotsTxt::try_read_from_url("http://127.0.0.1:9/robots.txt").unwrap_err();
    assert!(
        e.to_string().contains("private") || e.to_string().contains("blocked"),
        "{e}"
    );
    let e = RobotsTxt::try_read_from_url("http://[::ffff:127.0.0.1]/robots.txt").unwrap_err();
    assert!(
        e.to_string().contains("private") || e.to_string().contains("blocked"),
        "{e}"
    );
    let e = RobotsTxt::try_read_from_url("http://169.254.169.254/latest/meta-data/").unwrap_err();
    assert!(
        e.to_string().contains("private") || e.to_string().contains("blocked"),
        "{e}"
    );
}

#[test]
fn parse_amplification_is_capped() {
    // 2000 agent groups sharing one long rule: cloned into each.
    let mut src = String::new();
    for i in 0..2000 {
        src.push_str(&format!("User-agent: bot{i}\n"));
    }
    src.push_str(&format!("Disallow: /{}\n", "a".repeat(2000)));
    let robots = RobotsTxt::parse(&src);
    assert!(robots.agents().len() <= 1000, "{}", robots.agents().len());
    let total: usize = robots.groups().iter().map(|g| g.rules.len()).sum();
    assert!(total <= 1000, "{total}");
    // Direct parse source cap.
    let big = format!("User-agent: *\nDisallow: /x\n{}", "#".repeat(600_000));
    assert!(RobotsTxt::parse(&big).content().len() <= 512_000);
    // Over-long pattern dropped, normal rule kept.
    let robots = RobotsTxt::parse(&format!(
        "User-agent: *\nDisallow: /{}\nDisallow: /admin\n",
        "a".repeat(3000)
    ));
    assert!(!robots.is_allowed("*", "/admin"));
    assert_eq!(robots.groups()[0].rules.len(), 1);
}

#[test]
fn crawl_delay_has_upper_bound() {
    assert_eq!(
        RobotsTxt::parse("User-agent: *\nCrawl-delay: 999999999\n").crawl_delay_seconds(),
        None
    );
    assert_eq!(
        RobotsTxt::parse("User-agent: *\nCrawl-delay: 86400\n").crawl_delay_seconds(),
        Some(86400.0)
    );
}

#[test]
fn meta_raw_text_prefix_confusion() {
    use rupirate_robots_txt::RobotsMeta;
    // <scriptx> is not a script: the meta after it still counts.
    let meta = RobotsMeta::parse("<scriptx><meta name=\"robots\" content=\"noindex\"></scriptx>");
    assert!(!meta.may_index());
    // Real script content still ignored, and many meta tags with no
    // comment/raw needle present stay fast (single pass).
    let mut html = String::from("<script><meta name=\"robots\" content=\"noindex\"></script>");
    for _ in 0..3_000 {
        html.push_str("<meta name=\"description\" content=\"x\">");
    }
    let t = std::time::Instant::now();
    let meta = RobotsMeta::parse(&html);
    assert!(meta.may_index());
    assert!(
        t.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn ssrf_special_ranges_blocked() {
    for url in [
        "http://[2002:7f00:1::]/robots.txt",
        "http://[2001:10::1]/robots.txt",
        "http://[2001:20::1]/robots.txt",
        "http://[3fff::1]/robots.txt",
        "http://192.88.99.1/robots.txt",
    ] {
        assert!(RobotsTxt::try_read_from_url(url).is_err(), "{url}");
    }
}
