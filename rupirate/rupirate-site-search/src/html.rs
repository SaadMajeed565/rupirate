//! Extract searchable text from rendered HTML.
//!
//! A small, dependency-free, tolerant extractor. It walks tags by hand
//! instead of building a DOM: pages on the real web are often malformed,
//! and an indexer only needs the visible text, the title, the meta
//! description, and the headings. Unclosed tags, stray `<` characters,
//! and unknown entities are handled by skipping ahead, never by failing.
//!
//! What is excluded from the indexed text:
//!
//! - `script`, `style`, `nav`, `footer`, and `template` subtrees, and
//!   any element carrying a `data-no-index` attribute (whole subtree).
//! - Elements matching a caller-supplied selector (tag, `.class`, `#id`,
//!   or `[attr]`).
//!
//! What suppresses indexing of the whole page:
//!
//! - A `<meta name="robots" content="... noindex ...">` tag.
//! - A `<meta name="site-search-do-not-index">` tag, whatever its value
//!   (even empty or `false`).
//!
//! `X-Robots-Tag: noindex` is a response header, so it is checked by the
//! crawler in [`crate::crawl`], not here.

use crate::search::SectionEntry;

/// A page reduced to what the index needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtractedPage {
    /// `<title>` text, entity-decoded, whitespace-collapsed.
    pub title: String,
    /// First `<h1>` text, if any.
    pub h1: String,
    /// `<meta name="description">` content, if any.
    pub description: String,
    /// Visible body text, whitespace-collapsed.
    pub content: String,
    /// One entry per heading, with the text under it.
    pub entries: Vec<SectionEntry>,
    /// `true` when a robots noindex or do-not-index marker was found.
    pub no_index: bool,
}

/// Maximum characters kept in one section's text. Headings further down
/// a very long page still get their own entry; only the stored text is
/// capped.
const MAX_SECTION_TEXT_CHARS: usize = 2000;

/// Tags whose whole subtree is never indexed.
const ALWAYS_SKIP_TAGS: &[&str] = &["script", "style", "nav", "footer", "template"];

/// Elements with no close tag; they can never open a skipped subtree.
const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// HTML entities the decoder knows by name. Anything else is left
/// literal, so an unknown entity can never corrupt the text.
const NAMED_ENTITIES: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("copy", '\u{a9}'),
    ("reg", '\u{ae}'),
    ("trade", '\u{2122}'),
    ("hellip", '\u{2026}'),
    ("mdash", '\u{2014}'),
    ("ndash", '\u{2013}'),
    ("lsquo", '\u{2018}'),
    ("rsquo", '\u{2019}'),
    ("ldquo", '\u{201c}'),
    ("rdquo", '\u{201d}'),
    ("bull", '\u{2022}'),
    ("middot", '\u{b7}'),
    ("laquo", '\u{ab}'),
    ("raquo", '\u{bb}'),
    ("deg", '\u{b0}'),
    ("plusmn", '\u{b1}'),
    ("times", '\u{d7}'),
    ("divide", '\u{f7}'),
    ("sect", '\u{a7}'),
    ("para", '\u{b6}'),
    ("eacute", '\u{e9}'),
    ("egrave", '\u{e8}'),
    ("agrave", '\u{e0}'),
    ("uuml", '\u{fc}'),
    ("ouml", '\u{f6}'),
    ("auml", '\u{e4}'),
    ("szlig", '\u{df}'),
    ("ntilde", '\u{f1}'),
    ("ccedil", '\u{e7}'),
    ("alpha", '\u{3b1}'),
    ("beta", '\u{3b2}'),
    ("pi", '\u{3c0}'),
    ("infin", '\u{221e}'),
    ("ne", '\u{2260}'),
    ("le", '\u{2264}'),
    ("ge", '\u{2265}'),
    ("larr", '\u{2190}'),
    ("rarr", '\u{2192}'),
    ("harr", '\u{2194}'),
];

