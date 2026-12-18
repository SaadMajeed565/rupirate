use std::fmt;

/// What went wrong rendering Markdown.
///
/// Rendering itself does not fail: malformed Markdown renders as
/// best-effort HTML, as CommonMark requires. The failures are a
/// document over the size cap and front matter that does not parse,
/// both reported by `render_document`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownError {
    /// The input is larger than the configured cap.
    TooLarge {
        /// The input size in bytes.
        bytes: usize,
        /// The configured cap in bytes.
        cap: usize,
    },
    /// The front matter block is not valid in the supported YAML
    /// subset. The message names the line.
    FrontMatter(String),
    /// A configuration value is invalid, such as an unknown
    /// `MARKDOWN_RAW_HTML` spelling.
    Config(String),
}

impl MarkdownError {
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self::Config(message.into())
    }
}

impl fmt::Display for MarkdownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { bytes, cap } => {
                write!(
                    f,
                    "markdown document is {bytes} bytes; the cap is {cap} bytes"
                )
            }
            Self::FrontMatter(message) => write!(f, "invalid front matter: {message}"),
            Self::Config(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for MarkdownError {}
