use std::collections::HashMap;

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag,
    TagEnd,
};

use crate::autolink::{self, Segment};
use crate::markdown::Heading;
use crate::options::{MarkdownOptions, Sanitizer};
use crate::sanitizer;

/// Render Markdown to HTML, collecting headings on the way.
pub(crate) fn render(input: &str, options: &MarkdownOptions) -> (String, Vec<Heading>) {
    let parser = Parser::new_ext(input, parser_options(options));
    let mut writer = Writer::new(options);
    for event in parser {
        writer.event(event);
    }
    let (html, headings) = writer.finish();
    let html = if options.sanitizer_policy().sanitizes() {
        sanitizer::sanitize(&html, options.sanitizer_policy())
    } else {
        html
    };
    (html, headings)
}

fn parser_options(options: &MarkdownOptions) -> Options {
    let mut flags = Options::empty();
    if options.tables_enabled() {
        flags |= Options::ENABLE_TABLES;
    }
    if options.footnotes_enabled() {
        flags |= Options::ENABLE_FOOTNOTES;
    }
    if options.strikethrough_enabled() {
        flags |= Options::ENABLE_STRIKETHROUGH;
    }
    if options.task_lists_enabled() {
        flags |= Options::ENABLE_TASKLISTS;
    }
    if options.smart_punctuation_enabled() {
        flags |= Options::ENABLE_SMART_PUNCTUATION;
    }
    if options.heading_attributes_enabled() {
        flags |= Options::ENABLE_HEADING_ATTRIBUTES;
    }
    if options.math_enabled() {
        flags |= Options::ENABLE_MATH;
    }
    if options.alerts_enabled() {
        flags |= Options::ENABLE_GFM;
    }
    if options.definition_lists_enabled() {
        flags |= Options::ENABLE_DEFINITION_LIST;
    }
    if options.superscript_enabled() {
        flags |= Options::ENABLE_SUPERSCRIPT;
    }
    if options.subscript_enabled() {
        flags |= Options::ENABLE_SUBSCRIPT;
    }
    if options.wikilinks_enabled() {
        flags |= Options::ENABLE_WIKILINKS;
    }
    flags
}

/// Extract plain text: formatting removed, block structure kept as
/// line breaks. For excerpts, search indexes, and meta descriptions.
pub(crate) fn to_text(input: &str, options: &MarkdownOptions) -> String {
    let parser = Parser::new_ext(input, parser_options(options));
    let mut out = String::new();
    for event in parser {
        match event {
            Event::End(TagEnd::CodeBlock) => out.push('\n'),
            Event::Text(text) | Event::Code(text) => out.push_str(&text),
            Event::InlineMath(text) | Event::DisplayMath(text) => out.push_str(&text),
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::BlockQuote(_)
                | TagEnd::TableRow
                | TagEnd::FootnoteDefinition,
            ) => out.push('\n'),
            Event::End(TagEnd::TableCell) => out.push('\t'),
            _ => {}
        }
    }
    let mut lines: Vec<&str> = out.lines().map(str::trim_end).collect();
    // remove(0) in a loop is quadratic on leading blank lines.
    let first = lines
        .iter()
        .position(|line| !line.is_empty())
        .unwrap_or(lines.len());
    lines.drain(..first);
    while lines.last() == Some(&"") {
        lines.pop();
    }
    // Collapse 3+ newlines to 2 in one pass (the replace loop was
    // quadratic on newline-heavy input).
    let joined = lines.join("\n");
    let mut text = String::with_capacity(joined.len());
    let mut newlines = 0usize;
    for c in joined.chars() {
        if c == '\n' {
            newlines += 1;
            if newlines <= 2 {
                text.push(c);
            }
        } else {
            newlines = 0;
            text.push(c);
        }
    }
    text
}

struct Writer<'a> {
    options: &'a MarkdownOptions,
    html: String,
    headings: Vec<Heading>,
    slug_counts: HashMap<String, usize>,
    footnote_numbers: HashMap<String, usize>,
    link_stack: Vec<bool>,
    image: Option<ImageState>,
    in_code_block: bool,
    table_alignments: Vec<Alignment>,
    table_cell: usize,
    in_table_head: bool,
    heading_buffer: Option<HeadingBuffer>,
}

struct ImageState {
    dest: String,
    title: String,
    alt: String,
    allowed: bool,
}

struct HeadingBuffer {
    level: HeadingLevel,
    id: Option<String>,
    classes: Vec<String>,
    events: Vec<Event<'static>>,
}

impl<'a> Writer<'a> {
    fn new(options: &'a MarkdownOptions) -> Self {
        Self {
            options,
            html: String::new(),
            headings: Vec::new(),
            slug_counts: HashMap::new(),
            footnote_numbers: HashMap::new(),
            link_stack: Vec::new(),
            image: None,
            in_code_block: false,
            table_alignments: Vec::new(),
            table_cell: 0,
            in_table_head: false,
            heading_buffer: None,
        }
    }

