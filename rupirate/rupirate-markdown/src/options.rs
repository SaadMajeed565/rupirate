use crate::error::MarkdownError;

/// What happens to raw HTML written inside the Markdown, and how the
/// generated HTML is treated.
///
/// The default, [`Sanitizer::EscapeRawHtml`], is safe for untrusted
/// input such as comments and user posts: raw HTML is shown as text,
/// link and image URLs are restricted to safe schemes, and the
/// generated HTML still passes through an allowlist sanitizer as
/// defense in depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sanitizer {
    /// Raw HTML is escaped and shown as text. Generated HTML is
    /// allowlist-sanitized. The default; safe for untrusted input.
    #[default]
    EscapeRawHtml,
    /// Raw HTML is kept, but only the allowlisted tags and
    /// attributes survive sanitization: no scripts, no event
    /// handlers, no `javascript:` URLs, no forms or frames. For
    /// trusted authors who occasionally need a table or a video
    /// placeholder div.
    AllowSanitizedHtml,
    /// No sanitization at all: raw HTML passes through verbatim and
    /// URLs are not filtered. Only for Markdown you fully trust,
    /// such as your own documentation files. Never use this on user
    /// input; it is an XSS hole by design.
    Unsafe,
}

impl Sanitizer {
    /// Parse the `MARKDOWN_RAW_HTML` spelling: `escape`, `sanitize`,
    /// or `unsafe`. Anything else is an error, so a typo cannot
    /// silently weaken the policy.
    pub fn parse(value: &str) -> Result<Self, MarkdownError> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "escape" => Ok(Self::EscapeRawHtml),
            "sanitize" | "sanitized" => Ok(Self::AllowSanitizedHtml),
            "unsafe" => Ok(Self::Unsafe),
            other => Err(MarkdownError::config(format!(
                "unknown MARKDOWN_RAW_HTML value `{other}`; use `escape`, `sanitize`, or `unsafe`"
            ))),
        }
    }

    /// Whether output passes through the allowlist sanitizer.
    #[must_use]
    pub const fn sanitizes(self) -> bool {
        !matches!(self, Self::Unsafe)
    }
}

/// Every rendering knob, with GitHub-flavored defaults.
///
/// Build with [`MarkdownOptions::default`] and the builder methods,
/// or start from [`MarkdownOptions::commonmark`] for strict
/// CommonMark with no extensions. The provider builds the
/// application's options from the `MARKDOWN_*` environment section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownOptions {
    tables: bool,
    strikethrough: bool,
    task_lists: bool,
    footnotes: bool,
    autolinks: bool,
    heading_anchors: bool,
    heading_permalinks: bool,
    heading_attributes: bool,
    front_matter: bool,
    smart_punctuation: bool,
    definition_lists: bool,
    math: bool,
    superscript: bool,
    subscript: bool,
    wikilinks: bool,
    alerts: bool,
    external_links_new_tab: bool,
    sanitizer: Sanitizer,
    max_input_bytes: usize,
}

/// Default cap on one Markdown document: 4 MiB. Rendering is linear
/// in the input, so this is a guard against accidents, not a tight
/// limit.
pub const DEFAULT_MAX_INPUT_BYTES: usize = 4 * 1024 * 1024;

impl Default for MarkdownOptions {
    /// GitHub-flavored Markdown: tables, strikethrough, task lists,
    /// footnotes, autolinks, alerts, heading anchors, and front
    /// matter, with raw HTML escaped.
    fn default() -> Self {
        Self {
            tables: true,
            strikethrough: true,
            task_lists: true,
            footnotes: true,
            autolinks: true,
            heading_anchors: true,
            heading_permalinks: false,
            heading_attributes: false,
            front_matter: true,
            smart_punctuation: false,
            definition_lists: false,
            math: false,
            superscript: false,
            subscript: false,
            wikilinks: false,
            alerts: true,
            external_links_new_tab: false,
            sanitizer: Sanitizer::EscapeRawHtml,
            max_input_bytes: DEFAULT_MAX_INPUT_BYTES,
        }
    }
}

impl MarkdownOptions {
    /// Strict CommonMark: every extension off, raw HTML still
    /// escaped, heading anchors off. Turn pieces back on with the
    /// builder methods.
    #[must_use]
    pub fn commonmark() -> Self {
        Self {
            tables: false,
            strikethrough: false,
            task_lists: false,
            footnotes: false,
            autolinks: false,
            heading_anchors: false,
            front_matter: false,
            alerts: false,
            ..Self::default()
        }
    }

    /// Pipe tables.
    #[must_use]
    pub const fn tables(mut self, enabled: bool) -> Self {
        self.tables = enabled;
        self
    }

    /// `~~strikethrough~~`.
    #[must_use]
    pub const fn strikethrough(mut self, enabled: bool) -> Self {
        self.strikethrough = enabled;
        self
    }

    /// `- [ ]` task list checkboxes, rendered disabled.
    #[must_use]
    pub const fn task_lists(mut self, enabled: bool) -> Self {
        self.task_lists = enabled;
        self
    }

    /// `[^1]` footnotes.
    #[must_use]
    pub const fn footnotes(mut self, enabled: bool) -> Self {
        self.footnotes = enabled;
        self
    }

    /// Bare `https://`, `www.`, and email addresses become links,
    /// as on GitHub.
    #[must_use]
    pub const fn autolinks(mut self, enabled: bool) -> Self {
        self.autolinks = enabled;
        self
    }

