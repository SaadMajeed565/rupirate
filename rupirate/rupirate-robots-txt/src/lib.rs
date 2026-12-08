//! Parse and generate `robots.txt` files, and answer the question every
//! crawler asks: *am I allowed to fetch this URL?*
//!
//! The crate mirrors Spatie's `robots-txt` family (the PHP package and its
//! Rust port): [`RobotsTxt`] parses the file, [`RobotsMeta`] reads a page's
//! robots meta tag, [`RobotsHeaders`] reads `X-Robots-Tag` response headers,
//! and [`Robots`] checks all three together over HTTP. [`RobotsTxtBuilder`]
//! generates a document. Two extras beyond upstream are kept: sitemap
//! directives are collected ([`RobotsTxt::sitemaps`]) and documents can be
//! built and rendered back to text ([`RobotsTxt::to_text`]).
//!
//! ```rust
//! use rupirate_robots_txt::RobotsTxt;
//!
//! let robots = RobotsTxt::parse("User-agent: *\nDisallow: /private/\n");
//! assert!(!robots.is_allowed("*", "/private/file.html"));
//! assert!(robots.is_allowed("*", "/public/file.html"));
//! ```

mod headers;
mod meta;
mod robots;
mod txt;

use std::io::Read;

pub use headers::RobotsHeaders;
pub use meta::RobotsMeta;
pub use robots::Robots;
pub use txt::{Disallow, GroupBuilder, RobotsTxt, RobotsTxtBuilder};

use thiserror::Error;

/// The largest source this crate reads in one go, in bytes.
///
/// RFC 9309 section 2.3 recommends crawlers fetch at most 500 KiB of a
/// robots.txt file; the same cap is applied here to local files, HTTP
/// robots.txt responses, and pages read by [`Robots`], so a hostile or
/// misconfigured server cannot make a caller buffer an unbounded body.
pub const MAX_SOURCE_BYTES: usize = 512_000;

/// A source could not be read, a URL could not be fetched, or a URL could
/// not be parsed.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum Error {
    /// A local file could not be read, or was not valid UTF-8.
    #[error("could not read source: {0}")]
    Io(#[from] std::io::Error),
    /// An HTTP request failed, including non-success response statuses.
    #[error("could not read URL: {0}")]
    Http(#[from] reqwest::Error),
    /// A page URL used for robots.txt discovery was invalid.
    #[error("invalid URL: {0}")]
    Url(#[from] url::ParseError),
    /// The source is larger than [`MAX_SOURCE_BYTES`] bytes.
    #[error("source exceeds the {limit} byte size limit")]
    TooLarge {
        /// The byte limit that was exceeded.
        limit: usize,
    },
}

/// The pre-loop name of [`Error`], kept so existing code keeps compiling.
pub type RobotsTxtError = Error;

/// Read a local file or HTTP(S) URL, returning the body and, for HTTP
/// responses, the response headers as `"Name: value"` lines.
///
/// HTTP requests carry `user_agent`, time out after 60 seconds, and follow
/// at most ten redirects (reqwest's default). Bodies larger than
/// [`MAX_SOURCE_BYTES`] are rejected with [`Error::TooLarge`] instead of
/// being buffered. Only fetch URLs you trust: like upstream, this does not
/// filter private network destinations.
pub(crate) fn read_source(source: &str, user_agent: &str) -> Result<(String, Vec<String>), Error> {
    if source.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    }) {
        let response = reqwest::blocking::Client::builder()
            .user_agent(user_agent)
            .timeout(std::time::Duration::from_secs(60))
            .build()?
            .get(source)
            .send()?
            .error_for_status()?;
        let mut headers = Vec::new();
        for (name, value) in response.headers() {
            headers.push(format!(
                "{name}: {}",
                String::from_utf8_lossy(value.as_bytes())
            ));
        }
        let mut body = Vec::new();
        response
            .take((MAX_SOURCE_BYTES + 1) as u64)
            .read_to_end(&mut body)?;
        if body.len() > MAX_SOURCE_BYTES {
            return Err(Error::TooLarge {
                limit: MAX_SOURCE_BYTES,
            });
        }
        // Pages in the wild are not always UTF-8; the meta tag and
        // robots.txt syntax this crate scans for are ASCII, so lossy
        // decoding is safe here where strict decoding would fail the read.
        Ok((String::from_utf8_lossy(&body).into_owned(), headers))
    } else {
        let file = std::fs::File::open(source)?;
        let mut bytes = Vec::new();
        file.take((MAX_SOURCE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_SOURCE_BYTES {
            return Err(Error::TooLarge {
                limit: MAX_SOURCE_BYTES,
            });
        }
        // Local files must be UTF-8, matching upstream.
        Ok((
            String::from_utf8(bytes)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?,
            Vec::new(),
        ))
    }
}