    fn finish(self) -> (String, Vec<Heading>) {
        (self.html, self.headings)
    }

    fn event(&mut self, event: Event<'_>) {
        // Buffer heading contents so the slug is known before the
        // opening tag is written.
        if self.heading_buffer.is_some() {
            if matches!(event, Event::End(TagEnd::Heading(_))) {
                self.flush_heading();
            } else {
                let buffer = self.heading_buffer.as_mut().expect("checked above");
                buffer.events.push(event.into_static());
            }
            return;
        }
        self.write_event(event);
    }

    fn flush_heading(&mut self) {
        let buffer = self.heading_buffer.take().expect("heading buffered");
        let text: String = buffer
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Text(text) | Event::Code(text) => Some(text.as_ref()),
                _ => None,
            })
            .collect();
        let text = text.trim().to_owned();
        let slug = match &buffer.id {
            Some(id) if is_safe_id(id) => id.clone(),
            _ => self.unique_slug(&text),
        };
        let level = buffer.level as u8;
        self.headings.push(Heading {
            level,
            id: slug.clone(),
            text: text.clone(),
        });
        self.html.push_str(&format!("<h{level}"));
        if self.options.heading_anchors_enabled() {
            self.html
                .push_str(&format!(" id=\"{}\"", escape_attr(&slug)));
        }
        let classes: Vec<&str> = buffer
            .classes
            .iter()
            .map(String::as_str)
            .filter(|class| is_safe_class(class))
            .collect();
        if !classes.is_empty() {
            self.html
                .push_str(&format!(" class=\"{}\"", escape_attr(&classes.join(" "))));
        }
        self.html.push('>');
        for event in buffer.events {
            self.write_event(event);
        }
        if self.options.heading_permalinks_enabled() {
            self.html.push_str(&format!(
                " <a class=\"heading-permalink\" href=\"#{}\" aria-label=\"Permalink to {}\">#</a>",
                escape_attr(&slug),
                escape_attr(&text)
            ));
        }
        self.html.push_str(&format!("</h{level}>\n"));
    }

    fn unique_slug(&mut self, text: &str) -> String {
        let base = slugify(text);
        let count = self.slug_counts.entry(base.clone()).or_insert(0);
        let slug = if *count == 0 {
            base
        } else {
            format!("{base}-{count}")
        };
        *count += 1;
        slug
    }

    fn write_event(&mut self, event: Event<'_>) {
        if let Some(image) = &mut self.image {
            match event {
                Event::End(TagEnd::Image) => {
                    let image = self.image.take().expect("image open");
                    if image.allowed {
                        self.html.push_str(&format!(
                            "<img src=\"{}\" alt=\"{}\"",
                            escape_attr(&image.dest),
                            escape_attr(&image.alt)
                        ));
                        if !image.title.is_empty() {
                            self.html
                                .push_str(&format!(" title=\"{}\"", escape_attr(&image.title)));
                        }
                        self.html.push_str(" />");
                    } else {
                        // A refused image URL degrades to its alt text.
                        self.html.push_str(&escape_text(&image.alt));
                    }
                }
                Event::Text(text) | Event::Code(text) => image.alt.push_str(&text),
                Event::SoftBreak | Event::HardBreak => image.alt.push(' '),
                _ => {}
            }
            return;
        }

        match event {
            Event::Start(tag) => self.start_tag(tag),
            Event::End(tag) => self.end_tag(tag),
            Event::Text(text) => {
                if self.in_code_block {
                    self.html.push_str(&escape_text(&text));
                } else if self.options.autolinks_enabled() && self.link_stack.is_empty() {
                    for segment in autolink::split(&text) {
                        match segment {
                            Segment::Text(part) => self.html.push_str(&escape_text(part)),
                            Segment::Link { label, url } => {
                                self.write_link_open(&url, "");
                                self.html.push_str(&escape_text(label));
                                self.html.push_str("</a>");
                            }
                        }
                    }
                } else {
                    self.html.push_str(&escape_text(&text));
                }
            }
            Event::Code(text) => {
                self.html.push_str("<code>");
                self.html.push_str(&escape_text(&text));
                self.html.push_str("</code>");
            }
            Event::InlineMath(text) => {
                self.html.push_str("<span class=\"math math-inline\">");
                self.html.push_str(&escape_text(&text));
                self.html.push_str("</span>");
            }
            Event::DisplayMath(text) => {
                self.html.push_str("<span class=\"math math-display\">");
                self.html.push_str(&escape_text(&text));
                self.html.push_str("</span>");
            }
            Event::Html(html) | Event::InlineHtml(html) => match self.options.sanitizer_policy() {
                Sanitizer::EscapeRawHtml => self.html.push_str(&escape_text(&html)),
                // Kept here; the sanitizer pass over the whole
                // document strips what is not allowlisted. Unsafe
                // skips that pass entirely.
                Sanitizer::AllowSanitizedHtml | Sanitizer::Unsafe => {
                    self.html.push_str(&html);
                }
            },
            Event::SoftBreak => self.html.push('\n'),
            Event::HardBreak => self.html.push_str("<br />\n"),
            Event::Rule => self.html.push_str("<hr />\n"),
            Event::FootnoteReference(name) => {
                let number = self.footnote_number(&name);
                self.html.push_str(&format!(
                    "<sup class=\"footnote-reference\"><a href=\"#{}\">{}</a></sup>",
                    escape_attr(&name),
                    number
                ));
            }
            Event::TaskListMarker(checked) => {
                if checked {
                    self.html
                        .push_str("<input disabled=\"\" type=\"checkbox\" checked=\"\" />\n");
                } else {
                    self.html
                        .push_str("<input disabled=\"\" type=\"checkbox\" />\n");
                }
            }
        }
    }

    fn footnote_number(&mut self, name: &str) -> usize {
        let next = self.footnote_numbers.len() + 1;
        *self.footnote_numbers.entry(name.to_owned()).or_insert(next)
    }

    fn write_link_open(&mut self, dest: &str, title: &str) {
        self.html
            .push_str(&format!("<a href=\"{}\"", escape_attr(dest)));
        if !title.is_empty() {
            self.html
                .push_str(&format!(" title=\"{}\"", escape_attr(title)));
        }
        if sanitizer::is_external(dest) {
            if self.options.external_links_new_tab_enabled() {
                self.html
                    .push_str(" target=\"_blank\" rel=\"noopener noreferrer\"");
            } else {
                self.html.push_str(" rel=\"noopener noreferrer\"");
            }
        }
        self.html.push('>');
    }

    fn start_tag(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => self.html.push_str("<p>"),
            Tag::Heading {
                level,
                id,
                classes,
                attrs: _,
            } => {
                self.heading_buffer = Some(HeadingBuffer {
                    level,
                    id: id.map(|id| id.into_string()),
                    classes: classes
                        .into_iter()
                        .map(|class| class.into_string())
                        .collect(),
                    events: Vec::new(),
                });
            }
            Tag::BlockQuote(kind) => match kind {
                Some(kind) => {
                    let name = match kind {
                        BlockQuoteKind::Note => "note",
                        BlockQuoteKind::Tip => "tip",
                        BlockQuoteKind::Important => "important",
                        BlockQuoteKind::Warning => "warning",
                        BlockQuoteKind::Caution => "caution",
                    };
                    self.html.push_str(&format!(
                        "<blockquote class=\"markdown-alert markdown-alert-{name}\">\n"
                    ));
                }
                None => self.html.push_str("<blockquote>\n"),
            },
            Tag::CodeBlock(kind) => {
                self.in_code_block = true;
                match kind {
                    CodeBlockKind::Fenced(info) => {
                        let language = info.split_whitespace().next().unwrap_or("");
                        if language.is_empty() || !is_safe_class(language) {
                            self.html.push_str("<pre><code>");
                        } else {
                            self.html.push_str(&format!(
                                "<pre><code class=\"language-{}\">",
                                escape_attr(language)
                            ));
                        }
                    }
                    CodeBlockKind::Indented => self.html.push_str("<pre><code>"),
                }
            }
            Tag::HtmlBlock => {}
            Tag::List(start) => match start {
                Some(1) | None => {
                    if start.is_some() {
                        self.html.push_str("<ol>\n");
                    } else {
                        self.html.push_str("<ul>\n");
                    }
                }
                Some(start) => self.html.push_str(&format!("<ol start=\"{start}\">\n")),
            },
            Tag::Item => self.html.push_str("<li>"),
            Tag::FootnoteDefinition(name) => {
                let number = self.footnote_number(&name);
                self.html.push_str(&format!(
                    "<div class=\"footnote-definition\" id=\"{}\"><sup class=\"footnote-definition-label\">{}</sup>",
                    escape_attr(&name),
                    number
                ));
            }
            Tag::DefinitionList => self.html.push_str("<dl>\n"),
            Tag::DefinitionListTitle => self.html.push_str("<dt>"),
            Tag::DefinitionListDefinition => self.html.push_str("<dd>"),
            Tag::Table(alignments) => {
                self.table_alignments = alignments;
                self.html.push_str("<table>\n");
            }
            Tag::TableHead => {
                self.table_cell = 0;
                self.in_table_head = true;
                self.html.push_str("<thead><tr>");
            }
            Tag::TableRow => {
                self.table_cell = 0;
                self.html.push_str("<tr>");
            }
            Tag::TableCell => {
                let alignment = self
                    .table_alignments
                    .get(self.table_cell)
                    .copied()
                    .unwrap_or(Alignment::None);
                self.table_cell += 1;
                let cell = if self.in_table_head { "th" } else { "td" };
                match alignment {
                    Alignment::Left => self
                        .html
                        .push_str(&format!("<{cell} style=\"text-align: left\">")),
                    Alignment::Center => self
                        .html
                        .push_str(&format!("<{cell} style=\"text-align: center\">")),
                    Alignment::Right => self
                        .html
                        .push_str(&format!("<{cell} style=\"text-align: right\">")),
                    Alignment::None => self.html.push_str(&format!("<{cell}>")),
                }
            }
            Tag::Emphasis => self.html.push_str("<em>"),
            Tag::Strong => self.html.push_str("<strong>"),
            Tag::Strikethrough => self.html.push_str("<del>"),
            Tag::Superscript => self.html.push_str("<sup>"),
            Tag::Subscript => self.html.push_str("<sub>"),
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            } => {
                let dest = if link_type == LinkType::Email
                    && !dest_url.to_ascii_lowercase().starts_with("mailto:")
                {
                    format!("mailto:{dest_url}")
                } else {
                    dest_url.into_string()
                };
                let allowed = self.options.sanitizer_policy() == Sanitizer::Unsafe
                    || sanitizer::url_allowed(&dest, false);
                // A refused URL unwraps the link; the label still
                // renders as text, with no anchor tag at all.
                self.link_stack.push(allowed);
                if allowed {
                    self.write_link_open(&dest, &title);
                }
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                let dest = dest_url.into_string();
                let allowed = self.options.sanitizer_policy() == Sanitizer::Unsafe
                    || sanitizer::url_allowed(&dest, true);
                self.image = Some(ImageState {
                    dest,
                    title: title.into_string(),
                    alt: String::new(),
                    allowed,
                });
            }
            Tag::MetadataBlock(_) => {}
        }
    }

    fn end_tag(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.html.push_str("</p>\n"),
            TagEnd::Heading(_) => {}
            TagEnd::BlockQuote(_) => self.html.push_str("</blockquote>\n"),
            TagEnd::CodeBlock => {
                self.in_code_block = false;
                self.html.push_str("</code></pre>\n");
            }
            TagEnd::HtmlBlock => {}
            TagEnd::List(ordered) => {
                self.html
                    .push_str(if ordered { "</ol>\n" } else { "</ul>\n" });
            }
            TagEnd::Item => self.html.push_str("</li>\n"),
            TagEnd::FootnoteDefinition => self.html.push_str("</div>\n"),
            TagEnd::DefinitionList => self.html.push_str("</dl>\n"),
            TagEnd::DefinitionListTitle => self.html.push_str("</dt>\n"),
            TagEnd::DefinitionListDefinition => self.html.push_str("</dd>\n"),
            TagEnd::Table => self.html.push_str("</tbody></table>\n"),
            TagEnd::TableHead => {
                self.in_table_head = false;
                self.html.push_str("</tr></thead><tbody>\n");
            }
            TagEnd::TableRow => self.html.push_str("</tr>\n"),
            TagEnd::TableCell => {
                self.html
                    .push_str(if self.in_table_head { "</th>" } else { "</td>" });
            }
            TagEnd::Emphasis => self.html.push_str("</em>"),
            TagEnd::Strong => self.html.push_str("</strong>"),
            TagEnd::Strikethrough => self.html.push_str("</del>"),
            TagEnd::Superscript => self.html.push_str("</sup>"),
            TagEnd::Subscript => self.html.push_str("</sub>"),
            TagEnd::Link => {
                if self.link_stack.pop().unwrap_or(false) {
                    self.html.push_str("</a>");
                }
            }
            TagEnd::Image => {}
            TagEnd::MetadataBlock(_) => {}
        }
    }
}

/// GitHub-style heading slug: lowercase, letters and numbers kept
/// (Unicode included), spaces and hyphens become single hyphens,
/// everything else dropped.
pub(crate) fn slugify(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    let mut last_was_hyphen = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            slug.extend(c.to_lowercase());
            last_was_hyphen = false;
        } else if (c.is_whitespace() || c == '-' || c == '_') && !last_was_hyphen {
            slug.push('-');
            last_was_hyphen = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "heading".into()
    } else {
        slug
    }
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().all(|c| {
            !c.is_whitespace() && !c.is_control() && !matches!(c, '"' | '\'' | '<' | '>' | '`')
        })
}

fn is_safe_class(class: &str) -> bool {
    !class.is_empty()
        && class
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '#'))
}

pub(crate) fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

pub(crate) fn escape_attr(text: &str) -> String {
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
