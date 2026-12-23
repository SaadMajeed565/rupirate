use rupirate_site_search::{Document, SiteSearch};
#[test]
fn protocol_relative_and_backslash_urls_neutralized() {
    let s = SiteSearch::new();
    s.index(Document::new(
        "1",
        "Rust",
        "rust body",
        "//evil.example/phish",
    ));
    s.index(Document::new(
        "2",
        "Rust",
        "rust body",
        r"\\evil.example\phish",
    ));
    s.index(Document::new(
        "3",
        "Rust",
        "rust body",
        "https://x.example/\"><svg>",
    ));
    for r in s.search("rust") {
        assert_eq!(r.document.url, "#", "{}", r.document.url);
    }
}
#[test]
fn huge_id_kind_extra_bounded() {
    let s = SiteSearch::new();
    let mut d = Document::new("i".repeat(100_000), "Rust", "rust body", "/x");
    d.kind = "k".repeat(100_000);
    d = d.extra("blob", "v".repeat(1_000_000));
    s.index(d);
    let r = &s.search("rust")[0];
    assert!(r.document.id.len() <= 1024 && r.document.kind.len() <= 256);
    assert!(serde_json::to_string(&r.document.extra).unwrap().len() <= 70_000);
}
#[test]
fn huge_query_not_fully_tokenized() {
    let s = SiteSearch::new();
    s.index(Document::new("1", "Rust", "rust body", "/x"));
    let q = "rust ".repeat(2_000_000);
    let t = std::time::Instant::now();
    assert_eq!(s.search(&q).len(), 1);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        t.elapsed()
    );
}

#[test]
fn ranking_materialization_is_capped() {
    let s = SiteSearch::new();
    for i in 0..10_050 {
        s.index(Document::new(
            format!("{i}"),
            "Rust",
            "rust body",
            format!("/p{i}"),
        ));
    }
    assert!(s.search_limited("rust", usize::MAX).len() <= 1000);
    assert!(s.search_paged("rust", 1, 10).total <= 10_000);
}
