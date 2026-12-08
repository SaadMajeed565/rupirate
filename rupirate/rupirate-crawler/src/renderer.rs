//! JavaScript rendering: fetch pages that need a browser.
//!
//! The crawler does not bundle a browser. To crawl JavaScript
//! rendered sites, implement [`JavaScriptRenderer`] (for example on
//! top of `rupirate-browsershot`) and pass it to
//! [`crate::Crawler::execute_javascript`]. The renderer gets the
//! URL and returns the rendered page; the crawler then extracts
//! links from the rendered HTML exactly as from a plain fetch.

use crate::CrawlerError;

/// A page rendered by a JavaScript renderer.
#[derive(Debug, Clone)]
pub struct RenderedPage {
    /// HTTP status code of the rendered page.
    pub status: u16,
    /// The rendered HTML.
    pub body: String,
}

/// Render a URL with JavaScript (usually in a headless browser) and
/// return the resulting HTML.
pub trait JavaScriptRenderer: Send + Sync {
    /// Render `url` and return the rendered page.
    fn render(&self, url: &str) -> Result<RenderedPage, CrawlerError>;
}