/// Escape text for safe HTML output. The snippet highlighter wraps
/// matches in `<em>` after escaping, so indexed content can never break
/// out of the markup.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Decode HTML entities in `text`: named ones from a small table, plus
/// numeric `&#123;` and `&#x1f;` references. Unknown or malformed
/// entities are left as-is.
pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // Bound the ';' scan: searching the whole tail per '&'
        // is quadratic on entity-free text with many ampersands.
        let mut window = rest.len().min(12);
        while window > 0 && !rest.is_char_boundary(window) {
            window -= 1;
        }
        let Some(semi) = rest[..window].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        // A `;` more than 10 chars out is not an entity reference.
        if semi > 10 {
            out.push('&');
            rest = &rest[1..];
            continue;
        }
        let body = &rest[1..semi];
        if let Some(decoded) = decode_entity_body(body) {
            out.push(decoded);
            rest = &rest[semi + 1..];
        } else {
            out.push_str(&rest[..=semi]);
            rest = &rest[semi + 1..];
        }
    }
    out.push_str(rest);
    out
}

fn decode_entity_body(body: &str) -> Option<char> {
    if let Some(number) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
        return u32::from_str_radix(number, 16)
            .ok()
            .and_then(char::from_u32);
    }
    if let Some(number) = body.strip_prefix('#') {
        return number.parse::<u32>().ok().and_then(char::from_u32);
    }
    NAMED_ENTITIES
        .iter()
        .find(|(name, _)| *name == body)
        .map(|(_, c)| *c)
}

/// One parsed tag: its lowercased name and its attributes.
#[derive(Debug)]
struct Tag {
    name: String,
    attrs: Vec<(String, String)>,
}

impl Tag {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(key, _)| key == name)
    }
}

/// Collapse runs of whitespace to one space and trim the ends. A
/// non-breaking space is kept as-is: it is a word separator, not
/// collapsible whitespace.
fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for c in text.chars() {
        if c == '\u{a0}' {
            out.push(c);
            last_space = false;
        } else if c.is_whitespace() {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Turn heading text into a URL fragment: lowercase, alphanumerics and
/// dashes only.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for c in text.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    out
}

/// Does `selector` match this element? Supported forms: a tag name
/// (`nav`), `.class`, `#id`, and `[attr]` (presence only).
fn selector_matches(selector: &str, tag: &Tag) -> bool {
    let selector = selector.trim();
    if selector.is_empty() {
        return false;
    }
    if let Some(class) = selector.strip_prefix('.') {
        return tag
            .attr("class")
            .map(|classes| classes.split_whitespace().any(|c| c == class))
            .unwrap_or(false);
    }
    if let Some(id) = selector.strip_prefix('#') {
        return tag.attr("id").map(|value| value == id).unwrap_or(false);
    }
    if let Some(inner) = selector.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return tag.has_attr(inner.trim());
    }
    tag.name == selector.to_lowercase()
}

/// Working state for one extraction pass.
struct Extractor<'a> {
    page: ExtractedPage,
    ignore_selectors: &'a [String],
    title: String,
    in_title: bool,
    heading_text: String,
    heading_level: Option<u8>,
    heading_anchor: String,
    content: String,
    /// Names of open elements that suppress indexing. Only the top is
    /// ever popped, and only by its own close tag, so mismatched tags
    /// cannot unbalance it.
    skip_stack: Vec<String>,
}

impl<'a> Extractor<'a> {
    fn skipped(&self) -> bool {
        !self.skip_stack.is_empty()
    }

    /// Append visible text to the page content, the open heading, or
    /// the open section, depending on context.
    fn push_text(&mut self, text: &str) {
        if self.skipped() {
            return;
        }
        if self.in_title {
            self.title.push_str(text);
            return;
        }
        if self.heading_level.is_some() {
            self.heading_text.push_str(text);
            return;
        }
        if !self.content.is_empty() && !self.content.ends_with(' ') {
            self.content.push(' ');
        }
        self.content.push_str(text);
        if let Some(entry) = self.page.entries.last_mut() {
            if entry.text.chars().count() < MAX_SECTION_TEXT_CHARS {
                if !entry.text.is_empty() && !entry.text.ends_with(' ') {
                    entry.text.push(' ');
                }
                entry.text.push_str(text);
            }
        }
    }

