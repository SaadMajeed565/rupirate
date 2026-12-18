//! Hostile Markdown: XSS vectors, URL obfuscation, attribute
//! injection, and raw-HTML attacks. Under the default policy none
//! of these may produce executable markup.

use rupirate_markdown::{Markdown, MarkdownOptions, Sanitizer};

fn render(input: &str) -> String {
    Markdown::default().render(input)
}

fn assert_no_executable(html: &str) {
    let lower = html.to_ascii_lowercase();
    for needle in [
        "<script", "<iframe", "<svg", "<math", "<form", "<object", "<embed",
    ] {
        assert!(!lower.contains(needle), "{needle} survived in: {html}");
    }
    // Inside real tags (escaped text has no angle brackets), no
    // event handlers and no dangerous URL schemes.
    let mut rest = lower.as_str();
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else {
            break;
        };
        // Strip quoted attribute values first: an escaped quote
        // (`&quot;`) inside a value cannot break out of it, so
        // handler-shaped text there is inert, not an attribute.
        let raw_tag = &rest[open..open + close];
        let mut tag_owned = String::with_capacity(raw_tag.len());
        let mut in_quotes = false;
        for c in raw_tag.chars() {
            if c == '"' {
                in_quotes = !in_quotes;
                continue;
            }
            if !in_quotes {
                tag_owned.push(c);
            }
        }
        let tag = tag_owned.as_str();
        for scheme in ["javascript:", "vbscript:", "data:text/html"] {
            assert!(
                !raw_tag.contains(scheme),
                "{scheme} in tag {raw_tag} of: {html}"
            );
        }
        let bytes = tag.as_bytes();
        for i in 1..bytes.len().saturating_sub(2) {
            if bytes[i] == b' ' && tag.get(i + 1..i + 3) == Some("on") {
                let name: String = tag[i + 3..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphabetic())
                    .collect();
                assert!(
                    !tag[i + 3 + name.len()..].starts_with('='),
                    "handler on{name} in tag {tag} of: {html}"
                );
            }
        }
        rest = &rest[open + close + 1..];
    }
}

#[test]
fn raw_html_is_escaped_by_default() {
    for input in [
        "<script>alert(1)</script>\n",
        "Hello <img src=x onerror=alert(1)> world\n",
        "<div onclick=\"alert(1)\">click</div>\n",
        "<svg onload=alert(1)>\n",
        "<math><mtext><script>alert(1)</script></mtext></math>\n",
        "<iframe src=\"https://evil.example.com\"></iframe>\n",
        "<a href=\"javascript:alert(1)\">click</a>\n",
        "<form action=\"https://evil.example.com\"><input type=\"submit\"></form>\n",
        "<!-- comment --><p>hi</p>\n",
        "<details open ontoggle=alert(1)>x</details>\n",
    ] {
        let html = render(input);
        assert_no_executable(&html);
    }
}

#[test]
fn dangerous_link_urls_unwrap_to_text() {
    for input in [
        "[click](javascript:alert(1))\n",
        "[click](JaVaScRiPt:alert(1))\n",
        "[click](<javascript:alert(1)>)\n",
        "[click](&#106;avascript:alert(1))\n",
        "[click](&#x6a;avascript:alert(1))\n",
        "[click](vbscript:msgbox)\n",
        "[click](data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==)\n",
        "[click](file:///etc/passwd)\n",
        "[click][ref]\n\n[ref]: javascript:alert(1)\n",
    ] {
        let html = render(input);
        assert_no_executable(&html);
        assert!(html.contains("click"), "label lost: {html}");
        assert!(!html.contains("<a "), "anchor survived: {html}");
    }
}

#[test]
fn dangerous_image_urls_degrade_to_alt_text() {
    for input in [
        "![alt](javascript:alert(1))\n",
        "![alt](data:image/svg+xml,<svg onload=alert(1)>)\n",
        "![alt](x\" onerror=\"alert(1))\n",
    ] {
        let html = render(input);
        assert_no_executable(&html);
    }
    // A data PNG is fine.
    let html = render("![dot](data:image/png;base64,iVBORw0KGgo=)\n");
    assert!(html.contains("<img src=\"data:image/png"), "{html}");
}

