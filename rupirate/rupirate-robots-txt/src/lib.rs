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
pub use txt::{
    AgentGroup, BuildError, Decision, Disallow, GroupBuilder, RobotsTxt, RobotsTxtBuilder, Rule,
    RuleKind,
};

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
    /// A strict URL/file entry point was given the other kind of source.
    /// The value is the rejected source.
    #[error("unsupported source (expected an http(s) URL or a local file as documented): {0}")]
    UnsupportedScheme(String),
    /// The configured HTTP User-Agent cannot be sent as a header value
    /// (control characters are header injection).
    #[error("invalid HTTP user agent")]
    InvalidUserAgent,
}

/// One set of robots directives from a meta tag or an `X-Robots-Tag`
/// header, tokenized exactly: `noindexfoo` is not `noindex`, and `none`
/// means both `noindex` and `nofollow`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[must_use]
pub struct RobotsDirectives {
    /// A `noindex` (or `none`) directive is present.
    pub noindex: bool,
    /// A `nofollow` (or `none`) directive is present.
    pub nofollow: bool,
    /// A `none` directive is present.
    pub none: bool,
    /// Every directive token, lowercased, in order, including
    /// parameterized ones such as `max-snippet:5`.
    pub tokens: Vec<String>,
}

impl RobotsDirectives {
    /// Tokenize a directive list such as `"noindex, max-snippet:5"`.
    pub fn parse(value: &str) -> Self {
        let mut out = RobotsDirectives::default();
        // HashSet dedup: a hostile page can carry a 500 KiB content
        // attribute, and a linear scan per token is quadratic there.
        let mut seen = std::collections::HashSet::new();
        for token in value.split(|c: char| c == ',' || c.is_whitespace()) {
            let token = token.trim().trim_end_matches(':').to_ascii_lowercase();
            if token.is_empty() {
                continue;
            }
            match token.as_str() {
                "noindex" => out.noindex = true,
                "nofollow" => out.nofollow = true,
                "none" => {
                    out.none = true;
                    out.noindex = true;
                    out.nofollow = true;
                }
                _ => {}
            }
            if seen.insert(token.clone()) {
                out.tokens.push(token);
            }
        }
        out
    }

    /// Merge another directive set into this one (most restrictive wins),
    /// as search engines combine repeated `X-Robots-Tag` headers.
    pub fn merge(&mut self, other: RobotsDirectives) {
        self.noindex |= other.noindex;
        self.nofollow |= other.nofollow;
        self.none |= other.none;
        let mut seen: std::collections::HashSet<String> = self.tokens.iter().cloned().collect();
        for token in other.tokens {
            if seen.insert(token.clone()) {
                self.tokens.push(token);
            }
        }
    }

    /// Whether indexing is permitted.
    pub fn may_index(&self) -> bool {
        !self.noindex
    }

    /// Whether following links is permitted.
    pub fn may_follow(&self) -> bool {
        !self.nofollow
    }

    /// Whether a directive is present, by name (`"noarchive"`,
    /// `"max-snippet"` matches `max-snippet:5`).
    pub fn has(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        self.tokens
            .iter()
            .any(|t| t == &name || t.strip_prefix(&name).is_some_and(|r| r.starts_with(':')))
    }

    /// The parameter of a directive such as `max-snippet:5`.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.tokens
            .iter()
            .find_map(|t| t.strip_prefix(&name).and_then(|r| r.strip_prefix(':')))
    }
}

/// Whether `source` is an HTTP(S) URL (the only kind fetched over the
/// network; everything else is treated as a local file path).
pub(crate) fn is_http_url(source: &str) -> bool {
    source.split_once("://").is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

/// Reject non-HTTP(S) sources for strict URL entry points, so a caller
/// supplied path cannot be read as a local file.
pub(crate) fn require_http_url(source: &str) -> Result<(), Error> {
    if is_http_url(source) {
        Ok(())
    } else {
        Err(Error::UnsupportedScheme(source.to_string()))
    }
}

/// The pre-0.2 name of [`Error`], kept so existing code keeps compiling.
#[deprecated(since = "0.2.0", note = "use Error")]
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
    read_source_with_timeout(source, user_agent, std::time::Duration::from_secs(60))
}

pub(crate) fn read_source_with_timeout(
    source: &str,
    user_agent: &str,
    timeout: std::time::Duration,
) -> Result<(String, Vec<String>), Error> {
    if user_agent.chars().any(|c| c.is_control()) {
        return Err(Error::InvalidUserAgent);
    }
    if is_http_url(source) {
        let response = reqwest::blocking::Client::builder()
            .user_agent(user_agent)
            .timeout(timeout)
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
