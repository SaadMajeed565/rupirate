//! A small web crawler: fetch pages, follow links, observe responses.
//!
//! [`Crawler`] starts from one URL, fetches pages with a blocking HTTP
//! client, extracts links with the configured [`UrlParser`], and calls
//! an [`Observer`] for every response. Depth, page count, time limits,
//! same-host-only crawling, `robots.txt`, profiles, throttles and a
//! politeness delay are configurable. This mirrors Spatie's Crawler
//! package for Laravel PHP, rebuilt natively in Rust. It is not
//! affiliated with Spatie or Laravel.
//!
//! ```rust
//! use rupirate_crawler::{Crawler, CrawlReport, Observer, Page};
//! use std::io::{Read, Write};
//! use std::net::TcpListener;
//! use std::thread;
//!
//! struct Collector(Vec<String>);
//!
//! impl Observer for Collector {
//!     fn on_page(&mut self, page: &Page) {
//!         self.0.push(page.url.clone());
//!     }
//! }
//!
//! // A one-page site on localhost. The crawler blocks non-public hosts by
//! // default (SSRF protection), so a local test server opts in explicitly.
//! let listener = TcpListener::bind("127.0.0.1:0").unwrap();
//! let port = listener.local_addr().unwrap().port();
//! thread::spawn(move || {
//!     // Serve a few requests: the crawler fetches /robots.txt
//!     // first, then the page.
//!     for mut stream in listener.incoming().take(4).flatten() {
//!         let mut buf = [0u8; 1024];
//!         let _ = stream.read(&mut buf);
//!         let body = "<p>hello</p>";
//!         let _ = stream.write_all(
//!             format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body)
//!                 .as_bytes(),
//!         );
//!     }
//! });
//!
//! let mut seen = Collector(vec![]);
//! let report: CrawlReport = Crawler::new()
//!     .allow_private_hosts(true)
//!     .max_pages(1)
//!     .crawl(&format!("http://127.0.0.1:{port}/"), &mut seen)
//!     .unwrap();
//! assert_eq!(report.pages_crawled, 1);
//! assert_eq!(seen.0.len(), 1);
//! ```

mod crawler;
mod error;
mod observer;
mod parser;
mod profile;
mod queue;
mod renderer;
mod robots;
mod ssrf;
mod throttle;
mod types;

pub use crawler::Crawler;
pub use error::CrawlerError;
pub use observer::Observer;
pub use parser::{extract_links, LinkUrlParser, SitemapUrlParser, UrlParser};
pub use profile::{wildcard_matches, CrawlAllUrls, CrawlInternalUrls, CrawlProfile};
pub use queue::{ArrayCrawlQueue, CrawlQueue};
pub use renderer::{JavaScriptRenderer, RenderedPage};
pub use robots::RobotsRules;
pub use throttle::{AdaptiveThrottle, Throttle};
pub use types::{
    CrawlProgress, CrawlReport, CrawlUrl, ExtractedUrl, FakeResponse, FinishReason, FoundUrl, Page,
    ResourceType,
};
