use laravel::view::Html;

use crate::error::MarkdownError;
use crate::front_matter::{self, FrontMatter};
use crate::options::MarkdownOptions;
use crate::render;

/// One heading in a rendered document, for building a table of
/// contents. `id` matches the heading's `id` attribute when heading
/// anchors are on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// Heading level, 1 to 6.
    pub level: u8,
    /// The slug id, deduplicated within the document.
    pub id: String,
    /// The heading's plain text.
    pub text: String,
}

/// A rendered document: HTML, its front matter, and its headings.
#[derive(Debug, Clone)]
pub struct Document {
    html: String,
    front_matter: FrontMatter,
    headings: Vec<Heading>,
}

impl Document {
    /// The rendered, sanitized HTML.
    #[must_use]
    pub fn html(&self) -> &str {
        &self.html
    }

    /// The HTML as framework markup, ready for
    /// `view(..).with_html("body", document.into_html())` or a
    /// response. This is safe to display unescaped because the
    /// renderer escaped and sanitized it, under the default policy.
    pub fn into_html(self) -> Html {
        Html::raw(self.html)
    }

    /// The parsed front matter; empty when the document had none.
    #[must_use]
    pub const fn front_matter(&self) -> &FrontMatter {
        &self.front_matter
    }

    /// Every heading, in document order.
    #[must_use]
    pub fn headings(&self) -> &[Heading] {
        &self.headings
    }
}

/// The Markdown renderer service.
///
/// The provider registers one configured from the environment;
/// inject it in a handler, or build your own with different
/// [`MarkdownOptions`] for a specific surface, such as comments
/// versus documentation.
///
/// ```ignore
/// use laravel::container::Inject;
/// use rupirate::markdown::Markdown;
///
/// async fn show(markdown: Inject<Markdown>, post: Post) -> View {
///     let document = markdown.render_document(&post.body).unwrap();
///     view("posts.show", data! { title => post.title })
///         .with_html("body", document.into_html())
/// }
/// ```
#[derive(Debug, Clone, Default)]
pub struct Markdown {
    options: MarkdownOptions,
}

impl Markdown {
    /// A renderer with these options.
    #[must_use]
    pub const fn new(options: MarkdownOptions) -> Self {
        Self { options }
    }

    /// The options this renderer uses.
    #[must_use]
    pub const fn options(&self) -> &MarkdownOptions {
        &self.options
    }

    /// Render Markdown to sanitized HTML. Front matter is stripped
    /// when enabled. This never fails: input over the size cap, or
    /// with front matter that does not parse, renders as escaped
    /// text in a `<pre>` block instead of erroring, so a template
    /// filter can use it directly. Use
    /// [`render_document`](Self::render_document) when you need the
    /// front matter, the headings, or the error.
    #[must_use]
    pub fn render(&self, input: &str) -> String {
        match self.render_document(input) {
            Ok(document) => document.html,
            Err(_) => {
                let mut end = input.len().min(self.options.input_byte_cap());
                while end > 0 && !input.is_char_boundary(end) {
                    end -= 1;
                }
                format!("<pre>{}</pre>\n", render::escape_text(&input[..end]))
            }
        }
    }

    /// Render Markdown to framework markup, ready to display
    /// unescaped. Same policy as [`render`](Self::render).
    pub fn render_html(&self, input: &str) -> Html {
        Html::raw(self.render(input))
    }

    /// Render a document with its front matter and headings.
    ///
    /// # Errors
    ///
    /// Fails when the input is over the configured size cap, or
    /// when a closed front matter block does not parse.
    pub fn render_document(&self, input: &str) -> Result<Document, MarkdownError> {
        if input.len() > self.options.input_byte_cap() {
            return Err(MarkdownError::TooLarge {
                bytes: input.len(),
                cap: self.options.input_byte_cap(),
            });
        }
        let (front_matter, body) = if self.options.front_matter_enabled() {
            match front_matter::split(input) {
                Some(Ok((front_matter, rest))) => (front_matter, rest),
                Some(Err(error)) => return Err(error),
                None => (FrontMatter::new(), input),
            }
        } else {
            (FrontMatter::new(), input)
        };
        let (html, headings) = render::render(body, &self.options);
        Ok(Document {
            html,
            front_matter,
            headings,
        })
    }

    /// Extract plain text: formatting removed, block structure kept
    /// as line breaks, front matter stripped. For excerpts, search
    /// indexes, and meta descriptions.
    #[must_use]
    pub fn to_text(&self, input: &str) -> String {
        // Same input cap as render_document: to_text must not be the
        // unbounded side door around it.
        let mut end = input.len().min(self.options.input_byte_cap());
        while end > 0 && !input.is_char_boundary(end) {
            end -= 1;
        }
        let input = &input[..end];
        let body = if self.options.front_matter_enabled() {
            match front_matter::split(input) {
                Some(Ok((_, rest))) => rest,
                _ => input,
            }
        } else {
            input
        };
        render::to_text(body, &self.options)
    }
}
