//! Crawl a site and index its pages.
//!
//! The crawl itself runs on [`rupirate_crawler::Crawler`], so SSRF
//! protection (non-public hosts blocked unless opted in), `robots.txt`,
//! politeness delays, and redirect re-checks all come from the crawler
//! crate. This module adds the site-search layer on top: which URLs
//! belong to the site, what gets indexed from each page, and the
//! search profiles that remember a site between runs.
//!
//! A crawl is staged: pages are collected in memory and only committed
//! to the index when the crawl finishes without error. A failed crawl
//! leaves the old index untouched, and a successful re-crawl removes
//! pages the site no longer serves.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use rupirate_crawler::{CrawlProfile, CrawlReport, Crawler, Observer, Page};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::html::extract_page;
use crate::search::{Document, SiteSearch};

/// Crawl errors: the crawler's own errors, plus this crate's profile
/// errors.
#[derive(Debug)]
pub enum CrawlError {
    /// The underlying crawl failed (bad URL, private host, network
    /// error, timeout, ...).
    Crawler(rupirate_crawler::CrawlerError),
    /// No saved profile has this name.
    ProfileNotFound(String),
    /// The profile name breaks the naming rule.
    InvalidProfileName(String),
    /// The start URL is not an `http(s)` URL with a host.
    InvalidUrl(String),
    /// Saving or loading the profiles file failed.
    Io(std::io::Error),
}

impl fmt::Display for CrawlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CrawlError::Crawler(error) => write!(f, "{error}"),
            CrawlError::ProfileNotFound(name) => {
                write!(f, "no site-search profile named `{name}`")
            }
            CrawlError::InvalidProfileName(message) => write!(f, "{message}"),
            CrawlError::InvalidUrl(message) => write!(f, "{message}"),
            CrawlError::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for CrawlError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CrawlError::Crawler(error) => Some(error),
            CrawlError::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<rupirate_crawler::CrawlerError> for CrawlError {
    fn from(error: rupirate_crawler::CrawlerError) -> Self {
        CrawlError::Crawler(error)
    }
}

impl From<std::io::Error> for CrawlError {
    fn from(error: std::io::Error) -> Self {
        CrawlError::Io(error)
    }
}

