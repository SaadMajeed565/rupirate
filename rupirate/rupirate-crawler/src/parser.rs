//! URL parsers: extract URLs from a fetched page.
//!
//! The default parser is [`LinkUrlParser`], which reads links (and,
//! when asked, images, scripts, stylesheets and Open Graph images)
//! out of HTML. [`SitemapUrlParser`] reads `<loc>` entries out of
//! XML sitemaps. Parsing is regex based, not a full HTML parser: a
//! `>` inside an attribute value, or an unclosed `<a>` tag, is not
//! handled.

use crate::{ExtractedUrl, ResourceType};
use regex::Regex;
use std::sync::OnceLock;
use url::Url;

/// Most URLs one extraction returns. A 10 MiB body can carry
/// ~500k short links; extraction stops at this bound instead of
/// allocating without limit (the crawler's discovered-URL cap is
/// the same order of magnitude).
pub(crate) const MAX_EXTRACTED_URLS: usize = 100_000;

/// Extract URLs from a page body. `base_url` is the page's final
/// URL (after redirects); relative links resolve against it.
pub trait UrlParser: Send + Sync {
    /// Extract URLs from `html`, resolved against `base_url`.
    fn extract_urls(&self, html: &str, base_url: &str) -> Vec<ExtractedUrl>;
}

/// Read an attribute value out of a tag's attribute string.
/// Handles double-quoted, single-quoted and unquoted values.
pub(crate) fn attr_value(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut search_from = 0;
    loop {
        let idx = lower[search_from..].find(name)? + search_from;
        if idx > 0 {
            let prev = lower.as_bytes()[idx - 1];
            if prev.is_ascii_alphanumeric() || prev == b'-' || prev == b'_' || prev == b':' {
                search_from = idx + name.len();
                continue;
            }
        }
        let after = idx + name.len();
        let rest = attrs[after..].trim_start();
        if !rest.starts_with('=') {
            search_from = after;
            continue;
        }
        let value = rest[1..].trim_start();
        if value.is_empty() {
            return None;
        }
        let first = value.as_bytes()[0];
        if first == b'"' || first == b'\'' {
            let end = value[1..].find(first as char)?;
            return Some(value[1..1 + end].to_string());
        }
        let end = value
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(value.len());
        return Some(value[..end].to_string());
    }
}

fn tag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?is)<(a|link|img|script|meta|base)\b([^>]*)>"#).expect("tag regex is valid")
    })
}

fn close_anchor_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)</a\s*>").expect("close anchor regex is valid"))
}

fn strip_tags_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<[^>]*>").expect("strip tags regex is valid"))
}

fn loc_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<loc>\s*([^<]+?)\s*</loc>").expect("loc regex is valid"))
}

/// The simple `href` extractor, kept for callers that only need
/// link URLs as strings. Links with other schemes (`mailto:`,
/// `javascript:`, `tel:`), empty links and `#fragment` links are
/// ignored. Unlike [`LinkUrlParser`] this does not reject
/// `rel="nofollow"` links and does not capture link text.
pub fn extract_links(html: &str, base: &Url) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"(?i)href\s*=\s*["']([^"']+)["']"#).expect("the href regex is valid")
    });
    let mut links = Vec::new();
    for cap in re.captures_iter(html) {
        if links.len() >= MAX_EXTRACTED_URLS {
            break;
        }
        let raw = cap[1].trim();
        if raw.is_empty() || raw.starts_with('#') {
            continue;
        }
        if let Ok(url) = base.join(raw) {
            if matches!(url.scheme(), "http" | "https") {
                links.push(url.to_string());
            }
        }
    }
    links
}

