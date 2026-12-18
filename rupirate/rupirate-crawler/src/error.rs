//! Errors that can occur while crawling.

use thiserror::Error;

/// Errors that can occur while crawling.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CrawlerError {
    /// The start URL could not be parsed.
    #[error("invalid start URL {0:?}: {1}")]
    InvalidUrl(String, url::ParseError),
    /// A request failed.
    #[error("request to {url} failed: {source}")]
    RequestFailed {
        /// The URL that failed.
        url: String,
        /// The underlying error.
        #[source]
        source: reqwest::Error,
    },
    /// The URL points at a non-public host (loopback, RFC-1918,
    /// link-local, cloud metadata, ...) and private hosts are not
    /// allowed. SSRF protection: the request is never attempted.
    #[error("blocked non-public host for {0}")]
    BlockedHost(String),
    /// The response body exceeded the configured maximum size.
    #[error("response from {url} exceeded the {limit} byte body limit")]
    BodyTooLarge {
        /// The URL that was too large.
        url: String,
        /// The configured limit in bytes.
        limit: usize,
    },
    /// Reading a response body failed.
    #[error("failed reading response from {url}: {source}")]
    ReadFailed {
        /// The URL that failed.
        url: String,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },
    /// A link found on a page could not be parsed into a URL. The
    /// crawl continues; the bad link is reported through
    /// [`crate::Observer::on_error`] and counted as a failed page.
    #[error("malformed URL {url:?} found on {found_on}: {reason}")]
    MalformedUrl {
        /// The raw link text as found on the page.
        url: String,
        /// The page the link was found on.
        found_on: String,
        /// Why the link could not be parsed.
        reason: String,
    },
    /// Fake mode has no response registered for this URL.
    #[error("no fake response registered for {0}")]
    FakeUrlMissing(String),
    /// A builder value could not be used (a bad header name or value,
    /// a bad proxy URL, ...). No request was attempted.
    #[error("invalid crawler configuration: {0}")]
    InvalidConfiguration(String),
}
