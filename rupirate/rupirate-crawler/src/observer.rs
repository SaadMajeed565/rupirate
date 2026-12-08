//! Observers: what the crawler calls as it works.

use crate::{CrawlProgress, CrawlerError, FinishReason, Page, ResourceType};

/// Something that observes crawled pages. Implement this to collect,
/// store or inspect pages as they are fetched.
///
/// The trait requires [`Send`] because a crawl with
/// `concurrency` above 1 runs worker threads that share the
/// observer behind a lock.
pub trait Observer: Send {
    /// Called for every successfully fetched page (any status code).
    fn on_page(&mut self, page: &Page);
    /// Called when a request fails (network error, timeout, ...).
    fn on_error(&mut self, _url: &str, _error: &CrawlerError) {}
    /// Called right before a URL is requested. `link_text` and
    /// `resource_type` describe how the URL was found; both are
    /// `None` for the start URL.
    fn on_will_crawl(
        &mut self,
        _url: &str,
        _link_text: Option<&str>,
        _resource_type: Option<ResourceType>,
    ) {
    }
    /// Called once when the crawl finishes, with the reason it
    /// stopped and the final progress.
    fn on_finished(&mut self, _reason: FinishReason, _progress: &CrawlProgress) {}
}