/// Profile names are lowercase slugs: `[a-z0-9][a-z0-9_-]*`, at most 64
/// characters. The same rule as tenant ids elsewhere in rupirate, so a
/// name is always safe as a file key and in a log line.
pub fn validate_profile_name(name: &str) -> Result<(), CrawlError> {
    if name.is_empty() || name.len() > 64 {
        return Err(CrawlError::InvalidProfileName(
            "profile names are 1-64 characters".to_string(),
        ));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap_or_default();
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(CrawlError::InvalidProfileName(
            "profile names start with a lowercase letter or digit".to_string(),
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(CrawlError::InvalidProfileName(
            "profile names use lowercase letters, digits, `-`, and `_` only".to_string(),
        ));
    }
    Ok(())
}

/// Match a `*` glob against a URL path. `*` crosses `/`, `?` matches
/// one character, everything else matches literally. Matching is
/// case-sensitive: URL paths are. Iterative, with one backtrack point
/// for the last `*`, so a hostile pattern cannot blow up the stack.
pub fn glob_match(pattern: &str, value: &str) -> bool {
    let pattern = pattern.as_bytes();
    let value = value.as_bytes();
    let (mut p, mut v) = (0usize, 0usize);
    let (mut star_p, mut star_v) = (None, 0usize);
    while v < value.len() {
        if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == value[v]) {
            p += 1;
            v += 1;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star_p = Some(p);
            star_v = v;
            p += 1;
        } else if let Some(star) = star_p {
            // Backtrack: let the last `*` swallow one more character.
            p = star + 1;
            star_v += 1;
            v = star_v;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == b'*' {
        p += 1;
    }
    p == pattern.len()
}

/// What to crawl, and what to index from it.
///
/// Every field has a serde default matching [`CrawlConfig::new`], so
/// a hand-edited profiles file that omits a field still loads.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CrawlConfig {
    /// Start URL. Must be `http(s)` with a host.
    pub start_url: String,
    /// URL path globs whose content is not indexed. The pages are
    /// still fetched and their links still followed.
    #[serde(default)]
    pub ignore_urls: Vec<String>,
    /// URL path globs that are never fetched at all.
    #[serde(default)]
    pub do_not_crawl: Vec<String>,
    /// Extra selectors whose subtrees are excluded from indexed text,
    /// on top of the built-ins (`nav`, `footer`, `script`, `style`,
    /// `template`, `[data-no-index]`). Forms: tag, `.class`, `#id`,
    /// `[attr]`.
    #[serde(default)]
    pub ignore_selectors: Vec<String>,
    /// Title suffixes stripped from page titles, e.g. `" - My blog"`.
    #[serde(default)]
    pub strip_title_suffixes: Vec<String>,
    /// Maximum pages fetched per crawl.
    #[serde(default = "default_max_pages")]
    pub max_pages: usize,
    /// Maximum link depth from the start URL.
    #[serde(default = "default_max_depth")]
    pub max_depth: usize,
    /// Maximum crawl time, in seconds.
    #[serde(default = "default_time_limit_secs")]
    pub time_limit_secs: u64,
    /// Pages fetched at once. 1 is sequential and deterministic.
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    /// Milliseconds waited between requests.
    #[serde(default = "default_delay_ms")]
    pub delay_ms: u64,
    /// User-Agent sent with every request.
    #[serde(default = "default_user_agent")]
    pub user_agent: String,
    /// Fetch loopback and private-network hosts. Default `false`:
    /// only use this for a site you own.
    #[serde(default)]
    pub allow_private_hosts: bool,
    /// Honor `robots.txt`. Default `true`.
    #[serde(default = "default_true")]
    pub respect_robots: bool,
}

fn default_max_pages() -> usize {
    10_000
}

fn default_max_depth() -> usize {
    10
}

fn default_time_limit_secs() -> u64 {
    1800
}

fn default_concurrency() -> usize {
    1
}

fn default_delay_ms() -> u64 {
    100
}

fn default_user_agent() -> String {
    "rupirate-site-search".to_string()
}

fn default_true() -> bool {
    true
}

impl CrawlConfig {
    /// Defaults: at most 10,000 pages, depth 10, 30 minutes, one page
    /// at a time, 100 ms between requests, `robots.txt` honored,
    /// private hosts blocked.
    pub fn new(start_url: impl Into<String>) -> Result<Self, CrawlError> {
        let start_url = start_url.into();
        validate_start_url(&start_url)?;
        Ok(Self {
            start_url,
            ignore_urls: Vec::new(),
            do_not_crawl: Vec::new(),
            ignore_selectors: Vec::new(),
            strip_title_suffixes: Vec::new(),
            max_pages: 10_000,
            max_depth: 10,
            time_limit_secs: 1800,
            concurrency: 1,
            delay_ms: 100,
            user_agent: "rupirate-site-search".to_string(),
            allow_private_hosts: false,
            respect_robots: true,
        })
    }

    /// Add URL path globs whose content is not indexed.
    pub fn ignore_urls(mut self, patterns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.ignore_urls
            .extend(patterns.into_iter().map(|p| p.into()));
        self
    }

    /// Add URL path globs that are never fetched.
    pub fn do_not_crawl(mut self, patterns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.do_not_crawl
            .extend(patterns.into_iter().map(|p| p.into()));
        self
    }

    /// Add selectors whose subtrees are excluded from indexed text.
    pub fn ignore_selectors(
        mut self,
        selectors: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.ignore_selectors
            .extend(selectors.into_iter().map(|s| s.into()));
        self
    }

    /// Add title suffixes stripped from page titles.
    pub fn strip_title_suffixes(
        mut self,
        suffixes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.strip_title_suffixes
            .extend(suffixes.into_iter().map(|s| s.into()));
        self
    }

    /// Maximum pages fetched per crawl.
    pub fn max_pages(mut self, pages: usize) -> Self {
        self.max_pages = pages.max(1);
        self
    }

    /// Maximum link depth from the start URL.
    pub fn max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }

    /// Maximum crawl time.
    pub fn time_limit(mut self, limit: Duration) -> Self {
        self.time_limit_secs = limit.as_secs().max(1);
        self
    }

    /// Pages fetched at once.
    pub fn concurrency(mut self, concurrency: usize) -> Self {
        self.concurrency = concurrency.max(1);
        self
    }

    /// Milliseconds waited between requests.
    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay_ms = delay.as_millis() as u64;
        self
    }

    /// User-Agent sent with every request.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Fetch loopback and private-network hosts. Only for a site you
    /// own: a public crawl target must never need this.
    pub fn allow_private_hosts(mut self, allow: bool) -> Self {
        self.allow_private_hosts = allow;
        self
    }

    /// Honor `robots.txt`.
    pub fn respect_robots(mut self, respect: bool) -> Self {
        self.respect_robots = respect;
        self
    }

    /// The start URL's path, for the same-subtree rule.
    fn start_path(&self) -> String {
        Url::parse(&self.start_url)
            .map(|url| url.path().to_string())
            .unwrap_or_default()
    }
}