/// Resolve `raw` against `base`, keeping only HTTP(S) URLs.
/// Returns `Ok(None)` for links that resolve but are not HTTP(S)
/// (they are skipped, not malformed), and `Err(reason)` when the
/// link cannot be resolved at all.
/// Decode the HTML entities that legitimately appear in attribute
/// values (`&amp;` above all: `?a=1&amp;b=2` is the URL
/// `?a=1&b=2`). Unknown entities are left as-is.
fn decode_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let tail = &rest[idx..];
        let decoded = [
            ("&amp;", "&"),
            ("&quot;", "\""),
            ("&#39;", "'"),
            ("&apos;", "'"),
            ("&lt;", "<"),
            ("&gt;", ">"),
        ]
        .iter()
        .find(|(entity, _)| tail.starts_with(entity));
        match decoded {
            Some((entity, replacement)) => {
                out.push_str(replacement);
                rest = &tail[entity.len()..];
            }
            None => {
                // Numeric character reference, decimal or hex.
                // Bound ';' scan (~12 chars): split_once over the
                // whole tail per '&#' is quadratic.
                let numeric = tail
                    .strip_prefix("&#")
                    .and_then(|t| {
                        let mut end = t.len().min(12);
                        while end > 0 && !t.is_char_boundary(end) {
                            end -= 1;
                        }
                        t[..end].split_once(';')
                    })
                    .and_then(|(digits, _)| {
                        let code = match digits.strip_prefix(['x', 'X']) {
                            Some(hex) => u32::from_str_radix(hex, 16).ok(),
                            None => digits.parse::<u32>().ok(),
                        }?;
                        char::from_u32(code)
                    });
                match numeric {
                    Some(ch) => {
                        out.push(ch);
                        rest = &tail[tail.find(';').unwrap() + 1..];
                    }
                    None => {
                        out.push('&');
                        rest = &tail[1..];
                    }
                }
            }
        }
    }
    out.push_str(rest);
    out
}

fn resolve_link(base: &Url, raw: &str) -> Result<Option<Url>, String> {
    let decoded = decode_entities(raw);
    let raw = decoded.trim();
    if raw.is_empty() {
        // An empty href is a valid same-page link in HTML, not a
        // malformed URL: skip it like other non-navigable schemes.
        return Ok(None);
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err("URL contains control characters".to_string());
    }
    let url = base.join(raw).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Ok(None);
    }
    let mut url = url;
    url.set_fragment(None);
    Ok(Some(url))
}

fn malformed(
    raw: &str,
    link_text: Option<String>,
    resource_type: ResourceType,
    reason: String,
) -> ExtractedUrl {
    ExtractedUrl {
        url: raw.to_string(),
        link_text,
        resource_type,
        malformed_reason: Some(reason),
    }
}

fn clean_link_text(inner: &str) -> Option<String> {
    // Cap before regex/collapse: overlapping anchor windows each
    // cleaning up to 64KiB amplifies work; output caps at 4000 chars.
    let mut end = inner.len().min(8 * 1024);
    while end > 0 && !inner.is_char_boundary(end) {
        end -= 1;
    }
    let inner = &inner[..end];
    let text = strip_tags_regex().replace_all(inner, "");
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let capped: String = collapsed.chars().take(4000).collect();
    Some(capped)
}

fn rel_contains(rel: Option<String>, word: &str) -> bool {
    rel.as_deref()
        .unwrap_or("")
        .split_whitespace()
        .any(|w| w.eq_ignore_ascii_case(word))
}

/// The default URL parser: links, images, scripts, stylesheets and
/// Open Graph images out of HTML. By default it extracts links only
/// and rejects `rel="nofollow"` links.
#[derive(Debug, Clone)]
pub struct LinkUrlParser {
    reject_nofollow: bool,
    resource_types: Vec<ResourceType>,
}

impl Default for LinkUrlParser {
    fn default() -> Self {
        Self::new()
    }
}

impl LinkUrlParser {
    /// Links only, `rel="nofollow"` links rejected.
    pub fn new() -> Self {
        Self {
            reject_nofollow: true,
            resource_types: vec![ResourceType::Link],
        }
    }

    /// Which resource types to extract. The default is
    /// `[ResourceType::Link]`.
    pub fn with_resource_types(mut self, resource_types: Vec<ResourceType>) -> Self {
        self.resource_types = resource_types;
        self
    }