    fn open_tag(&mut self, tag: &Tag) {
        if tag.name == "meta" {
            handle_meta(tag, &mut self.page);
            return;
        }
        // Inside a skipped subtree, nested tags are pushed so an
        // inner close tag cannot end the outer skip early and leak
        // the rest of the subtree into the index. Void elements
        // have no close tag, so they are not pushed.
        if self.skipped() {
            if !VOID_TAGS.contains(&tag.name.as_str()) {
                self.skip_stack.push(tag.name.clone());
            }
            return;
        }
        // A `<body>` start tag closes an unclosed `<title>`, as in
        // HTML itself: without this, a missing `</title>` would
        // swallow the whole page into the title.
        if tag.name == "body" && self.in_title {
            self.in_title = false;
        }
        if tag.name == "title" && !self.in_title {
            self.in_title = true;
            self.title.clear();
            return;
        }
        if let Some(level) = heading_level_of(&tag.name) {
            self.finish_heading();
            self.heading_level = Some(level);
            self.heading_anchor = tag.attr("id").unwrap_or_default().to_string();
            self.heading_text.clear();
            return;
        }
        if !VOID_TAGS.contains(&tag.name.as_str())
            && (ALWAYS_SKIP_TAGS.contains(&tag.name.as_str())
                || tag.has_attr("data-no-index")
                || self
                    .ignore_selectors
                    .iter()
                    .any(|selector| selector_matches(selector, tag)))
        {
            self.skip_stack.push(tag.name.clone());
        }
    }

    fn close_tag(&mut self, name: &str) {
        if name == "title" && self.in_title {
            self.in_title = false;
            return;
        }
        if heading_level_of(name).is_some() {
            self.finish_heading();
        }
        if self.skip_stack.last().map(|top| top.as_str()) == Some(name) {
            self.skip_stack.pop();
        }
    }

    /// Close the current heading: store it as an entry.
    fn finish_heading(&mut self) {
        let Some(level) = self.heading_level.take() else {
            return;
        };
        let text = std::mem::take(&mut self.heading_text);
        if text.trim().is_empty() {
            self.heading_anchor.clear();
            return;
        }
        let anchor = if self.heading_anchor.is_empty() {
            // Slug from the decoded text: `&amp;` must not become
            // `amp` in the anchor.
            let slug = slugify(&decode_entities(&text));
            if slug.is_empty() {
                format!("section-{}", self.page.entries.len() + 1)
            } else {
                slug
            }
        } else {
            std::mem::take(&mut self.heading_anchor)
        };
        self.page.entries.push(SectionEntry {
            anchor,
            level,
            heading: text.trim().to_string(),
            text: String::new(),
        });
    }
}

/// Extract the searchable parts of an HTML document.
///
/// `ignore_selectors` are matched in addition to the built-in skips.
/// `strip_title_suffixes` are removed from the end of the title when
/// present (e.g. `" - My blog"`).
pub fn extract_page(
    html: &str,
    ignore_selectors: &[String],
    strip_title_suffixes: &[String],
) -> ExtractedPage {
    let mut ex = Extractor {
        page: ExtractedPage::default(),
        ignore_selectors,
        title: String::new(),
        in_title: false,
        heading_text: String::new(),
        heading_level: None,
        heading_anchor: String::new(),
        content: String::new(),
        skip_stack: Vec::new(),
    };
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if html[i..].starts_with("<!--") {
                match html[i + 4..].find("-->") {
                    Some(end) => i += 4 + end + 3,
                    None => break,
                }
                continue;
            }
            // `<!DOCTYPE ...>`, `<![CDATA[ ... ]]>`, or another `<!...>`.
            if html[i..].starts_with("<!") {
                match html[i..].find('>') {
                    Some(end) => i += end + 1,
                    None => break,
                }
                continue;
            }
            // `<?...?>`.
            if html[i..].starts_with("<?") {
                match html[i..].find('>') {
                    Some(end) => i += end + 1,
                    None => break,
                }
                continue;
            }
            match parse_tag(&html[i..]) {
                Some((tag, consumed, closing)) => {
                    i += consumed;
                    if closing {
                        ex.close_tag(&tag.name);
                    } else {
                        ex.open_tag(&tag);
                    }
                }
                // A bare `<` that is not a tag: keep it as text.
                None => {
                    ex.push_text("<");
                    i += 1;
                }
            }
            continue;
        }
        let next = html[i..].find('<').map(|at| i + at).unwrap_or(bytes.len());
        let text = &html[i..next];
        i = next;
        ex.push_text(text);
    }
    ex.finish_heading();

    let mut page = ex.page;
    page.title = collapse_whitespace(&decode_entities(&ex.title));
    for suffix in strip_title_suffixes {
        if let Some(stripped) = page.title.strip_suffix(suffix.as_str()) {
            page.title = stripped.trim_end().to_string();
        }
    }
    page.content = collapse_whitespace(&decode_entities(&ex.content));
    for entry in &mut page.entries {
        entry.heading = collapse_whitespace(&decode_entities(&entry.heading));
        entry.text = collapse_whitespace(&decode_entities(&entry.text));
    }
    page.h1 = page
        .entries
        .iter()
        .find(|entry| entry.level == 1)
        .map(|entry| entry.heading.clone())
        .unwrap_or_default();
    page
}