/// The start URL must be `http(s)` with a host.
fn validate_start_url(start_url: &str) -> Result<(), CrawlError> {
    // The URL is not echoed: it may carry credentials.
    let url = Url::parse(start_url)
        .map_err(|_| CrawlError::InvalidUrl("the crawl URL is not a valid URL".to_string()))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(CrawlError::InvalidUrl(
            "crawl URLs must not contain credentials".to_string(),
        ));
    }
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(CrawlError::InvalidUrl(
            "crawl URLs must use http or https".to_string(),
        ));
    }
    if url.host_str().is_none_or(|host| host.is_empty()) {
        return Err(CrawlError::InvalidUrl("crawl URLs need a host".to_string()));
    }
    Ok(())
}

/// A saved crawl: a name, a start URL, and how to crawl it. Profiles
/// are kept in the profiles file so `site-search:crawl <name>` works
/// in a later process.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchProfile {
    pub name: String,
    pub url: String,
    pub crawl: CrawlConfig,
    /// URLs indexed by the last successful crawl, for stale-page
    /// removal on the next one.
    #[serde(default)]
    pub indexed_urls: Vec<String>,
}

impl SearchProfile {
    /// A profile with default crawl settings for `url`.
    pub fn new(name: impl Into<String>, url: impl Into<String>) -> Result<Self, CrawlError> {
        let name = name.into();
        validate_profile_name(&name)?;
        let url = url.into();
        let crawl = CrawlConfig::new(&url)?;
        Ok(Self {
            name,
            url,
            crawl,
            indexed_urls: Vec::new(),
        })
    }
}

/// What one crawl did.
#[derive(Clone, Debug)]
pub struct CrawlOutcome {
    /// Pages fetched (including error pages that still got a response).
    pub pages_crawled: usize,
    /// Requests that failed outright.
    pub pages_failed: usize,
    /// Pages indexed.
    pub pages_indexed: usize,
    /// Pages fetched but skipped (noindex, ignored URL, non-HTML).
    pub pages_skipped: usize,
    /// Why the crawl stopped, e.g. `Finished` or `CrawlLimitReached`.
    pub finish_reason: String,
}

/// The crawler profile for a site search: same origin as the start
/// URL, under the start URL's path, and not on the do-not-crawl list.
/// `/docs` covers `/docs` and `/docs/child`, but not `/docs-other`.
#[derive(Clone, Debug)]
struct SiteSearchProfile {
    start: Url,
    start_path: String,
    do_not_crawl: Vec<String>,
}

impl SiteSearchProfile {
    fn path_is_under_start(&self, path: &str) -> bool {
        let base = self.start_path.trim_end_matches('/');
        if base.is_empty() {
            return true;
        }
        if path == base {
            return true;
        }
        let prefix = format!("{base}/");
        path.starts_with(&prefix)
    }
}

impl CrawlProfile for SiteSearchProfile {
    fn should_crawl(&self, url: &str, _base_url: &str) -> bool {
        let Ok(candidate) = Url::parse(url) else {
            return false;
        };
        if candidate.scheme() != self.start.scheme() {
            return false;
        }
        if candidate.host_str() != self.start.host_str() {
            return false;
        }
        if candidate.port_or_known_default() != self.start.port_or_known_default() {
            return false;
        }
        if !self.path_is_under_start(candidate.path()) {
            return false;
        }
        if self
            .do_not_crawl
            .iter()
            .any(|pattern| glob_match(pattern, candidate.path()))
        {
            return false;
        }
        true
    }
}