    /// Whether `rel="nofollow"` links are dropped (default `true`).
    pub fn reject_nofollow(mut self, reject: bool) -> Self {
        self.reject_nofollow = reject;
        self
    }
}

impl UrlParser for LinkUrlParser {
    fn extract_urls(&self, html: &str, base_url: &str) -> Vec<ExtractedUrl> {
        let Ok(base) = Url::parse(base_url) else {
            return vec![];
        };
        let mut resource_base = base.clone();
        // All </a> positions, computed once: searching for the
        // close tag from each anchor is O(n^2) on a page of
        // unclosed anchors.
        let close_positions: Vec<usize> = close_anchor_regex()
            .find_iter(html)
            .map(|m| m.start())
            .collect();
        let mut out: Vec<ExtractedUrl> = Vec::new();
        let mut seen: std::collections::HashSet<(String, ResourceType)> =
            std::collections::HashSet::new();
        let push = |out: &mut Vec<ExtractedUrl>,
                    seen: &mut std::collections::HashSet<(String, ResourceType)>,
                    item: ExtractedUrl| {
            let key = (item.url.clone(), item.resource_type);
            if seen.insert(key) {
                out.push(item);
            }
        };

        for cap in tag_regex().captures_iter(html) {
            if out.len() >= MAX_EXTRACTED_URLS {
                break;
            }
            let tag = cap[1].to_ascii_lowercase();
            let attrs = &cap[2];
            match tag.as_str() {
                "base" => {
                    if let Some(href) = attr_value(attrs, "href") {
                        if let Ok(resolved) = base.join(href.trim()) {
                            if matches!(resolved.scheme(), "http" | "https") {
                                resource_base = resolved;
                            }
                        }
                    }
                }
                "a" => {
                    if !self.resource_types.contains(&ResourceType::Link) {
                        continue;
                    }
                    let Some(href) = attr_value(attrs, "href") else {
                        continue;
                    };
                    let rel = attr_value(attrs, "rel");
                    if self.reject_nofollow && rel_contains(rel, "nofollow") {
                        continue;
                    }
                    // Link text is the text up to the matching
                    // </a>. An unclosed <a> still yields its URL,
                    // just without link text.
                    let after_open = cap.get(0).unwrap().end();
                    // Search for </a> in a bounded window only:
                    // scanning to end-of-body per anchor is O(n^2)
                    // on a page of unclosed anchors (30k of them
                    // took minutes). Link text is capped at 4000
                    // chars anyway; a close tag past the window
                    // just means no link text.
                    const LINK_TEXT_WINDOW: usize = 64 * 1024;
                    let close_idx = close_positions.partition_point(|pos| *pos < after_open);
                    let link_text = match close_positions.get(close_idx) {
                        Some(close) if *close - after_open <= LINK_TEXT_WINDOW => {
                            clean_link_text(&html[after_open..*close])
                        }
                        _ => None,
                    };
                    match resolve_link(&resource_base, &href) {
                        Ok(Some(url)) => push(
                            &mut out,
                            &mut seen,
                            ExtractedUrl {
                                url: url.to_string(),
                                link_text,
                                resource_type: ResourceType::Link,
                                malformed_reason: None,
                            },
                        ),
                        Ok(None) => {}
                        Err(reason) => push(
                            &mut out,
                            &mut seen,
                            malformed(&href, link_text, ResourceType::Link, reason),
                        ),
                    }
                }
                "link" => {
                    let Some(href) = attr_value(attrs, "href") else {
                        continue;
                    };
                    let rel = attr_value(attrs, "rel");
                    let kind = attr_value(attrs, "type");
                    let as_attr = attr_value(attrs, "as");
                    let has_hreflang = attr_value(attrs, "hreflang").is_some();
                    let resource_type = if rel_contains(rel.clone(), "stylesheet")
                        || kind
                            .as_deref()
                            .map(|k| k.eq_ignore_ascii_case("text/css"))
                            .unwrap_or(false)
                        || as_attr
                            .as_deref()
                            .map(|a| a.eq_ignore_ascii_case("style"))
                            .unwrap_or(false)
                    {
                        Some(ResourceType::Stylesheet)
                    } else if rel_contains(rel.clone(), "modulepreload") {
                        Some(ResourceType::Script)
                    } else if rel_contains(rel.clone(), "next")
                        || rel_contains(rel.clone(), "prev")
                        || has_hreflang
                    {
                        Some(ResourceType::Link)
                    } else {
                        None
                    };
                    let Some(resource_type) = resource_type else {
                        continue;
                    };
                    if !self.resource_types.contains(&resource_type) {
                        continue;
                    }
                    if resource_type == ResourceType::Link
                        && self.reject_nofollow
                        && rel_contains(rel, "nofollow")
                    {
                        continue;
                    }
                    match resolve_link(&resource_base, &href) {
                        Ok(Some(url)) => push(
                            &mut out,
                            &mut seen,
                            ExtractedUrl {
                                url: url.to_string(),
                                link_text: None,
                                resource_type,
                                malformed_reason: None,
                            },
                        ),
                        Ok(None) => {}
                        Err(reason) => push(
                            &mut out,
                            &mut seen,
                            malformed(&href, None, resource_type, reason),
                        ),
                    }
                }
                "img" => {
                    if !self.resource_types.contains(&ResourceType::Image) {
                        continue;
                    }
                    // `src` (or lazy-load `data-src`) plus every
                    // `srcset` candidate URL.
                    let mut candidates: Vec<String> = Vec::new();
                    if let Some(src) =
                        attr_value(attrs, "src").or_else(|| attr_value(attrs, "data-src"))
                    {
                        candidates.push(src);
                    }
                    if let Some(srcset) = attr_value(attrs, "srcset") {
                        for entry in srcset.split(',') {
                            if let Some(url) = entry.split_whitespace().next() {
                                candidates.push(url.to_string());
                            }
                        }
                    }
                    for src in candidates {
                        match resolve_link(&resource_base, &src) {
                            Ok(Some(url)) => push(
                                &mut out,
                                &mut seen,
                                ExtractedUrl {
                                    url: url.to_string(),
                                    link_text: None,
                                    resource_type: ResourceType::Image,
                                    malformed_reason: None,
                                },
                            ),
                            Ok(None) => {}
                            Err(reason) => push(
                                &mut out,
                                &mut seen,
                                malformed(&src, None, ResourceType::Image, reason),
                            ),
                        }
                    }
                }
                "script" => {
                    if !self.resource_types.contains(&ResourceType::Script) {
                        continue;
                    }
                    let Some(src) = attr_value(attrs, "src") else {
                        continue;
                    };
                    match resolve_link(&resource_base, &src) {
                        Ok(Some(url)) => push(
                            &mut out,
                            &mut seen,
                            ExtractedUrl {
                                url: url.to_string(),
                                link_text: None,
                                resource_type: ResourceType::Script,
                                malformed_reason: None,
                            },
                        ),
                        Ok(None) => {}
                        Err(reason) => push(
                            &mut out,
                            &mut seen,
                            malformed(&src, None, ResourceType::Script, reason),
                        ),
                    }
                }
                "meta" => {
                    if !self.resource_types.contains(&ResourceType::OpenGraphImage) {
                        continue;
                    }
                    let property = attr_value(attrs, "property");
                    let is_image = property
                        .as_deref()
                        .map(|p| {
                            p.eq_ignore_ascii_case("og:image")
                                || p.eq_ignore_ascii_case("twitter:image")
                        })
                        .unwrap_or(false);
                    if !is_image {
                        continue;
                    }
                    let Some(content) = attr_value(attrs, "content") else {
                        continue;
                    };
                    match resolve_link(&resource_base, &content) {
                        Ok(Some(url)) => push(
                            &mut out,
                            &mut seen,
                            ExtractedUrl {
                                url: url.to_string(),
                                link_text: None,
                                resource_type: ResourceType::OpenGraphImage,
                                malformed_reason: None,
                            },
                        ),
                        Ok(None) => {}
                        Err(reason) => push(
                            &mut out,
                            &mut seen,
                            malformed(&content, None, ResourceType::OpenGraphImage, reason),
                        ),
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// Extract `<loc>` entries from an XML sitemap (`<urlset>` or
/// `<sitemapindex>`). Entries resolve against `base_url`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SitemapUrlParser;

impl SitemapUrlParser {
    /// A sitemap parser.
    pub fn new() -> Self {
        Self
    }
}

impl UrlParser for SitemapUrlParser {
    fn extract_urls(&self, xml: &str, base_url: &str) -> Vec<ExtractedUrl> {
        let Ok(base) = Url::parse(base_url) else {
            return vec![];
        };
        let mut out = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for cap in loc_regex().captures_iter(xml) {
            if out.len() >= MAX_EXTRACTED_URLS {
                break;
            }
            let raw = cap[1].trim();
            if raw.is_empty() {
                continue;
            }
            match resolve_link(&base, raw) {
                Ok(Some(url)) => {
                    if seen.insert(url.to_string()) {
                        out.push(ExtractedUrl {
                            url: url.to_string(),
                            link_text: None,
                            resource_type: ResourceType::Link,
                            malformed_reason: None,
                        });
                    }
                }
                Ok(None) => {}
                Err(reason) => {
                    if seen.insert(raw.to_string()) {
                        out.push(malformed(raw, None, ResourceType::Link, reason));
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://example.com/docs/page.html").unwrap()
    }

    #[test]
    fn entity_scan_and_link_text_are_bounded() {
        // No ';' anywhere: unbounded split_once per '&#' is quadratic.
        let raw = "&#".repeat(20_000);
        let t = std::time::Instant::now();
        assert_eq!(decode_entities(&raw), raw);
        assert!(
            t.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(decode_entities("&#38;"), "&");
        // Link text is cleaned from a bounded prefix only.
        let inner = format!("{}TAILMARKER", "x ".repeat(10_000));
        let cleaned = clean_link_text(&inner).unwrap();
        assert!(!cleaned.contains("TAILMARKER"));
        assert!(cleaned.chars().count() <= 4000);
    }

    #[test]
    fn link_parser_keeps_unclosed_anchors() {
        let parser = LinkUrlParser::new();
        let urls = parser.extract_urls("<a href=\"/a\">A", base().as_str());
        assert_eq!(urls.len(), 1);
        assert_eq!(urls[0].url, "https://example.com/a");
        assert_eq!(urls[0].link_text, None);
    }

    #[test]
    fn link_parser_extracts_links_with_text() {
        let parser = LinkUrlParser::new();
        let html = r#"<a href="/about">About <b>us</b></a><a href="next.html">Next</a>"#;
        let urls = parser.extract_urls(html, base().as_str());
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0].url, "https://example.com/about");
        assert_eq!(urls[0].link_text.as_deref(), Some("About us"));
        assert_eq!(urls[0].resource_type, ResourceType::Link);
        assert_eq!(urls[1].url, "https://example.com/docs/next.html");
    }

    #[test]
    fn link_parser_rejects_nofollow_and_non_http() {
        let parser = LinkUrlParser::new();
        let html = r##"<a href="/a" rel="nofollow">A</a><a href="/b">B</a><a href="mailto:x@y.z">M</a><a href="#frag">F</a>"##;
        let urls = parser.extract_urls(html, base().as_str());
        assert_eq!(
            urls.iter().map(|u| u.url.as_str()).collect::<Vec<_>>(),
            vec![
                "https://example.com/b",
                "https://example.com/docs/page.html"
            ]
        );
        // nofollow off: the nofollow link comes back.
        let parser = LinkUrlParser::new().reject_nofollow(false);
        let urls = parser.extract_urls(html, base().as_str());
        assert_eq!(urls.len(), 3);
    }

    #[test]
    fn link_parser_extracts_resources_and_og_images() {
        let parser = LinkUrlParser::new().with_resource_types(vec![
            ResourceType::Link,
            ResourceType::Image,
            ResourceType::Script,
            ResourceType::Stylesheet,
            ResourceType::OpenGraphImage,
        ]);
        let html = r#"
            <img src="/pic.png" alt="pic">
            <img data-src="/lazy.png">
            <script src="/app.js"></script>
            <link rel="stylesheet" href="/style.css">
            <meta property="og:image" content="/og.png">
            <meta property="twitter:image" content="https://cdn.example.com/t.png">
            <a href="/page">Page</a>
        "#;
        let urls = parser.extract_urls(html, base().as_str());
        let kinds: Vec<(ResourceType, &str)> = urls
            .iter()
            .map(|u| (u.resource_type, u.url.as_str()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (ResourceType::Image, "https://example.com/pic.png"),
                (ResourceType::Image, "https://example.com/lazy.png"),
                (ResourceType::Script, "https://example.com/app.js"),
                (ResourceType::Stylesheet, "https://example.com/style.css"),
                (ResourceType::OpenGraphImage, "https://example.com/og.png"),
                (
                    ResourceType::OpenGraphImage,
                    "https://cdn.example.com/t.png"
                ),
                (ResourceType::Link, "https://example.com/page"),
            ]
        );
    }

    #[test]
    fn link_parser_honours_base_href_for_resources_and_links() {
        let parser =
            LinkUrlParser::new().with_resource_types(vec![ResourceType::Image, ResourceType::Link]);
        let html = r#"<base href="https://cdn.example.com/assets/"><img src="pic.png"><a href="page.html">P</a>"#;
        let urls = parser.extract_urls(html, base().as_str());
        assert_eq!(urls[0].url, "https://cdn.example.com/assets/pic.png");
        // Per the HTML spec, <base> sets the base URL for every
        // relative URL in the document, links included.
        assert_eq!(urls[1].url, "https://cdn.example.com/assets/page.html");
    }

    #[test]
    fn link_parser_deduplicates_and_flags_malformed() {
        let parser = LinkUrlParser::new();
        let html = "<a href=\"/a\">A</a><a href=\"/a\">A again</a><a href=\"http://exa mple.com/\">bad</a>";
        let urls = parser.extract_urls(html, base().as_str());
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0].url, "https://example.com/a");
        assert!(urls[1].malformed_reason.is_some());
        assert_eq!(urls[1].url, "http://exa mple.com/");
    }

    #[test]
    fn sitemap_parser_reads_loc_entries() {
        let parser = SitemapUrlParser::new();
        let xml = r#"<?xml version="1.0"?>
            <urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
              <url><loc>https://example.com/a</loc></url>
              <url><loc>/b</loc></url>
              <url><loc>https://example.com/a</loc></url>
            </urlset>"#;
        let urls = parser.extract_urls(xml, "https://example.com/sitemap.xml");
        assert_eq!(
            urls.iter().map(|u| u.url.as_str()).collect::<Vec<_>>(),
            vec!["https://example.com/a", "https://example.com/b"]
        );
    }

    #[test]
    fn extract_links_keeps_its_old_behaviour() {
        let links = extract_links(
            "<a href=\"/about\">About</a><a href=\"next.html\">Next</a><a href=\"https://other.com/x\">Other</a><a href=\"mailto:a@b.com\">Mail</a><a href=\"javascript:void(0)\">JS</a><a href=\"#section\">Anchor</a>",
            &base(),
        );
        assert_eq!(
            links,
            vec![
                "https://example.com/about",
                "https://example.com/docs/next.html",
                "https://other.com/x",
            ]
        );
    }

    #[test]
    fn attr_value_handles_quoting_styles() {
        assert_eq!(
            attr_value(r#"href="/a" rel='nofollow'"#, "href").as_deref(),
            Some("/a")
        );
        assert_eq!(
            attr_value(r#"href=/a rel=nofollow"#, "href").as_deref(),
            Some("/a")
        );
        assert_eq!(
            attr_value(r#"data-href="/nope" href="/yes""#, "href").as_deref(),
            Some("/yes")
        );
        assert_eq!(attr_value(r#"href"#, "href"), None);
        assert_eq!(attr_value("", "href"), None);
    }
}