/// Parse a tag starting at `<`. Returns the tag, bytes consumed, and
/// whether it was a closing tag. Returns `None` when the text after
/// `<` is not a tag at all.
fn parse_tag(text: &str) -> Option<(Tag, usize, bool)> {
    let bytes = text.as_bytes();
    let mut i = 1;
    let closing = bytes.get(i) == Some(&b'/');
    if closing {
        i += 1;
    }
    let name_start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = text[name_start..i].to_lowercase();
    let mut attrs: Vec<(String, String)> = Vec::new();
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        if bytes[i] == b'>' {
            i += 1;
            break;
        }
        if bytes[i] == b'/' {
            // Self-closing slash: consumed, but a non-void element
            // still opens (see `VOID_TAGS`).
            i += 1;
            continue;
        }
        let attr_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == attr_start {
            return None;
        }
        let attr_name = text[attr_start..i].to_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if bytes.get(i) == Some(&b'=') {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            match bytes.get(i) {
                Some(b'"') | Some(b'\'') => {
                    let quote = bytes[i];
                    i += 1;
                    let value_start = i;
                    while i < bytes.len() && bytes[i] != quote {
                        i += 1;
                    }
                    value = text[value_start..i].to_string();
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                Some(_) => {
                    let value_start = i;
                    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                        i += 1;
                    }
                    value = text[value_start..i].to_string();
                }
                None => return None,
            }
        }
        attrs.push((attr_name, value));
    }
    Some((Tag { name, attrs }, i, closing))
}