/// Whether the page's `X-Robots-Tag` headers mark it noindex.
fn robots_tag_noindex(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("x-robots-tag")
            && value
                .split(|c: char| c == ',' || c.is_whitespace())
                .any(|token| token.eq_ignore_ascii_case("noindex"))
    })
}

/// Whether the page's `Content-Type` header says HTML. A missing
/// header is treated as HTML: some servers omit it on error pages,
/// and the extractor is harmless on non-HTML text.
fn content_type_is_html(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| {
            let mime = value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            mime == "text/html" || mime == "application/xhtml+xml"
        })
        .unwrap_or(true)
}

fn last_modified(headers: &[(String, String)]) -> Option<String> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("last-modified"))
        .map(|(_, value)| value.clone())
}

/// Collects crawled pages into documents, without touching the index
/// until the crawl succeeds.
struct IndexingObserver<'a> {
    config: &'a CrawlConfig,
    profile: SiteSearchProfile,
    profile_name: Option<&'a str>,
    staged: Vec<Document>,
    indexed_urls: Vec<String>,
    skipped: usize,
}

impl<'a> IndexingObserver<'a> {
    fn index_page(&mut self, page: &Page) {
        if page.status != 200 {
            self.skipped += 1;
            return;
        }
        if !content_type_is_html(&page.headers) {
            self.skipped += 1;
            return;
        }
        if robots_tag_noindex(&page.headers) {
            self.skipped += 1;
            return;
        }
        let Ok(url) = Url::parse(&page.url) else {
            self.skipped += 1;
            return;
        };
        // page.url is the final URL after redirects: recheck it
        // against origin/subtree/do-not-crawl policy, or a redirect
        // off-site (or out of the subtree) gets indexed anyway.
        if !self.profile.should_crawl(&page.url, "") {
            self.skipped += 1;
            return;
        }
        if self
            .config
            .ignore_urls
            .iter()
            .any(|pattern| glob_match(pattern, url.path()))
        {
            self.skipped += 1;
            return;
        }
        let extracted = extract_page(
            &page.body,
            &self.config.ignore_selectors,
            &self.config.strip_title_suffixes,
        );
        if extracted.no_index {
            self.skipped += 1;
            return;
        }
        let title = if extracted.title.is_empty() {
            extracted.h1.clone()
        } else {
            extracted.title
        };
        let mut document =
            Document::new(page.url.clone(), title, extracted.content, page.url.clone())
                .kind("page")
                .description(extracted.description);
        for entry in extracted.entries {
            document = document.entry(entry);
        }
        if let Some(profile) = self.profile_name {
            document = document.extra("profile", profile);
        }
        if let Some(modified) = last_modified(&page.headers) {
            document = document.date_modified(modified);
        }
        self.indexed_urls.push(page.url.clone());
        self.staged.push(document);
    }
}

impl Observer for IndexingObserver<'_> {
    fn on_page(&mut self, page: &Page) {
        self.index_page(page);
    }

    fn on_error(&mut self, _url: &str, _error: &rupirate_crawler::CrawlerError) {}
}

