use std::borrow::Cow;
use std::collections::HashSet;

use crate::options::Sanitizer;

/// Whether a link or image URL may be emitted.
///
/// Allowed: relative URLs, fragments, queries, protocol-relative
/// URLs, and the `http`, `https`, `mailto`, and `tel` schemes.
/// Images may also use `data:image/png|gif|jpeg|webp` URLs.
/// Everything else, `javascript:`, `vbscript:`, `data:text/html`,
/// `file:`, and friends, is refused, including obfuscated spellings
/// with entities, tabs, newlines, or leading control characters,
/// which browsers would otherwise decode back into the scheme.
pub(crate) fn url_allowed(url: &str, image: bool) -> bool {
    let decoded = decode_entities(url);
    let cleaned: String = decoded
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let trimmed = cleaned.trim_start_matches(|c: char| c.is_control() || c == ' ');
    match scheme_of(trimmed) {
        None => true,
        Some(scheme) => {
            let scheme = scheme.to_ascii_lowercase();
            match scheme.as_str() {
                "http" | "https" | "mailto" | "tel" => true,
                "data" if image => {
                    let lower = trimmed.to_ascii_lowercase();
                    [
                        "data:image/png",
                        "data:image/gif",
                        "data:image/jpeg",
                        "data:image/webp",
                    ]
                    .iter()
                    .any(|prefix| {
                        lower.starts_with(prefix)
                            && matches!(lower.as_bytes().get(prefix.len()), Some(b';' | b','))
                    })
                }
                _ => false,
            }
        }
    }
}

/// Whether a URL points off-site: `http(s)` or protocol-relative,
/// including the backslash spellings browsers normalize.
pub(crate) fn is_external(url: &str) -> bool {
    let trimmed = url.trim_start_matches(|c: char| c.is_control() || c == ' ');
    if trimmed.starts_with("//") || trimmed.starts_with("\\\\") || trimmed.starts_with("/\\") {
        return true;
    }
    matches!(
        scheme_of(trimmed).map(str::to_ascii_lowercase).as_deref(),
        Some("http" | "https")
    )
}

fn scheme_of(url: &str) -> Option<&str> {
    let colon = url.find(':')?;
    let scheme = &url[..colon];
    if scheme.is_empty()
        || !scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    // A colon after a slash, question mark, or fragment is part of
    // a relative URL, not a scheme.
    if url[..colon].contains(['/', '?', '#']) {
        return None;
    }
    Some(scheme)
}

