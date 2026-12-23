//! Group E security-audit PoCs (2026-12-23): each test failed
//! before its fix and stays as the regression test.

use rupirate_feed::{Enclosure, Feed, FeedFormat, FeedItem};

fn feed_with(item: FeedItem) -> Feed {
    let mut feed = Feed::new("t", "d", "https://example.com");
    feed.items.push(item);
    feed
}

#[test]
fn byte_cap_counts_author_enclosure_and_image_fields() {
    // validate() counted only id/title/link/summary/content/
    // categories: 100 items with a 1 MiB author each rendered a
    // ~100 MiB document past the stated 64 MiB bound.
    let mut feed = Feed::new("t", "d", "https://example.com");
    for i in 0..100 {
        feed.items.push(
            FeedItem::new(
                format!("https://example.com/{i}"),
                "x",
                format!("https://example.com/{i}"),
            )
            .author("A".repeat(1024 * 1024)),
        );
    }
    assert!(
        feed.render(FeedFormat::Rss).is_err(),
        "author fields bypassed MAX_FEED_BYTES"
    );

    // Same hole through enclosure URL and item image.
    let big = "https://example.com/".to_string() + &"a".repeat(70 * 1024 * 1024);
    let feed = feed_with(
        FeedItem::new("https://example.com/1", "x", "https://example.com/1")
            .enclosure(Enclosure::new(big, "audio/mpeg", 1)),
    );
    assert!(
        feed.render(FeedFormat::Rss).is_err(),
        "enclosure URL bypassed MAX_FEED_BYTES"
    );
}

#[test]
fn byte_cap_counts_xml_escape_expansion() {
    // 20 MiB of '&' is under the raw cap but escapes to ~100 MiB
    // of &amp; in the rendered document.
    let feed = feed_with(
        FeedItem::new("https://example.com/1", "x", "https://example.com/1")
            .content("&".repeat(20 * 1024 * 1024)),
    );
    assert!(
        feed.render(FeedFormat::Atom).is_err(),
        "escape expansion bypassed MAX_FEED_BYTES"
    );
}

#[test]
fn direct_format_renders_enforce_byte_cap() {
    // Each format repeats a field validate counts once, so a
    // 34 MiB field rendered a >64 MiB document; the direct
    // to_* renders had no final check (only render() did).
    let big = "a".repeat(34 * 1024 * 1024);
    // JSON: summary also as content_html fallback.
    let feed = feed_with(
        FeedItem::new("https://example.com/1", "x", "https://example.com/1").summary(big.clone()),
    );
    assert!(feed.to_json().is_err(), "to_json bypassed MAX_FEED_BYTES");
    // RSS: channel title repeated in the image block.
    let mut feed =
        Feed::new(big.clone(), "d", "https://example.com").image("https://example.com/i.png");
    feed.items.push(FeedItem::new(
        "https://example.com/1",
        "x",
        "https://example.com/1",
    ));
    assert!(feed.to_rss().is_err(), "to_rss bypassed MAX_FEED_BYTES");
    // Atom: feed URL as both self link and id.
    let mut feed =
        Feed::new("t", "d", "https://example.com").feed_url(format!("https://example.com/{big}"));
    feed.items.push(FeedItem::new(
        "https://example.com/1",
        "x",
        "https://example.com/1",
    ));
    assert!(feed.to_atom().is_err(), "to_atom bypassed MAX_FEED_BYTES");
}