    /// Headings get a slug `id`, deduplicated with `-1`, `-2`, and
    /// so on, so `#getting-started` links work.
    #[must_use]
    pub const fn heading_anchors(mut self, enabled: bool) -> Self {
        self.heading_anchors = enabled;
        self
    }

    /// Append a `#` permalink link inside each heading. Implies
    /// heading anchors.
    #[must_use]
    pub const fn heading_permalinks(mut self, enabled: bool) -> Self {
        self.heading_permalinks = enabled;
        if enabled {
            self.heading_anchors = true;
        }
        self
    }

    /// `# Heading {#custom-id .class}` attributes. Only `id` and
    /// `class` survive; event handlers and other attributes are
    /// dropped even here.
    #[must_use]
    pub const fn heading_attributes(mut self, enabled: bool) -> Self {
        self.heading_attributes = enabled;
        self
    }

    /// A leading `---` YAML front matter block is parsed and
    /// removed from the output instead of rendering as a rule and a
    /// heading.
    #[must_use]
    pub const fn front_matter(mut self, enabled: bool) -> Self {
        self.front_matter = enabled;
        self
    }

    /// Smart quotes, dashes, and ellipses.
    #[must_use]
    pub const fn smart_punctuation(mut self, enabled: bool) -> Self {
        self.smart_punctuation = enabled;
        self
    }

    /// Definition lists (`term` followed by `: definition`).
    #[must_use]
    pub const fn definition_lists(mut self, enabled: bool) -> Self {
        self.definition_lists = enabled;
        self
    }

    /// `$inline$` and `$$display$$` math, emitted as
    /// `<span class="math math-inline">` for a client-side renderer
    /// such as KaTeX.
    #[must_use]
    pub const fn math(mut self, enabled: bool) -> Self {
        self.math = enabled;
        self
    }

    /// `^superscript^`.
    #[must_use]
    pub const fn superscript(mut self, enabled: bool) -> Self {
        self.superscript = enabled;
        self
    }

    /// `~subscript~`. With strikethrough on, `~~text~~` still
    /// strikes through.
    #[must_use]
    pub const fn subscript(mut self, enabled: bool) -> Self {
        self.subscript = enabled;
        self
    }

    /// Obsidian-style `[[wikilinks]]`.
    #[must_use]
    pub const fn wikilinks(mut self, enabled: bool) -> Self {
        self.wikilinks = enabled;
        self
    }

    /// GitHub alert blockquotes: `> [!NOTE]`, `[!TIP]`,
    /// `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`.
    #[must_use]
    pub const fn alerts(mut self, enabled: bool) -> Self {
        self.alerts = enabled;
        self
    }

    /// External `http(s)` links open in a new tab with
    /// `rel="noopener noreferrer"`. Without this, external links
    /// still get `rel="noopener noreferrer"` but stay in the tab.
    #[must_use]
    pub const fn external_links_new_tab(mut self, enabled: bool) -> Self {
        self.external_links_new_tab = enabled;
        self
    }

    /// The raw-HTML and sanitization policy. The default escapes
    /// raw HTML and is safe for untrusted input.
    #[must_use]
    pub const fn sanitizer(mut self, sanitizer: Sanitizer) -> Self {
        self.sanitizer = sanitizer;
        self
    }

    /// Cap one document at this many bytes. A larger input fails
    /// with [`MarkdownError::TooLarge`](crate::MarkdownError::TooLarge)
    /// in `render_document`, and renders as escaped text in the
    /// infallible `render`.
    #[must_use]
    pub const fn max_input_bytes(mut self, bytes: usize) -> Self {
        self.max_input_bytes = bytes;
        self
    }

    pub(crate) const fn tables_enabled(&self) -> bool {
        self.tables
    }
    pub(crate) const fn strikethrough_enabled(&self) -> bool {
        self.strikethrough
    }
    pub(crate) const fn task_lists_enabled(&self) -> bool {
        self.task_lists
    }
    pub(crate) const fn footnotes_enabled(&self) -> bool {
        self.footnotes
    }
    pub(crate) const fn autolinks_enabled(&self) -> bool {
        self.autolinks
    }
    pub(crate) const fn heading_anchors_enabled(&self) -> bool {
        self.heading_anchors
    }
    pub(crate) const fn heading_permalinks_enabled(&self) -> bool {
        self.heading_permalinks
    }
    pub(crate) const fn heading_attributes_enabled(&self) -> bool {
        self.heading_attributes
    }
    pub(crate) const fn front_matter_enabled(&self) -> bool {
        self.front_matter
    }
    pub(crate) const fn smart_punctuation_enabled(&self) -> bool {
        self.smart_punctuation
    }
    pub(crate) const fn definition_lists_enabled(&self) -> bool {
        self.definition_lists
    }
    pub(crate) const fn math_enabled(&self) -> bool {
        self.math
    }
    pub(crate) const fn superscript_enabled(&self) -> bool {
        self.superscript
    }
    pub(crate) const fn subscript_enabled(&self) -> bool {
        self.subscript
    }
    pub(crate) const fn wikilinks_enabled(&self) -> bool {
        self.wikilinks
    }
    pub(crate) const fn alerts_enabled(&self) -> bool {
        self.alerts
    }
    pub(crate) const fn external_links_new_tab_enabled(&self) -> bool {
        self.external_links_new_tab
    }
    pub(crate) const fn sanitizer_policy(&self) -> Sanitizer {
        self.sanitizer
    }
    pub(crate) const fn input_byte_cap(&self) -> usize {
        self.max_input_bytes
    }
}