/// Run a crawl and commit its pages to the index on success.
pub(crate) fn crawl_into(
    search: &SiteSearch,
    config: &CrawlConfig,
    profile_name: Option<&str>,
) -> Result<CrawlOutcome, CrawlError> {
    validate_start_url(&config.start_url)?;
    let start = Url::parse(&config.start_url)
        .map_err(|_| CrawlError::InvalidUrl("the crawl URL is not a valid URL".to_string()))?;
    let profile = SiteSearchProfile {
        start: start.clone(),
        start_path: config.start_path(),
        do_not_crawl: config.do_not_crawl.clone(),
    };
    let mut observer = IndexingObserver {
        config,
        profile: profile.clone(),
        profile_name,
        staged: Vec::new(),
        indexed_urls: Vec::new(),
        skipped: 0,
    };
    // The fields are public, so a hand-edited profiles file can hold
    // anything. Clamp to sane bounds before handing them to the
    // crawler, and strip control characters from the user agent.
    let user_agent: String = config
        .user_agent
        .chars()
        .filter(|c| !c.is_control())
        .take(255)
        .collect();
    let report: CrawlReport = Crawler::new()
        .max_pages(config.max_pages.clamp(1, 100_000))
        .max_depth(config.max_depth.min(50))
        .time_limit(Duration::from_secs(config.time_limit_secs.clamp(1, 86_400)))
        .concurrency(config.concurrency.clamp(1, 32))
        .delay(Duration::from_millis(config.delay_ms.min(60_000)))
        .user_agent(if user_agent.is_empty() {
            "rupirate-site-search"
        } else {
            &user_agent
        })
        .allow_private_hosts(config.allow_private_hosts)
        .respect_robots(config.respect_robots)
        .allowed_mime_types(vec!["text/html".to_string()])
        .crawl_profile(profile)
        .crawl(&config.start_url, &mut observer)?;
    let outcome = CrawlOutcome {
        pages_crawled: report.pages_crawled,
        pages_failed: report.pages_failed,
        pages_indexed: observer.staged.len(),
        pages_skipped: observer.skipped,
        finish_reason: format!("{:?}", report.finish_reason),
    };
    let documents = std::mem::take(&mut observer.staged);
    let indexed_urls = std::mem::take(&mut observer.indexed_urls);
    search.apply_crawl_result(profile_name, documents, indexed_urls);
    Ok(outcome)
}

