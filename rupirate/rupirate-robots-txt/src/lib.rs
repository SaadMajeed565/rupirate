//! Parse and generate `robots.txt` files, and answer the question every
//! crawler asks: *am I allowed to fetch this URL?*
//!
//! [`RobotsTxt`] parses the file, [`RobotsMeta`] reads a page's robots
//! meta tag, [`RobotsHeaders`] reads `X-Robots-Tag` response headers, and
//! [`Robots`] checks all three together over HTTP. [`RobotsTxtBuilder`]
//! generates a document, sitemap directives are collected
//! ([`RobotsTxt::sitemaps`]), and a parsed document renders back to text
//! ([`RobotsTxt::to_text`]).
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
    /// A strict URL entry point was given a private, loopback, or
    /// otherwise non-public destination (SSRF guard).
    #[error("blocked private or non-public destination: {0}")]
    BlockedAddress(String),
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

/// Whether a URL's host is a non-public literal (private, loopback,
/// link-local incl. cloud metadata, CGNAT, reserved, multicast,
/// IPv4-mapped/transition IPv6) or a localhost name. Hostnames that
/// resolve to private addresses (DNS rebinding) cannot be judged
/// here; see the strict entry points' docs.
pub(crate) fn url_host_is_non_public(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip_is_non_public(std::net::IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => ip_is_non_public(std::net::IpAddr::V6(ip)),
        Some(url::Host::Domain(domain)) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            domain == "localhost" || domain.ends_with(".localhost")
        }
        None => true,
    }
}

fn ip_is_non_public(addr: std::net::IpAddr) -> bool {
    match addr {
        std::net::IpAddr::V4(ip) => {
            let o = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || ip.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
                || (o[0] == 192 && o[1] == 88 && o[2] == 99) // 192.88.99.0/24 6to4 relay
                || o[0] >= 240
        }
        std::net::IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return ip_is_non_public(std::net::IpAddr::V4(v4));
            }
            let seg = ip.segments();
            // 6to4 embedding a non-public IPv4 (2002:7f00:1::).
            if seg[0] == 0x2002 {
                let v4 = std::net::Ipv4Addr::new(
                    (seg[1] >> 8) as u8,
                    seg[1] as u8,
                    (seg[2] >> 8) as u8,
                    seg[2] as u8,
                );
                if ip_is_non_public(std::net::IpAddr::V4(v4)) {
                    return true;
                }
            }
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
                || (seg[0] & 0xffc0) == 0xfec0
                || (seg[0] == 0x2001 && seg[1] == 0x0db8)
                || (seg[0] == 0x2001 && seg[1] == 0x0000)
                || (seg[0] == 0x2001 && seg[1] == 0x0002)
                || (seg[0] == 0x2001 && (seg[1] & 0xfff0) == 0x0010) // ORCHID /28
                || (seg[0] == 0x2001 && (seg[1] & 0xfff0) == 0x0020) // ORCHIDv2 /28
                || (seg[0] == 0x3fff && (seg[1] & 0xf000) == 0) // documentation 3fff::/20
                || (seg[0] == 0x0064 && seg[1] == 0xff9b)
                || (seg[0] & 0xe000) != 0x2000
        }
    }
}

/// Strict-URL guard: HTTP(S) only, and no non-public literal host.
pub(crate) fn require_public_http_url(source: &str) -> Result<(), Error> {
    require_http_url(source)?;
    let parsed = url::Url::parse(source)?;
    if url_host_is_non_public(&parsed) {
        return Err(Error::BlockedAddress(source.to_string()));
    }
    Ok(())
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

/// Like [`read_source`], but for caller-supplied URLs: non-public
/// literal hosts are refused, and every redirect hop is re-checked
/// so a public URL cannot bounce the fetch onto a private address.
pub(crate) fn read_public_url_source(
    source: &str,
    user_agent: &str,
    timeout: std::time::Duration,
) -> Result<(String, Vec<String>), Error> {
    require_public_http_url(source)?;
    read_source_inner(source, user_agent, timeout, true)
}

pub(crate) fn read_source_with_timeout(
    source: &str,
    user_agent: &str,
    timeout: std::time::Duration,
) -> Result<(String, Vec<String>), Error> {
    read_source_inner(source, user_agent, timeout, false)
}

fn read_source_inner(
    source: &str,
    user_agent: &str,
    timeout: std::time::Duration,
    block_private: bool,
) -> Result<(String, Vec<String>), Error> {
    if user_agent.chars().any(|c| c.is_control()) {
        return Err(Error::InvalidUserAgent);
    }
    if is_http_url(source) {
        let redirect = if block_private {
            reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() > 10
                    || !matches!(attempt.url().scheme(), "http" | "https")
                    || url_host_is_non_public(attempt.url())
                {
                    attempt.error("blocked redirect to a private or non-public destination")
                } else {
                    attempt.follow()
                }
            })
        } else {
            reqwest::redirect::Policy::limited(10)
        };
        let response = reqwest::blocking::Client::builder()
            .user_agent(user_agent)
            .timeout(timeout.clamp(
                std::time::Duration::from_millis(1),
                std::time::Duration::from_secs(600),
            ))
            .redirect(redirect)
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
