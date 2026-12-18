//! Shared value types: pages, extracted URLs, progress, finish reasons.

use std::time::Duration;

/// What kind of resource an extracted URL is. Mirrors the
/// `ResourceType` enum of Spatie's crawler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceType {
    /// A navigable link (`<a>`, `<link rel="next|prev">`).
    Link,
    /// An image (`<img src>`, `<img data-src>`).
    Image,
    /// A script (`<script src>`, `<link rel="modulepreload">`).
    Script,
    /// A stylesheet (`<link rel="stylesheet">` and friends).
    Stylesheet,
    /// An Open Graph / Twitter card image (`og:image`, `twitter:image`).
    OpenGraphImage,
}

/// One URL extracted from a page by a [`crate::UrlParser`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedUrl {
    /// The absolute URL.
    pub url: String,
    /// The link text, for links (`<a>...</a>`), if any.
    pub link_text: Option<String>,
    /// What kind of resource this is.
    pub resource_type: ResourceType,
    /// Set when the link could not be parsed into a URL. The raw
    /// link text stays in [`ExtractedUrl::url`]; the crawl reports
    /// it through the observer instead of queueing it.
    pub malformed_reason: Option<String>,
}

/// A fetched page.
#[derive(Debug, Clone)]
pub struct Page {
    /// The page's URL (after redirects).
    pub url: String,
    /// HTTP status code.
    pub status: u16,
    /// The raw response body.
    pub body: String,
    /// Links found on the page (absolute URLs), in document order.
    /// Only [`ResourceType::Link`] URLs are listed here; other
    /// resource types are still crawled when the parser extracts
    /// them, and show up in [`crate::Crawler::found_urls`].
    pub links: Vec<String>,
    /// Response headers, as `(name, value)` pairs in received order.
    pub headers: Vec<(String, String)>,
    /// Link depth of this page from the start URL (0 = start page).
    pub depth: usize,
    /// The page this page was linked from, if any.
    pub found_on_url: Option<String>,
    /// The link text that pointed at this page, if any.
    pub link_text: Option<String>,
    /// What kind of resource this page is.
    pub resource_type: ResourceType,
    /// How long the request took.
    pub response_time: Duration,
}

/// One URL in the crawl queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrawlUrl {
    /// The absolute URL (fragment removed).
    pub url: String,
    /// Link depth from the start URL (0 = start page).
    pub depth: usize,
    /// The page this URL was found on, if any.
    pub found_on_url: Option<String>,
    /// The link text that pointed at this URL, if any.
    pub link_text: Option<String>,
    /// What kind of resource this URL is.
    pub resource_type: ResourceType,
}

impl CrawlUrl {
    /// Create a queue entry for `url` at `depth`.
    pub fn new(url: impl Into<String>, depth: usize) -> Self {
        Self {
            url: url.into(),
            depth,
            found_on_url: None,
            link_text: None,
            resource_type: ResourceType::Link,
        }
    }

    /// Record the page this URL was found on.
    pub fn with_found_on_url(mut self, found_on_url: impl Into<String>) -> Self {
        self.found_on_url = Some(found_on_url.into());
        self
    }

    /// Record the link text that pointed at this URL.
    pub fn with_link_text(mut self, link_text: impl Into<String>) -> Self {
        self.link_text = Some(link_text.into());
        self
    }

    /// Set what kind of resource this URL is.
    pub fn with_resource_type(mut self, resource_type: ResourceType) -> Self {
        self.resource_type = resource_type;
        self
    }
}

impl ExtractedUrl {
    /// A successfully extracted URL of the given resource type.
    pub fn new(url: impl Into<String>, resource_type: ResourceType) -> Self {
        Self {
            url: url.into(),
            link_text: None,
            resource_type,
            malformed_reason: None,
        }
    }

    /// A successfully extracted navigable link.
    pub fn link(url: impl Into<String>) -> Self {
        Self::new(url, ResourceType::Link)
    }

    /// Whether this extraction failed to parse into a URL.
    pub fn is_malformed(&self) -> bool {
        self.malformed_reason.is_some()
    }
}

impl Page {
    /// Whether the status is 2xx.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Whether the status is 3xx (a redirect that was not
    /// followed, e.g. past the redirect limit or to a blocked
    /// host).
    pub fn is_redirect(&self) -> bool {
        (300..400).contains(&self.status)
    }

    /// The first value of response header `name`
    /// (case-insensitive), if present.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The response `Content-Type`, if the server sent one.
    pub fn content_type(&self) -> Option<&str> {
        self.header("content-type")
    }
}

/// One crawled URL, as returned by [`crate::Crawler::found_urls`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundUrl {
    /// The crawled URL (after redirects).
    pub url: String,
    /// The page this URL was found on, if any.
    pub found_on_url: Option<String>,
    /// The link text that pointed at this URL, if any.
    pub link_text: Option<String>,
    /// What kind of resource this URL is.
    pub resource_type: ResourceType,
    /// Link depth from the start URL (0 = start page).
    pub depth: usize,
}

/// Live crawl statistics, passed to observers and callbacks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CrawlProgress {
    /// Unique URLs discovered so far (visited, queued, or skipped).
    pub urls_found: usize,
    /// URLs processed so far (crawled + failed).
    pub urls_processed: usize,
    /// Pages fetched so far.
    pub urls_crawled: usize,
    /// Requests that failed outright so far.
    pub urls_failed: usize,
}

/// Why a crawl stopped, returned in [`crate::CrawlReport`] and
/// passed to [`crate::Observer::on_finished`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FinishReason {
    /// The queue drained: every discovered URL was processed.
    #[default]
    Completed,
    /// The page limit (`max_pages` or `limit_per_execution`) was hit.
    CrawlLimitReached,
    /// The time limit (`time_limit` or `time_limit_per_execution`)
    /// was hit.
    TimeLimitReached,
    /// The `should_stop` callback asked to stop.
    Interrupted,
}

/// A faked response for [`Crawler::fake`]: no HTTP is performed for
/// URLs in the fake map.
#[derive(Debug, Clone)]
pub struct FakeResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response body.
    pub body: String,
    /// Content type, e.g. `"text/html"`. Defaults to no header,
    /// which is treated as HTML.
    pub content_type: Option<String>,
}

impl FakeResponse {
    /// A 200 HTML response.
    pub fn html(body: impl Into<String>) -> Self {
        Self {
            status: 200,
            body: body.into(),
            content_type: Some("text/html".to_string()),
        }
    }

    /// A response with a status and a body.
    pub fn new(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            body: body.into(),
            content_type: None,
        }
    }

    /// Set the content type.
    pub fn with_content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }
}

/// Summary of a finished crawl.
#[derive(Debug, Clone, Default)]
pub struct CrawlReport {
    /// Pages fetched (including error pages that still got a response).
    pub pages_crawled: usize,
    /// Requests that failed outright.
    pub pages_failed: usize,
    /// Unique URLs seen (visited or queued).
    pub urls_seen: usize,
    /// Why the crawl stopped.
    pub finish_reason: FinishReason,
}