#[test]
fn link_label_and_title_injection_is_escaped() {
    let html = render("[<script>alert(1)</script>](https://example.com)\n");
    assert_no_executable(&html);
    let html = render("[click](https://example.com \"\\\" onclick=\\\"alert(1)\")\n");
    assert_no_executable(&html);
    let html = render("![\" onerror=\"alert(1)](https://example.com/x.png)\n");
    assert_no_executable(&html);
}

#[test]
fn code_block_info_string_cannot_inject_attributes() {
    let html = render("```rust\" onclick=\"alert(1)\ncode\n```\n");
    assert_no_executable(&html);
    let html = render("```<script>\ncode\n```\n");
    assert_no_executable(&html);
}

#[test]
fn heading_attributes_cannot_inject_handlers() {
    let markdown = Markdown::new(MarkdownOptions::default().heading_attributes(true));
    let html = markdown.render("# Title {#custom .note onclick=alert(1) style=color:red}\n");
    assert_no_executable(&html);
    assert!(html.contains("id=\"custom\""), "{html}");
    assert!(html.contains("class=\"note\""), "{html}");
}

#[test]
fn sanitized_policy_strips_handlers_and_frames() {
    let markdown =
        Markdown::new(MarkdownOptions::default().sanitizer(Sanitizer::AllowSanitizedHtml));
    for input in [
        "<p onclick=\"alert(1)\">hi</p>\n",
        "<a href=\"javascript:alert(1)\">click</a>\n",
        "<img src=\"x\" onerror=\"alert(1)\">\n",
        "<iframe src=\"https://evil.example.com\"></iframe>\n",
        "<svg><animate onbegin=alert(1) attributeName=x dur=1s></svg>\n",
        "<math><mi//xlink:href=\"data:x,<script>alert(4)</script>\">\n",
        "<body background=\"javascript:alert(1)\">\n",
        "<isindex formaction=\"javascript:alert(1)\" type=\"image\">\n",
        "<object data=\"data:text/html,<script>alert(1)</script>\"></object>\n",
        "<a href=\"https://example.com\" style=\"xss:expression(alert(1))\">x</a>\n",
        "<div style=\"background:url(javascript:alert(1))\">x</div>\n",
        "<input type=\"text\" value=\"phish\">\n",
    ] {
        let html = markdown.render(input);
        assert_no_executable(&html);
        assert!(!html.contains("expression("), "{html}");
        assert!(
            !html.contains("type=\"text\""),
            "text input survived: {html}"
        );
    }
}

#[test]
fn sanitized_policy_keeps_safe_markup() {
    let markdown =
        Markdown::new(MarkdownOptions::default().sanitizer(Sanitizer::AllowSanitizedHtml));
    let html = markdown.render(
        "<div class=\"callout\"><strong>Note:</strong> see <a href=\"https://example.com\">docs</a>.</div>\n",
    );
    assert!(html.contains("class=\"callout\""), "{html}");
    assert!(html.contains("<strong>Note:</strong>"), "{html}");
    assert!(html.contains("href=\"https://example.com\""), "{html}");
}

#[test]
fn unsafe_policy_is_explicit_and_verbatim() {
    let markdown = Markdown::new(MarkdownOptions::default().sanitizer(Sanitizer::Unsafe));
    let html = markdown.render("<div class=\"x\">raw</div>\n");
    assert!(html.contains("<div class=\"x\">raw</div>"), "{html}");
}

#[test]
fn entity_and_whitespace_obfuscation_fails() {
    for input in [
        "[x](java&#115;cript:alert(1))\n",
        "[x](&#14;javascript:alert(1))\n",
        "[x]( javascript:alert(1))\n",
        "<a href=\" &#106;avascript:alert(1)\">x</a>\n",
    ] {
        let html = render(input);
        assert_no_executable(&html);
    }
    let markdown =
        Markdown::new(MarkdownOptions::default().sanitizer(Sanitizer::AllowSanitizedHtml));
    let html = markdown.render("<a href=\" &#106;avascript:alert(1)\">x</a>\n");
    assert_no_executable(&html);
}

#[test]
fn front_matter_cannot_smuggle_html() {
    let document = Markdown::default()
        .render_document("---\ntitle: \"<script>alert(1)</script>\"\n---\n# Body\n")
        .unwrap();
    assert_eq!(
        document.front_matter().title(),
        Some("<script>alert(1)</script>")
    );
    assert_no_executable(document.html());
}
