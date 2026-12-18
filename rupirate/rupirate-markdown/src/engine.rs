use std::sync::Arc;

use laravel::view::{Engine, Html, Template, TemplateError};

use crate::markdown::Markdown;

/// The `.md` view engine: `resources/views/about.md` renders
/// through the application's [`Markdown`] renderer, front matter
/// stripped, heading anchors and all.
///
/// The provider registers it when `MARKDOWN_VIEW_ENGINE` is on.
/// Markdown views are static documents: view data is not
/// interpolated into them. For a page that mixes data and Markdown,
/// render the Markdown in the handler and pass it to a template
/// with `with_html`, or use the `markdown` MiniJinja filter.
pub struct MarkdownEngine {
    markdown: Arc<Markdown>,
}

impl MarkdownEngine {
    /// An engine rendering through this renderer.
    #[must_use]
    pub const fn new(markdown: Arc<Markdown>) -> Self {
        Self { markdown }
    }
}

impl Engine for MarkdownEngine {
    fn render(&self, template: &Template<'_>) -> laravel::Result<Html> {
        if let Some(block) = template.block() {
            return Err(TemplateError::new(
                format!("markdown views have no blocks; `{block}` cannot be rendered alone"),
                template.path(),
            )
            .into());
        }
        let source = template.source()?;
        if template.is_plain_text() {
            return Ok(Html::raw(self.markdown.to_text(&source)));
        }
        let document =
            self.markdown
                .render_document(&source)
                .map_err(|error| -> laravel::Error {
                    TemplateError::new(error.to_string(), template.path()).into()
                })?;
        Ok(document.into_html())
    }
}
