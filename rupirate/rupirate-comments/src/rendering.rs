//! Rendering helpers. Bodies are stored raw; this is where they
//! become safe HTML.

/// Escape text for insertion into HTML: `&`, `<`, `>`, `"`, and
/// `'` become entities, so a body such as
/// `<script>alert(1)</script>` renders as visible text, never as
/// markup. Use this (or your template engine's escaping, which
/// does the same) every time a body reaches a page.
pub fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(c),
        }
    }
    escaped
}
