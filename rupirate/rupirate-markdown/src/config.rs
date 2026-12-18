use laravel::config::Section;

use crate::error::MarkdownError;
use crate::options::{MarkdownOptions, Sanitizer};

/// Configuration for the Markdown package, read from the
/// environment.
///
/// The defaults are GitHub-flavored Markdown with raw HTML escaped,
/// safe for untrusted input. Applications override the section in
/// `src/config/` like any other section, or build a
/// [`Markdown`](crate::Markdown) with their own
/// [`MarkdownOptions`] for one surface.
#[derive(Clone, Debug, Section)]
pub struct MarkdownConfig {
    /// What happens to raw HTML in the Markdown: `escape` (shown as
    /// text, the default), `sanitize` (allowlisted tags kept), or
    /// `unsafe` (verbatim, trusted input only).
    #[env("MARKDOWN_RAW_HTML", default = "escape")]
    pub raw_html: String,

    /// Headings get slug `id` anchors.
    #[env("MARKDOWN_HEADING_ANCHORS", default = true)]
    pub heading_anchors: bool,

    /// Append a `#` permalink link inside each heading.
    #[env("MARKDOWN_HEADING_PERMALINKS", default = false)]
    pub heading_permalinks: bool,

    /// Parse and strip `---` front matter blocks.
    #[env("MARKDOWN_FRONT_MATTER", default = true)]
    pub front_matter: bool,

    /// Bare URLs and email addresses become links.
    #[env("MARKDOWN_AUTOLINKS", default = true)]
    pub autolinks: bool,

    /// External links open in a new tab.
    #[env("MARKDOWN_EXTERNAL_LINKS_NEW_TAB", default = false)]
    pub external_links_new_tab: bool,

    /// Register the `.md` view engine, so `view("about")` can
    /// render `resources/views/about.md`. Note the framework tries
    /// the most recently registered extension first, so an
    /// `about.md` beside an `about.html` wins; turn this off if
    /// that surprises you.
    #[env("MARKDOWN_VIEW_ENGINE", default = true)]
    pub view_engine: bool,

    /// The largest document, in bytes.
    #[env("MARKDOWN_MAX_INPUT_BYTES", default = 4194304)]
    pub max_input_bytes: usize,
}

impl MarkdownConfig {
    /// Turn the section into renderer options. An unknown
    /// `MARKDOWN_RAW_HTML` value is an error, never a silent
    /// downgrade of the policy.
    pub fn options(&self) -> Result<MarkdownOptions, MarkdownError> {
        Ok(MarkdownOptions::default()
            .sanitizer(Sanitizer::parse(&self.raw_html)?)
            .heading_anchors(self.heading_anchors)
            .heading_permalinks(self.heading_permalinks)
            .front_matter(self.front_matter)
            .autolinks(self.autolinks)
            .external_links_new_tab(self.external_links_new_tab)
            .max_input_bytes(self.max_input_bytes))
    }
}