/// Decode the entity spellings that could hide a scheme:
/// `&#106;`, `&#x6a;`, and `&colon;`. This is only for detection;
/// the emitted URL is the parser's own value.
fn decode_entities(url: &str) -> String {
    if !url.contains('&') {
        return url.to_owned();
    }
    let mut out = String::with_capacity(url.len());
    let mut rest = url;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        let tail = &rest[index..];
        let Some(end) = tail.find(';').filter(|end| *end <= 12) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..end];
        let decoded = if let Some(hex) = entity
            .strip_prefix("#x")
            .or_else(|| entity.strip_prefix("#X"))
        {
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        } else if let Some(decimal) = entity.strip_prefix('#') {
            decimal.parse::<u32>().ok().and_then(char::from_u32)
        } else {
            match entity {
                "colon" => Some(':'),
                "Tab" => Some('\t'),
                "NewLine" => Some('\n'),
                _ => None,
            }
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Run generated HTML through the allowlist sanitizer.
///
/// The writer already escapes text, filters URLs, and only emits
/// known tags, so this pass is defense in depth, and it is what
/// makes raw HTML safe under
/// [`Sanitizer::AllowSanitizedHtml`]. The builder is configured to
/// preserve exactly what the writer emits (heading ids, language
/// classes, footnote markup, task-list checkboxes, table alignment)
/// and strip everything else: scripts, frames, forms, event
/// handlers, and unsafe URLs.
pub(crate) fn sanitize(html: &str, _policy: Sanitizer) -> String {
    let mut builder = ammonia::Builder::default();
    builder
        .add_tags(["input"])
        .rm_tags([
            "form", "button", "select", "textarea", "iframe", "object", "embed", "svg", "math",
            "video", "audio", "source", "link", "meta", "base", "title",
        ])
        .add_clean_content_tags(["iframe", "object", "embed", "form", "title"])
        .add_tag_attributes("a", ["target", "rel", "class", "id"])
        .add_tag_attributes("input", ["type", "checked", "disabled"])
        .add_tag_attributes("code", ["class"])
        .add_tag_attributes("pre", ["class"])
        .add_tag_attributes("span", ["class"])
        .add_tag_attributes("div", ["class", "id"])
        .add_tag_attributes("sup", ["class"])
        .add_tag_attributes("blockquote", ["class"])
        .add_tag_attributes("li", ["class"])
        .add_tag_attributes("td", ["style"])
        .add_tag_attributes("th", ["style"])
        .add_tag_attributes("img", ["width", "height"])
        .add_tag_attributes("ol", ["start"])
        .add_generic_attributes(["id", "class"])
        .add_url_schemes(["data"])
        .link_rel(None)
        .filter_style_properties(["text-align"].into_iter().collect::<HashSet<_>>())
        .set_tag_attribute_value("input", "type", "checkbox")
        .attribute_filter(filter_attribute);
    builder.clean(html).to_string()
}

fn filter_attribute<'a>(element: &str, attribute: &str, value: &'a str) -> Option<Cow<'a, str>> {
    match (element, attribute) {
        ("a", "href") => url_allowed(value, false).then_some(Cow::Borrowed(value)),
        ("img", "src") => url_allowed(value, true).then_some(Cow::Borrowed(value)),
        ("input", "type") => (value == "checkbox").then_some(Cow::Borrowed(value)),
        ("a", "target") => matches!(value, "_blank" | "_self").then_some(Cow::Borrowed(value)),
        ("a", "rel") => {
            let kept: Vec<&str> = value
                .split_whitespace()
                .filter(|token| {
                    matches!(
                        *token,
                        "noopener" | "noreferrer" | "nofollow" | "ugc" | "sponsored"
                    )
                })
                .collect();
            (!kept.is_empty()).then(|| Cow::Owned(kept.join(" ")))
        }
        (_, "class") => {
            let kept: Vec<&str> = value
                .split_whitespace()
                .filter(|token| {
                    !token.is_empty()
                        && token
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                })
                .collect();
            (!kept.is_empty()).then(|| Cow::Owned(kept.join(" ")))
        }
        (_, "id") => {
            let valid = !value.is_empty()
                && value.chars().all(|c| {
                    !c.is_whitespace()
                        && !c.is_control()
                        && !matches!(c, '"' | '\'' | '<' | '>' | '`')
                });
            valid.then_some(Cow::Borrowed(value))
        }
        ("td" | "th", "style") => {
            let normalized = value.replace(' ', "").to_ascii_lowercase();
            matches!(
                normalized.as_str(),
                "text-align:left"
                    | "text-align:left;"
                    | "text-align:center"
                    | "text-align:center;"
                    | "text-align:right"
                    | "text-align:right;"
            )
            .then_some(Cow::Borrowed(value))
        }
        _ => Some(Cow::Borrowed(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_urls_pass_and_dangerous_schemes_fail() {
        for url in [
            "https://example.com",
            "http://example.com/path?x=1",
            "/relative/path",
            "page.html",
            "#fragment",
            "?query=1",
            "//cdn.example.com/x.js",
            "mailto:ada@example.com",
            "tel:+123",
        ] {
            assert!(url_allowed(url, false), "{url}");
        }
        for url in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            " javascript:alert(1)",
            "java\tscript:alert(1)",
            "&#106;avascript:alert(1)",
            "&#x6a;avascript:alert(1)",
            "javascript&colon;alert(1)",
            "vbscript:msgbox",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
        ] {
            assert!(!url_allowed(url, false), "{url}");
        }
        assert!(url_allowed("data:image/png;base64,iVBORw0KGgo=", true));
        assert!(!url_allowed(
            "data:image/svg+xml,<svg onload=alert(1)>",
            true
        ));
        assert!(!url_allowed("data:image/png;base64,iVBORw0KGgo=", false));
    }
}
