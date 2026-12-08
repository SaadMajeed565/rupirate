//! Crawl profiles: which discovered URLs should be crawled.
//!
//! A profile decides per URL. The crawler also applies the
//! `always_crawl` / `never_crawl` wildcard patterns first: a URL
//! matching a `never` pattern is never crawled, a URL matching an
//! `always` pattern is crawled even when the profile says no.

use url::Url;

/// Decides whether a discovered URL should be crawled. `base_url`
/// is the start URL, so profiles that compare hosts (like
/// [`CrawlInternalUrls`]) do not need the base at construction time.
pub trait CrawlProfile: Send + Sync {
    /// Should `url` be crawled? `base_url` is the crawl's start URL.
    fn should_crawl(&self, url: &str, base_url: &str) -> bool;
}

/// A profile that crawls every URL it is offered.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrawlAllUrls;

impl CrawlProfile for CrawlAllUrls {
    fn should_crawl(&self, _url: &str, _base_url: &str) -> bool {
        true
    }
}

/// A profile that only crawls URLs on the same host as the start
/// URL. This is the crawler's default profile.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrawlInternalUrls {
    match_www: bool,
    include_subdomains: bool,
}

impl CrawlInternalUrls {
    /// Only the exact same host.
    pub fn new() -> Self {
        Self::default()
    }

    /// Treat `example.com` and `www.example.com` as the same host,
    /// in both directions.
    pub fn match_www(mut self, match_www: bool) -> Self {
        self.match_www = match_www;
        self
    }

    /// Also crawl subdomains of the start host
    /// (`blog.example.com` when starting from `example.com`).
    pub fn include_subdomains(mut self, include_subdomains: bool) -> Self {
        self.include_subdomains = include_subdomains;
        self
    }
}

impl CrawlProfile for CrawlInternalUrls {
    fn should_crawl(&self, url: &str, base_url: &str) -> bool {
        let (Ok(url), Ok(base)) = (Url::parse(url), Url::parse(base_url)) else {
            return false;
        };
        let (Some(mut host), Some(mut base_host)) = (url.host_str(), base.host_str()) else {
            return false;
        };
        if self.match_www {
            host = host.strip_prefix("www.").unwrap_or(host);
            base_host = base_host.strip_prefix("www.").unwrap_or(base_host);
        }
        if host == base_host {
            return true;
        }
        if self.include_subdomains {
            return host.ends_with(&format!(".{base_host}"));
        }
        false
    }
}

/// Match `value` against a `*` wildcard pattern. `*` matches any
/// run of characters, including an empty run. A pattern without `*`
/// must equal the value exactly.
pub fn wildcard_matches(pattern: &str, value: &str) -> bool {
    if !pattern.contains('*') {
        return pattern == value;
    }
    let segments: Vec<&str> = pattern.split('*').collect();
    let mut rest = value;
    for (i, seg) in segments.iter().enumerate() {
        if seg.is_empty() {
            continue;
        }
        let last = i == segments.len() - 1;
        if i == 0 {
            if !rest.starts_with(seg) {
                return false;
            }
            rest = &rest[seg.len()..];
        } else if last {
            return rest.ends_with(seg);
        } else {
            match rest.find(seg) {
                Some(idx) => rest = &rest[idx + seg.len()..],
                None => return false,
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_urls_match_exact_host_only() {
        let profile = CrawlInternalUrls::new();
        assert!(profile.should_crawl("https://example.com/a", "https://example.com/"));
        assert!(!profile.should_crawl("https://www.example.com/a", "https://example.com/"));
        assert!(!profile.should_crawl("https://blog.example.com/a", "https://example.com/"));
        assert!(!profile.should_crawl("https://other.com/a", "https://example.com/"));
        assert!(!profile.should_crawl("not a url", "https://example.com/"));
    }

    #[test]
    fn internal_urls_match_www_both_ways() {
        let profile = CrawlInternalUrls::new().match_www(true);
        assert!(profile.should_crawl("https://www.example.com/a", "https://example.com/"));
        assert!(profile.should_crawl("https://example.com/a", "https://www.example.com/"));
        assert!(!profile.should_crawl("https://blog.example.com/a", "https://example.com/"));
    }

    #[test]
    fn internal_urls_include_subdomains() {
        let profile = CrawlInternalUrls::new().include_subdomains(true);
        assert!(profile.should_crawl("https://blog.example.com/a", "https://example.com/"));
        assert!(profile.should_crawl("https://deep.blog.example.com/a", "https://example.com/"));
        assert!(!profile.should_crawl("https://example.com.evil.com/a", "https://example.com/"));
        assert!(!profile.should_crawl("https://notexample.com/a", "https://example.com/"));
    }

    #[test]
    fn wildcard_matching() {
        assert!(wildcard_matches(
            "*/admin*",
            "https://example.com/admin/users"
        ));
        assert!(wildcard_matches("*/admin*", "https://example.com/admin"));
        // `*` matches any run, so /administrator matches too:
        // this is fnmatch behaviour, the same as upstream.
        assert!(wildcard_matches(
            "*/admin*",
            "https://example.com/administrator"
        ));
        assert!(wildcard_matches(
            "https://example.com/*",
            "https://example.com/"
        ));
        assert!(wildcard_matches("*", "anything at all"));
        assert!(wildcard_matches(
            "https://example.com/a",
            "https://example.com/a"
        ));
        assert!(!wildcard_matches(
            "https://example.com/a",
            "https://example.com/b"
        ));
        assert!(wildcard_matches("a*b*b", "abb"));
        assert!(!wildcard_matches("a*b*b", "ab"));
        assert!(wildcard_matches(
            "*/critical-page*",
            "https://example.com/critical-page-2"
        ));
    }
}