/// Load saved profiles from a JSON file. Used by tests and by
/// `SiteSearch::load_profiles`.
pub(crate) fn load_profiles_file(path: &str) -> std::io::Result<HashMap<String, SearchProfile>> {
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 10 * 1024 * 1024 {
        return Err(std::io::Error::other(
            "site search profiles file is larger than 10 MiB",
        ));
    }
    let json = std::fs::read_to_string(path)?;
    let profiles: HashMap<String, SearchProfile> =
        serde_json::from_str(&json).map_err(std::io::Error::other)?;
    // A hand-edited file gets the same checks as the API: valid names,
    // valid start URLs, bounded counts.
    let mut checked = HashMap::new();
    for (name, mut profile) in profiles.into_iter().take(1000) {
        if validate_profile_name(&name).is_err()
            || validate_start_url(&profile.crawl.start_url).is_err()
        {
            continue;
        }
        profile.indexed_urls.truncate(100_000);
        checked.insert(name, profile);
    }
    Ok(checked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_star_crosses_separators_and_matches_empty() {
        assert!(glob_match("/archive*", "/archive/2024/01"));
        assert!(glob_match("/archive*", "/archive"));
        assert!(glob_match("/a/*/c", "/a/b/c"));
        assert!(glob_match("/a/*/c", "/a/b/d/c"));
        assert!(!glob_match("/a/*/c", "/a/b/d"));
        assert!(glob_match("/*", "/anything/at/all"));
        assert!(!glob_match("/docs*", "/other"));
    }

    #[test]
    fn glob_question_matches_one_character() {
        assert!(glob_match("/page?", "/page1"));
        assert!(!glob_match("/page?", "/page12"));
        assert!(!glob_match("/page?", "/page"));
    }

    #[test]
    fn glob_with_repeated_stars_backtracks() {
        assert!(glob_match("/a*b*c", "/aXXbYYc"));
        assert!(!glob_match("/a*b*c", "/aXXbYYd"));
        assert!(glob_match("*a*a*a*b", "aaaaab"));
        assert!(!glob_match("*a*a*a*b", "aaaaac"));
    }

    #[test]
    fn profile_names_follow_the_slug_rule() {
        assert!(validate_profile_name("blog").is_ok());
        assert!(validate_profile_name("my-blog_2").is_ok());
        assert!(validate_profile_name("Blog").is_err());
        assert!(validate_profile_name("").is_err());
        assert!(validate_profile_name("has space").is_err());
        assert!(validate_profile_name("../escape").is_err());
        assert!(validate_profile_name("a".repeat(65).as_str()).is_err());
    }

    #[test]
    fn start_urls_must_be_http_with_a_host() {
        assert!(CrawlConfig::new("https://example.com/docs").is_ok());
        assert!(CrawlConfig::new("http://example.com").is_ok());
        assert!(CrawlConfig::new("ftp://example.com").is_err());
        assert!(CrawlConfig::new("https://").is_err());
        assert!(CrawlConfig::new("not a url").is_err());
        assert!(CrawlConfig::new("javascript:alert(1)").is_err());
    }

    #[test]
    fn subtree_rule_covers_children_but_not_siblings() {
        let profile = SiteSearchProfile {
            start: Url::parse("https://example.com/docs").unwrap(),
            start_path: "/docs".to_string(),
            do_not_crawl: vec!["/docs/private*".to_string()],
        };
        assert!(profile.should_crawl("https://example.com/docs", "https://example.com/docs"));
        assert!(profile.should_crawl("https://example.com/docs/guide", "https://example.com/docs"));
        assert!(!profile.should_crawl("https://example.com/docs-other", "https://example.com/docs"));
        assert!(!profile.should_crawl("https://example.com/other", "https://example.com/docs"));
        assert!(!profile.should_crawl("https://other.com/docs", "https://example.com/docs"));
        assert!(!profile.should_crawl("http://example.com/docs", "https://example.com/docs"));
        assert!(!profile.should_crawl(
            "https://example.com/docs/private/page",
            "https://example.com/docs"
        ));
    }

    #[test]
    fn trailing_slash_start_url_still_matches_the_base_path() {
        let profile = SiteSearchProfile {
            start: Url::parse("https://example.com/docs/").unwrap(),
            start_path: "/docs/".to_string(),
            do_not_crawl: vec![],
        };
        assert!(profile.should_crawl("https://example.com/docs", "https://example.com/docs/"));
        assert!(profile.should_crawl(
            "https://example.com/docs/guide",
            "https://example.com/docs/"
        ));
        assert!(!profile.should_crawl(
            "https://example.com/docs-other",
            "https://example.com/docs/"
        ));
    }

    #[test]
    fn root_start_url_covers_the_whole_site() {
        let profile = SiteSearchProfile {
            start: Url::parse("https://example.com/").unwrap(),
            start_path: "/".to_string(),
            do_not_crawl: vec![],
        };
        assert!(profile.should_crawl("https://example.com/anything", "https://example.com/"));
    }

    #[test]
    fn robots_tag_and_content_type_checks() {
        assert!(robots_tag_noindex(&[(
            "X-Robots-Tag".to_string(),
            "noindex, nofollow".to_string()
        )]));
        assert!(!robots_tag_noindex(&[(
            "X-Robots-Tag".to_string(),
            "index, follow".to_string()
        )]));
        assert!(content_type_is_html(&[(
            "Content-Type".to_string(),
            "text/html; charset=utf-8".to_string()
        )]));
        assert!(content_type_is_html(&[(
            "Content-Type".to_string(),
            "application/xhtml+xml".to_string()
        )]));
        assert!(!content_type_is_html(&[(
            "Content-Type".to_string(),
            "application/pdf".to_string()
        )]));
        assert!(content_type_is_html(&[]));
    }

    #[test]
    fn redirected_final_url_is_rechecked_against_profile() {
        let config = CrawlConfig::new("https://example.com/docs").unwrap();
        let profile = SiteSearchProfile {
            start: Url::parse("https://example.com/docs").unwrap(),
            start_path: "/docs".to_string(),
            do_not_crawl: vec![],
        };
        let mut observer = IndexingObserver {
            config: &config,
            profile,
            profile_name: None,
            staged: Vec::new(),
            indexed_urls: Vec::new(),
            skipped: 0,
        };
        let page = |url: &str| Page {
            url: url.to_string(),
            status: 200,
            body: "<html><title>T</title><body>hello</body></html>".to_string(),
            links: vec![],
            headers: vec![],
            depth: 0,
            found_on_url: None,
            link_text: None,
            resource_type: rupirate_crawler::ResourceType::Link,
            response_time: Duration::ZERO,
        };
        observer.index_page(&page("https://evil.example/docs/page"));
        observer.index_page(&page("https://example.com/other/page"));
        assert_eq!(observer.staged.len(), 0);
        assert_eq!(observer.skipped, 2);
        observer.index_page(&page("https://example.com/docs/page"));
        assert_eq!(observer.staged.len(), 1);
    }
}