fn heading_level_of(name: &str) -> Option<u8> {
    match name {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

/// Read `meta` tags: description, robots noindex, and the
/// `site-search-do-not-index` marker.
fn handle_meta(tag: &Tag, page: &mut ExtractedPage) {
    let Some(name) = tag.attr("name").map(|value| value.to_lowercase()) else {
        return;
    };
    if name == "description" && page.description.is_empty() {
        if let Some(content) = tag.attr("content") {
            // Attribute values can carry entities too.
            page.description = decode_entities(content);
        }
    }
    if name == "robots" {
        if let Some(content) = tag.attr("content") {
            let noindex = content
                .split(|c: char| c == ',' || c.is_whitespace())
                .any(|token| token.eq_ignore_ascii_case("noindex"));
            if noindex {
                page.no_index = true;
            }
        }
    }
    if name == "site-search-do-not-index" {
        page.no_index = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract(html: &str) -> ExtractedPage {
        extract_page(html, &[], &[])
    }

    #[test]
    fn title_description_and_body_text() {
        let page = extract(
            "<html><head><title>My Page</title>\
             <meta name=\"description\" content=\"A fine page.\"></head>\
             <body><h1>Welcome</h1><p>Hello <b>world</b>.</p></body></html>",
        );
        assert_eq!(page.title, "My Page");
        assert_eq!(page.h1, "Welcome");
        assert_eq!(page.description, "A fine page.");
        assert!(page.content.contains("Hello world"));
        assert!(!page.no_index);
    }

    #[test]
    fn script_style_nav_footer_template_are_excluded() {
        let page = extract(
            "<body><script>var secret = 1;</script><style>.x{color:red}</style>\
             <nav>menu links here</nav><footer>footer text</footer>\
             <template>template text</template><p>visible text</p></body>",
        );
        assert_eq!(page.content, "visible text");
    }

    #[test]
    fn data_no_index_subtree_is_excluded() {
        let page =
            extract("<body><div data-no-index><p>hidden words</p></div><p>shown words</p></body>");
        assert_eq!(page.content, "shown words");
    }

    #[test]
    fn ignore_selectors_exclude_class_id_and_tag() {
        let page = extract_page(
            "<body><div class=\"advertisement\">ad words</div>\
             <div id=\"sidebar\">side words</div><aside>aside words</aside>\
             <p>real words</p></body>",
            &[
                ".advertisement".to_string(),
                "#sidebar".to_string(),
                "aside".to_string(),
            ],
            &[],
        );
        assert_eq!(page.content, "real words");
    }

    #[test]
    fn robots_noindex_and_do_not_index_markers() {
        let noindex = extract(
            "<head><meta name=\"robots\" content=\"index, nofollow, noindex\"></head>\
             <body><p>text</p></body>",
        );
        assert!(noindex.no_index);
        let marker = extract(
            "<head><meta name=\"site-search-do-not-index\" content=\"false\"></head>\
             <body><p>text</p></body>",
        );
        assert!(marker.no_index);
        let indexed = extract(
            "<head><meta name=\"robots\" content=\"index, follow\"></head>\
             <body><p>text</p></body>",
        );
        assert!(!indexed.no_index);
    }

    #[test]
    fn entities_are_decoded_and_unknown_ones_kept() {
        let page =
            extract("<body><p>Fish &amp; Chips &#38; &#x26; &nbsp; &bogus; &lt;tag&gt;</p></body>");
        assert_eq!(page.content, "Fish & Chips & & \u{a0} &bogus; <tag>");
    }

    #[test]
    fn headings_become_entries_with_anchors() {
        let page = extract(
            "<body><h1 id=\"top\">Intro</h1><p>First section.</p>\
             <h2>Details &amp; More</h2><p>Second section.</p></body>",
        );
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.entries[0].anchor, "top");
        assert_eq!(page.entries[0].level, 1);
        assert_eq!(page.entries[0].heading, "Intro");
        assert_eq!(page.entries[0].text, "First section.");
        assert_eq!(page.entries[1].anchor, "details-more");
        assert_eq!(page.entries[1].level, 2);
        assert_eq!(page.entries[1].text, "Second section.");
    }

    #[test]
    fn title_suffix_is_stripped() {
        let page = extract_page(
            "<head><title>Guide - My blog</title></head><body><p>x</p></body>",
            &[],
            &[" - My blog".to_string()],
        );
        assert_eq!(page.title, "Guide");
    }

    #[test]
    fn malformed_html_does_not_break_extraction() {
        let page = extract(
            "<body><p>unclosed paragraph<div>nested <b>bold</div> trailing < stray \
             <p title=\"a>b\">quoted angle</p></body>",
        );
        assert!(page.content.contains("unclosed paragraph"));
        assert!(page.content.contains("bold"));
        assert!(page.content.contains("quoted angle"));
    }

    #[test]
    fn comments_doctype_and_cdata_are_skipped() {
        let page = extract("<!DOCTYPE html><!-- a comment --><body><p>real</p></body>");
        assert_eq!(page.content, "real");
    }

    #[test]
    fn escape_html_neutralizes_markup() {
        assert_eq!(
            escape_html("<script>alert(\"x\")</script> & 'quoted'"),
            "&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; &#39;quoted&#39;"
        );
    }

    #[test]
    fn slugify_handles_unicode_and_punctuation() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
        assert_eq!(slugify("Café & Tea"), "café-tea");
        assert_eq!(slugify("---"), "");
    }

    #[test]
    fn unclosed_title_does_not_swallow_the_body() {
        let page = extract("<head><title>Unclosed<body><p>body words</p>");
        assert_eq!(page.title, "Unclosed");
        assert_eq!(page.content, "body words");
    }

    #[test]
    fn meta_description_entities_are_decoded() {
        let page = extract(
            "<head><meta name=\"description\" content=\"Fish &amp; Chips\"></head>\
             <body><p>x</p></body>",
        );
        assert_eq!(page.description, "Fish & Chips");
    }

    #[test]
    fn nested_skipped_subtree_does_not_leak() {
        let page = extract("<body><nav><nav>inner</nav>leaked secret</nav><p>visible</p></body>");
        assert_eq!(page.content, "visible");
        let page =
            extract("<body><div data-no-index><div>inner</div>leaked</div><p>visible</p></body>");
        assert_eq!(page.content, "visible");
        // Void elements inside a skip do not block its close.
        let page = extract("<body><nav>menu<br><img src=x></nav><p>visible</p></body>");
        assert_eq!(page.content, "visible");
    }

    #[test]
    fn entity_scan_is_bounded() {
        let raw = "&".repeat(50_000);
        let t = std::time::Instant::now();
        assert_eq!(decode_entities(&raw), raw);
        assert!(
            t.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(decode_entities("Fish &amp; Chips"), "Fish & Chips");
    }
}
