use rupirate_markdown::{Markdown, MarkdownOptions};
#[test]
fn front_matter_deep_nesting_does_not_crash() {
    let depth = 50_000;
    let input = format!(
        "---\nx: {}{}\n---\nbody",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    let _ = Markdown::default().render_document(&input);
}
#[test]
fn autolink_many_closers_is_not_quadratic() {
    let input = format!("https://example.com{}", ")".repeat(200_000));
    let t = std::time::Instant::now();
    let _ = Markdown::default().render(&input);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        t.elapsed()
    );
}
#[test]
fn to_text_respects_input_cap() {
    let md = Markdown::new(MarkdownOptions::default().max_input_bytes(100));
    assert!(md.to_text(&"word ".repeat(10_000)).len() <= 200);
}

#[test]
fn autolink_email_scan_is_bounded() {
    let input = "word ".repeat(30_000);
    let t = std::time::Instant::now();
    let _ = Markdown::default().render(&input);
    assert!(
        t.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        t.elapsed()
    );
}
#[test]
fn to_text_leading_blank_lines() {
    let input = format!("{}hello", "- \n".repeat(20_000));
    let t = std::time::Instant::now();
    let text = Markdown::default().to_text(&input);
    assert!(text.ends_with("hello"), "{text:?}");
    assert!(
        t.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        t.elapsed()
    );
}
