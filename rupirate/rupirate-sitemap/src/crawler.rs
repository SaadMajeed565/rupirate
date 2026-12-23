//! Site crawling: fetch the site starting at the sitemap's base URL,
//! follow same-host links, and add every HTML page found to the sitemap.
//!
//! The crawler honours `robots.txt` (same host only), `rel="nofollow"`
//! links, meta robots / `X-Robots-Tag` nofollow, and `<base href>`.
//! Fetch failures never abort the crawl: they are skipped and counted
//! in the report. Fetching runs with bounded concurrency through
//! `laravel::task::map`, which keeps the application context (the
//! framework HTTP client panics in a plain `tokio::spawn`).

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use crate::robots::{attr_value, base_href, page_disallows_following, RobotsRules};
use crate::sitemap::{GroupedReport, Sitemap, SitemapError, Url};
use std::path::PathBuf;

/// Filter run for every candidate URL: return `false` to skip it.
pub type ShouldCrawlFn = Arc<dyn Fn(&str) -> bool + Send + Sync>;
/// Callback run for every fetched page: return `None` to leave the
/// page out of the sitemap, or a modified tag to store that instead.
pub type HasCrawledFn = Arc<dyn Fn(Url, &CrawledPage) -> Option<Url> + Send + Sync>;

/// Result of a crawl.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrawlReport {
    /// Pages fetched.
    pub visited: usize,
    /// URLs added to the sitemap.
    pub found: usize,
    /// Fetches that failed (transport error, timeout, DNS failure).
    /// Failed pages are skipped, never fatal.
    pub failed: usize,
    /// URLs skipped because `robots.txt` disallows them.
    pub skipped_robots: usize,
}

/// One page the crawler fetched, as seen by a `has_crawled` callback.
#[derive(Clone, Debug)]
pub struct CrawledPage {
    /// Final URL after redirects.
    pub url: String,
    /// HTTP status code.
    pub status: u16,
    /// Response content type, if the server sent one.
    pub content_type: Option<String>,
}

/// Options for a crawl. Built with the builder methods; every field
/// has a sensible default.
#[derive(Clone)]
pub struct CrawlOptions {
    /// Maximum pages fetched (`200`).
    pub max_pages: usize,
    /// How deep links are followed (`0` = no limit). The seed page
    /// is depth 0.
    pub max_depth: usize,
    /// Concurrent requests (`10` by default).
    pub concurrency: usize,
    /// Per-request timeout (`10` seconds by default).
    pub timeout: Duration,
    /// Whether `robots.txt` is honoured (`true` by default).
    pub respect_robots: bool,
    /// User-Agent sent with every request.
    pub user_agent: String,
    /// Largest response body whose links are followed (10,000,000 bytes).
    /// Larger pages are still listed; their links are not followed.
    pub max_body_bytes: usize,
    /// Extra filter run for every candidate URL, after the crawl
    /// profile. Return `false` to skip the URL.
    pub should_crawl: Option<ShouldCrawlFn>,
    /// Called for every fetched page with the URL tag built for it.
    /// Return `None` to leave the page out of the sitemap (its links
    /// are still followed), or a modified tag to store that instead.
    pub has_crawled: Option<HasCrawledFn>,
    /// Extra crawl profile. With no profile, only same-host URLs are
    /// crawled. A profile replaces the same-host rule entirely, so it
    /// can allow subdomains or other hosts.
    pub profile: Option<Arc<dyn CrawlProfile + Send + Sync>>,
}

impl Default for CrawlOptions {
    fn default() -> Self {
        Self {
            max_pages: 200,
            max_depth: 0,
            concurrency: 10,
            timeout: Duration::from_secs(10),
            respect_robots: true,
            user_agent: crate::config::DEFAULT_USER_AGENT.to_string(),
            max_body_bytes: 10_000_000,
            should_crawl: None,
            has_crawled: None,
            profile: None,
        }
    }
}

impl std::fmt::Debug for CrawlOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrawlOptions")
            .field("max_pages", &self.max_pages)
            .field("max_depth", &self.max_depth)
            .field("concurrency", &self.concurrency)
            .field("timeout", &self.timeout)
            .field("respect_robots", &self.respect_robots)
            .field("user_agent", &self.user_agent)
            .field("max_body_bytes", &self.max_body_bytes)
            .field("should_crawl", &self.should_crawl.is_some())
            .field("has_crawled", &self.has_crawled.is_some())
            .field("profile", &self.profile.is_some())
            .finish()
    }
}

impl CrawlOptions {
    /// Default options.
    pub fn new() -> Self {
        Self::default()
    }

    /// Maximum pages fetched.
    pub fn max_pages(mut self, max_pages: usize) -> Self {
        self.max_pages = max_pages;
        self
    }

    /// How deep links are followed (`0` = no limit).
    pub fn max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = max_depth;
        self
    }

    /// Concurrent requests (clamped to 1..=64).
    pub fn concurrency(mut self, concurrency: usize) -> Self {
        self.concurrency = concurrency.clamp(1, 64);
        self
    }

    /// Per-request timeout in seconds.
    pub fn timeout_secs(mut self, secs: u64) -> Self {
        self.timeout = Duration::from_secs(secs);
        self
    }

    /// Whether `robots.txt` is honoured.
    pub fn respect_robots(mut self, respect: bool) -> Self {
        self.respect_robots = respect;
        self
    }

    /// Do not fetch or honour `robots.txt` at all.
    pub fn ignore_robots(mut self) -> Self {
        self.respect_robots = false;
        self
    }

    /// User-Agent sent with every request.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Largest response body whose links are followed.
    pub fn max_body_bytes(mut self, max_body_bytes: usize) -> Self {
        self.max_body_bytes = max_body_bytes;
        self
    }

    /// Extra filter run for every candidate URL.
    pub fn should_crawl<F>(mut self, should_crawl: F) -> Self
    where
        F: Fn(&str) -> bool + Send + Sync + 'static,
    {
        self.should_crawl = Some(Arc::new(should_crawl));
        self
    }

    /// Callback run for every fetched page.
    pub fn has_crawled<F>(mut self, has_crawled: F) -> Self
    where
        F: Fn(Url, &CrawledPage) -> Option<Url> + Send + Sync + 'static,
    {
        self.has_crawled = Some(Arc::new(has_crawled));
        self
    }

    /// Extra crawl profile (replaces the same-host default).
    pub fn crawl_profile<P>(mut self, profile: P) -> Self
    where
        P: CrawlProfile + Send + Sync + 'static,
    {
        self.profile = Some(Arc::new(profile));
        self
    }
}

/// Decides which URLs a crawl may fetch. With no profile, the crawler only
/// fetches same-host URLs.
pub trait CrawlProfile {
    /// Whether `url` may be crawled.
    fn should_crawl(&self, url: &str) -> bool;
}

/// Crawl the site starting at the sitemap's base URL, following
/// same-host links, and add every HTML page found to the sitemap.
///
/// Stops after `max_pages` fetches. Non-HTML responses and off-site
/// links are skipped; failed fetches are counted in the report, never
/// fatal. Runs inside the application context (a request, a command,
/// or `Application::scope`): the framework HTTP client panics
/// outside it.
pub async fn crawl(sitemap: &Sitemap, max_pages: usize) -> CrawlReport {
    crawl_with_options(sitemap, &CrawlOptions::new().max_pages(max_pages)).await
}

/// Crawl with full [`CrawlOptions`]. See [`crawl`].
pub async fn crawl_with_options(sitemap: &Sitemap, options: &CrawlOptions) -> CrawlReport {
    let base = sitemap.base_url().to_string();
    let origin = origin_of(&base);
    let mut visited: HashSet<String> = HashSet::new();
    let mut queued: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    queued.insert(base.clone());
    queue.push_back((base.clone(), 0));
    let mut report = CrawlReport::default();

    let robots = if options.respect_robots {
        fetch_robots(&origin, options).await
    } else {
        None
    };

    while !queue.is_empty() && report.visited < options.max_pages {
        // Take the whole current frontier (up to the page budget);
        // newly discovered URLs wait for the next wave, so the crawl
        // stays breadth-first.
        let mut wave: Vec<(String, usize)> = Vec::new();
        while let Some((url, depth)) = queue.pop_front() {
            queued.remove(&url);
            if visited.contains(&url) {
                continue;
            }
            if let Some(robots) = &robots {
                if !robots.is_allowed(&options.user_agent, &url_path_and_query(&url)) {
                    visited.insert(url);
                    report.skipped_robots += 1;
                    continue;
                }
            }
            if !profile_allows(options, &origin, &url) {
                visited.insert(url);
                continue;
            }
            if let Some(should_crawl) = &options.should_crawl {
                if !should_crawl(&url) {
                    visited.insert(url);
                    continue;
                }
            }
            visited.insert(url.clone());
            report.visited += 1;
            wave.push((url, depth));
            if report.visited >= options.max_pages {
                break;
            }
        }
        if wave.is_empty() {
            continue;
        }
        let outcomes = laravel::task::map(wave.clone(), options.concurrency.clamp(1, 64), |item| {
            let (url, _) = item;
            let options = options.clone();
            async move { Ok::<_, SitemapError>(fetch_page(&url, &options).await) }
        })
        .await;
        let Ok(outcomes) = outcomes else {
            // `fetch_page` never errors, so this is unreachable.
            break;
        };
        for ((_requested_url, depth), outcome) in wave.into_iter().zip(outcomes) {
            match outcome {
                FetchOutcome::Failed => report.failed += 1,
                FetchOutcome::Skipped => {}
                FetchOutcome::Fetched(page) => {
                    let final_url = page.final_url.clone();
                    // A redirect can land somewhere the crawl would
                    // never have queued: another host, or a path the
                    // caller's filter excludes. The final URL must
                    // pass the same checks as a queued URL, or the
                    // redirect target leaks into the sitemap.
                    if !profile_allows(options, &origin, &final_url) {
                        continue;
                    }
                    if let Some(should_crawl) = &options.should_crawl {
                        if !should_crawl(&final_url) {
                            continue;
                        }
                    }
                    // A redirect may have landed on a robots-disallowed
                    // path; check the final URL too.
                    if let Some(robots) = &robots {
                        if !robots.is_allowed(&options.user_agent, &url_path_and_query(&final_url))
                        {
                            report.skipped_robots += 1;
                            continue;
                        }
                    }
                    let mut tag = Url::new(final_url.clone());
                    let mut include = true;
                    if let Some(has_crawled) = &options.has_crawled {
                        let info = CrawledPage {
                            url: final_url.clone(),
                            status: page.status,
                            content_type: page.content_type.clone(),
                        };
                        let (next_tag, next_include) = match has_crawled(tag, &info) {
                            Some(modified) => (modified, true),
                            None => (Url::new(final_url.clone()), false),
                        };
                        tag = next_tag;
                        include = next_include;
                    }
                    if include {
                        sitemap.add_mut(tag);
                        report.found += 1;
                    }
                    if page.capped || page.nofollow {
                        continue;
                    }
                    if page_disallows_following(&page.body, &[]) {
                        continue;
                    }
                    if options.max_depth > 0 && depth >= options.max_depth {
                        continue;
                    }
                    let resolve_base = base_href(&page.body)
                        .and_then(|href| resolve(&origin, &final_url, &href))
                        .unwrap_or_else(|| final_url.clone());
                    for link in extract_links(&page.body) {
                        if let Some(absolute) = resolve(&origin, &resolve_base, &link) {
                            // Bound discovered URLs and never queue
                            // duplicates: one page of links must not
                            // grow the queue without limit.
                            if visited.len() + queue.len() >= 100_000 {
                                break;
                            }
                            if !visited.contains(&absolute) && queued.insert(absolute.clone()) {
                                queue.push_back((absolute, depth + 1));
                            }
                        }
                    }
                }
            }
        }
    }

    report
}

fn profile_allows(options: &CrawlOptions, origin: &str, url: &str) -> bool {
    match &options.profile {
        Some(profile) => profile.should_crawl(url),
        // Same origin, not just same hostname: another port on the
        // same host is another service (internal admin ports), an
        // https->http downgrade leaves the origin, and embedded
        // credentials must never be fetched or published.
        None => same_origin(origin, url),
    }
}

/// Scheme + host + effective port equality, no userinfo.
fn same_origin(a: &str, b: &str) -> bool {
    fn parts(url: &str) -> Option<(String, String, u16)> {
        let (scheme, rest) = url.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.contains('@') {
            return None;
        }
        let host = host_of(url)?;
        let port = if let Some(bracketed) = authority.strip_prefix('[') {
            bracketed
                .split_once(']')
                .and_then(|(_, after)| after.strip_prefix(':'))
                .and_then(|p| p.parse::<u16>().ok())
        } else {
            authority
                .rsplit_once(':')
                .and_then(|(_, p)| p.parse::<u16>().ok())
        }
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
        Some((scheme, host, port))
    }
    match (parts(a), parts(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The `scheme://host[:port]` part of a URL, userinfo stripped so
/// credentials in a seed URL are never sent or published.
fn origin_of(url: &str) -> String {
    match url.find("://") {
        Some(pos) => {
            let rest = &url[pos + 3..];
            let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let authority = &rest[..authority_end];
            let authority = authority.rsplit('@').next().unwrap_or(authority);
            format!("{}://{authority}", &url[..pos])
        }
        None => url.to_string(),
    }
}

/// The host of a URL, lowercased, with userinfo and port stripped.
/// Returns `None` when no host can be found, or when the authority
/// is malformed (for example a port that is not all digits, as in
/// `http://127.0.0.1:45678.evil.com/`).
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        if !after.is_empty()
            && (!after.starts_with(':') || !after[1..].chars().all(|c| c.is_ascii_digit()))
        {
            return None;
        }
        return if host.is_empty() {
            None
        } else {
            Some(host.to_ascii_lowercase())
        };
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if let Some(port) = port {
        if !port.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
    }
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

/// Whether two URLs share a host. A string-prefix check is not enough:
/// `https://example.com.evil.com` and `https://example.com@evil.com`
/// both start with `https://example.com` but are other hosts.
pub fn same_host(a: &str, b: &str) -> bool {
    match (host_of(a), host_of(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// The path + query part of a URL, for robots.txt matching.
fn url_path_and_query(url: &str) -> String {
    let after_scheme = match url.find("://") {
        Some(pos) => &url[pos + 3..],
        None => url,
    };
    let path = match after_scheme.find('/') {
        Some(pos) => &after_scheme[pos..],
        None => "/",
    };
    path.split('#').next().unwrap_or(path).to_string()
}

/// Fetch `url`, following redirects manually and only within the
/// same origin (scheme + authority). The framework client follows
/// up to 10 redirects by default, so a page on the seed host
/// redirecting to an internal address would be fetched before
/// any final-URL check could refuse it — a blind SSRF. Here a
/// cross-origin or https-to-http redirect is never requested.
enum SameOriginFetch {
    Response(laravel::http::client::StreamedResponse),
    /// Redirect refused (cross-origin/downgrade/loop): not a
    /// transport failure, the target is simply not fetched.
    Refused,
    Failed,
}

async fn fetch_same_origin(url: &str, options: &CrawlOptions, accept: &str) -> SameOriginFetch {
    use laravel::http::client;
    let http = client::Client::new().configure_transport(|transport| {
        transport
            .redirect(client::reqwest::redirect::Policy::none())
            .retry(client::reqwest::retry::never())
    });
    let mut current = url.to_string();
    for _ in 0..=5 {
        let response = http
            .get(&current)
            .user_agent(&options.user_agent)
            .header("Accept", accept)
            .timeout(options.timeout)
            .stream()
            .await;
        let Ok(response) = response else {
            return SameOriginFetch::Failed;
        };
        if !response.redirect() {
            return SameOriginFetch::Response(response);
        }
        let Some(location) = response.header("location").map(str::to_string) else {
            return SameOriginFetch::Refused;
        };
        let origin = origin_of(&current);
        let Some(next) = resolve(&origin, &current, &location) else {
            return SameOriginFetch::Refused;
        };
        // Same origin only, and never downgrade https to http
        // (resolve preserves the target scheme for absolute URLs).
        let https_upgrade = origin.starts_with("http://")
            && next.starts_with("https://")
            && host_of(&next) == host_of(&current)
            && matches!(
                origin_of(&next).rsplit(':').next(),
                Some(port) if port == "443" || !port.chars().all(|c| c.is_ascii_digit())
            );
        if origin_of(&next) != origin && !https_upgrade {
            return SameOriginFetch::Refused;
        }
        current = next;
    }
    SameOriginFetch::Refused
}

/// Fetch and parse the seed host's `robots.txt`. Any failure (missing
/// file, non-200 status, timeout) means no restrictions: crawlers fail
/// open on robots.txt.
async fn fetch_robots(origin: &str, options: &CrawlOptions) -> Option<RobotsRules> {
    let url = format!("{origin}/robots.txt");
    let SameOriginFetch::Response(response) = fetch_same_origin(&url, options, "*/*").await else {
        return None;
    };
    if !response.successful() {
        return None;
    }
    // Stream with a 1 MiB cap: an unbounded robots.txt must not be
    // loaded whole before parsing.
    use laravel::stream::StreamExt as _;
    let mut bytes: Vec<u8> = Vec::new();
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.ok()?;
        if bytes.len() + chunk.len() > 1024 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&bytes);
    if text.trim().is_empty() {
        return None;
    }
    Some(RobotsRules::parse(&text))
}

enum FetchOutcome {
    /// A successful HTML page.
    Fetched(FetchedPage),
    /// Non-2xx status or non-HTML content type. Not an error.
    Skipped,
    /// Transport error or timeout.
    Failed,
}

struct FetchedPage {
    final_url: String,
    status: u16,
    content_type: Option<String>,
    body: String,
    /// The body was over `max_body_bytes`; links are not followed.
    capped: bool,
    /// `X-Robots-Tag` said nofollow/none; links are not followed.
    nofollow: bool,
}

async fn fetch_page(url: &str, options: &CrawlOptions) -> FetchOutcome {
    let response = match fetch_same_origin(url, options, "text/html,application/xhtml+xml").await {
        SameOriginFetch::Response(response) => response,
        SameOriginFetch::Refused => return FetchOutcome::Skipped,
        SameOriginFetch::Failed => return FetchOutcome::Failed,
    };
    if !response.successful() {
        return FetchOutcome::Skipped;
    }
    let content_type = response.header("content-type").map(str::to_string);
    if let Some(content_type) = &content_type {
        if !content_type.contains("text/html") {
            return FetchOutcome::Skipped;
        }
    }
    let final_url = response.url().to_string();
    let nofollow = response.header("x-robots-tag").is_some_and(|value| {
        value
            .to_ascii_lowercase()
            .split(',')
            .any(|t| matches!(t.trim(), "nofollow" | "none"))
    });
    if let Some(len) = response
        .header("content-length")
        .and_then(|v| v.parse::<usize>().ok())
    {
        if len > options.max_body_bytes {
            return FetchOutcome::Fetched(FetchedPage {
                final_url,
                status: response.status().as_u16(),
                content_type,
                body: String::new(),
                capped: true,
                nofollow,
            });
        }
    }
    // Stream with the cap enforced as bytes arrive: loading the
    // whole body first let a chunked/gzip/lying-length response
    // exhaust memory before the cap was checked.
    use laravel::stream::StreamExt as _;
    let status = response.status().as_u16();
    let mut bytes: Vec<u8> = Vec::new();
    let mut capped = false;
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks.next().await {
        let Ok(chunk) = chunk else {
            return FetchOutcome::Failed;
        };
        if bytes.len() + chunk.len() > options.max_body_bytes {
            capped = true;
            break;
        }
        bytes.extend_from_slice(&chunk);
    }
    FetchOutcome::Fetched(FetchedPage {
        final_url,
        status,
        content_type,
        body: if capped {
            String::new()
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        },
        capped,
        nofollow,
    })
}

/// Resolve a link found on `current` against the site `origin`.
/// Returns `None` for fragments, non-HTTP schemes, and non-HTML targets.
/// `.` and `..` segments are normalised.
pub fn resolve(origin: &str, current: &str, link: &str) -> Option<String> {
    let link = link.trim();
    if link.is_empty() || link.starts_with('#') {
        return None;
    }
    let lower = link.to_ascii_lowercase();
    if lower.starts_with("mailto:")
        || lower.starts_with("tel:")
        || lower.starts_with("javascript:")
        || lower.starts_with("data:")
    {
        return None;
    }
    // Drop the fragment.
    let link = link.split('#').next().unwrap_or("");
    if link.is_empty() {
        return None;
    }
    // An absolute URL with a scheme: only http/https are followed.
    // The scheme test needs the raw link, before the extension skip.
    if let Some(colon) = link.find(':') {
        let scheme = &link[..colon];
        if !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
        {
            if lower.starts_with("http://") || lower.starts_with("https://") {
                return Some(normalize_url(link));
            }
            return None;
        }
    }
    // Skip binary/asset targets without fetching them.
    let path_part = link.split('?').next().unwrap_or(link);
    if let Some(ext) = path_part.rsplit('.').next() {
        if matches!(
            ext.to_ascii_lowercase().as_str(),
            "jpg"
                | "jpeg"
                | "png"
                | "gif"
                | "svg"
                | "webp"
                | "ico"
                | "pdf"
                | "zip"
                | "css"
                | "js"
                | "mp4"
                | "mp3"
                | "woff"
                | "woff2"
                | "ttf"
        ) && path_part.contains('.')
        {
            return None;
        }
    }
    if let Some(rest) = link.strip_prefix("//") {
        let scheme = origin.split("://").next().unwrap_or("https");
        return Some(normalize_url(&format!("{scheme}://{rest}")));
    }
    if let Some(path) = link.strip_prefix('/') {
        return Some(normalize_url(&format!("{origin}/{path}")));
    }
    // Relative to the current page's directory.
    let base = match current.rfind('/') {
        Some(pos) if pos > origin.len() => &current[..pos + 1],
        _ => origin,
    };
    let base = base.trim_end_matches('/');
    Some(normalize_url(&format!("{base}/{link}")))
}

/// Normalise the path of an absolute URL: collapse `.` and `..`
/// segments. Query and fragment (already stripped by the caller) are
/// kept as they are.
fn normalize_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_string();
    };
    let after_scheme = &url[scheme_end + 3..];
    let (authority, rest) = match after_scheme.find('/') {
        Some(pos) => (&after_scheme[..pos], &after_scheme[pos..]),
        None => (after_scheme, ""),
    };
    let (path, suffix) = match rest.find(['?', '#']) {
        Some(pos) => (&rest[..pos], &rest[pos..]),
        None => (rest, ""),
    };
    format!(
        "{}://{}{}{}",
        &url[..scheme_end],
        authority,
        normalize_path(path),
        suffix
    )
}

/// Collapse `.` and `..` segments in a path, keeping a leading and a
/// trailing slash when the input had them.
fn normalize_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let trailing = path.ends_with('/') && path.len() > 1;
    let mut segments: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(seg),
        }
    }
    let mut out = String::new();
    if absolute {
        out.push('/');
    }
    out.push_str(&segments.join("/"));
    if trailing && !out.ends_with('/') {
        out.push('/');
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

/// Extract link targets from HTML: the `href` of each `<a>` element,
/// in document order. `rel="nofollow"` links are skipped, as are
/// links inside comments, `<script>`, and `<style>` blocks.
pub fn extract_links(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut links = Vec::new();
    // </a> positions once: searching from each anchor is O(n^2) on
    // unclosed-anchor pages.
    let close_positions: Vec<usize> = lower.match_indices("</a>").map(|(i, _)| i).collect();
    let mut i = 0;
    while i < lower.len() && links.len() < 100_000 {
        if lower[i..].starts_with("<!--") {
            match lower[i + 4..].find("-->") {
                Some(end) => {
                    i += 4 + end + 3;
                    continue;
                }
                None => break,
            }
        }
        if lower[i..].starts_with("<script") || lower[i..].starts_with("<style") {
            let tag = if lower[i..].starts_with("<script") {
                "script"
            } else {
                "style"
            };
            let close = format!("</{tag}>");
            match lower[i..].find(&close) {
                Some(end) => {
                    i += end + close.len();
                    continue;
                }
                None => {
                    // Unclosed script/style: the rest is not markup.
                    break;
                }
            }
        }
        let Some(pos) = lower[i..].find("<a") else {
            break;
        };
        let start = i + pos;
        let after = &lower[start + 2..];
        match after.chars().next() {
            Some(c) if c.is_whitespace() || c == '>' || c == '/' => {}
            _ => {
                i = start + 2;
                continue;
            }
        }
        let Some(tag_end) = html[start..].find('>') else {
            break;
        };
        let tag = &html[start..start + tag_end];
        let rel = attr_value(tag, "rel").unwrap_or_default();
        let nofollow = rel
            .to_ascii_lowercase()
            .split_whitespace()
            .any(|t| t == "nofollow");
        if !nofollow {
            if let Some(href) = attr_value(tag, "href") {
                links.push(href);
            }
        }
        // Resume after the anchor's closing tag, so markup inside
        // the anchor text (or a script string) is never scanned for
        // links.
        let after_tag = start + tag_end + 1;
        let close_idx = close_positions.partition_point(|pos| *pos < after_tag);
        match close_positions.get(close_idx) {
            Some(close) => i = close + 4,
            None => i = after_tag,
        }
    }
    links
}

/// A crawl-first sitemap builder.
///
/// ```ignore
/// let report = SitemapGenerator::create("https://example.com")
///     .set_concurrency(5)
///     .should_crawl(|url| !url.contains("/admin"))
///     .crawl()
///     .await;
/// ```
#[derive(Clone, Debug)]
pub struct SitemapGenerator {
    sitemap: Sitemap,
    options: CrawlOptions,
    index_path: Option<String>,
}

impl SitemapGenerator {
    /// A generator for `url` with default options.
    pub fn create(url: impl Into<String>) -> Self {
        Self {
            sitemap: Sitemap::new(url),
            options: CrawlOptions::default(),
            index_path: None,
        }
    }

    /// A generator that crawls into an existing sitemap (usually the
    /// shared service sitemap, so the route sees what was crawled).
    /// The page limit starts from the sitemap's configured maximum.
    pub fn from_sitemap(sitemap: Sitemap) -> Self {
        let options = CrawlOptions::default().max_pages(sitemap.crawl_max_pages());
        Self {
            sitemap,
            options,
            index_path: None,
        }
    }

    /// A generator built from the package config section.
    pub fn from_config(config: &crate::config::SitemapConfig) -> Self {
        let options = CrawlOptions::default()
            .max_pages(config.crawl_max_pages.max(1))
            .max_depth(config.crawl_max_depth)
            .concurrency(config.crawl_concurrency)
            .timeout_secs(config.crawl_timeout_secs)
            .respect_robots(config.respect_robots)
            .user_agent(config.user_agent.clone());
        Self {
            sitemap: Sitemap::from_config(config),
            options,
            index_path: None,
        }
    }

    /// The sitemap this generator fills.
    pub fn sitemap(&self) -> &Sitemap {
        &self.sitemap
    }

    /// Extra filter run for every candidate URL.
    pub fn should_crawl<F>(mut self, should_crawl: F) -> Self
    where
        F: Fn(&str) -> bool + Send + Sync + 'static,
    {
        self.options = self.options.should_crawl(should_crawl);
        self
    }

    /// Callback run for every fetched page.
    pub fn has_crawled<F>(mut self, has_crawled: F) -> Self
    where
        F: Fn(Url, &CrawledPage) -> Option<Url> + Send + Sync + 'static,
    {
        self.options = self.options.has_crawled(has_crawled);
        self
    }

    /// Concurrent requests (at least 1).
    pub fn set_concurrency(mut self, concurrency: usize) -> Self {
        self.options = self.options.concurrency(concurrency);
        self
    }

    /// Maximum pages fetched.
    pub fn set_maximum_crawl_count(mut self, maximum: usize) -> Self {
        self.options = self.options.max_pages(maximum);
        self
    }

    /// How deep links are followed (`0` = no limit).
    pub fn set_max_depth(mut self, max_depth: usize) -> Self {
        self.options = self.options.max_depth(max_depth);
        self
    }

    /// Split the written sitemap when it holds more than `maximum`
    /// URLs (`0` disables splitting).
    pub fn max_tags_per_sitemap(mut self, maximum: usize) -> Self {
        self.sitemap = self.sitemap.max_tags_per_sitemap(maximum);
        self
    }

    /// Write a sitemap index to `path` when writing grouped files.
    pub fn sitemap_index_path(mut self, path: impl Into<String>) -> Self {
        self.index_path = Some(path.into());
        self
    }

    /// Do not fetch or honour `robots.txt`.
    pub fn ignore_robots(mut self) -> Self {
        self.options = self.options.ignore_robots();
        self
    }

    /// User-Agent sent with every request.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.options = self.options.user_agent(user_agent);
        self
    }

    /// Per-request timeout in seconds.
    pub fn timeout_secs(mut self, secs: u64) -> Self {
        self.options = self.options.timeout_secs(secs);
        self
    }

    /// Extra crawl profile (replaces the same-host default).
    pub fn crawl_profile<P>(mut self, profile: P) -> Self
    where
        P: CrawlProfile + Send + Sync + 'static,
    {
        self.options = self.options.crawl_profile(profile);
        self
    }

    /// Crawl the site into the sitemap and return the report.
    pub async fn crawl(&self) -> CrawlReport {
        crawl_with_options(&self.sitemap, &self.options).await
    }

    /// Crawl the site and return the filled sitemap.
    pub async fn get_sitemap(&self) -> Sitemap {
        self.crawl().await;
        self.sitemap.clone()
    }

    /// Crawl the site and write the sitemap to `path` (splitting into
    /// chunk files with an index when `max_tags_per_sitemap` is set).
    /// Returns the path written.
    pub async fn write_to_file(&self, path: &str) -> Result<PathBuf, SitemapError> {
        self.crawl().await;
        self.sitemap.save(Some(path))
    }

    /// Crawl the site and write the URLs into several files, one per
    /// group. `determine_path` receives each URL and returns the file
    /// it belongs in; `None` or an empty path excludes the URL. The
    /// index path set with [`Self::sitemap_index_path`] receives a
    /// sitemap index when set.
    pub async fn write_grouped_to_file(
        &self,
        determine_path: impl Fn(&Url) -> Option<String>,
    ) -> Result<GroupedReport, SitemapError> {
        self.crawl().await;
        self.sitemap
            .write_grouped_to_file(determine_path, self.index_path.as_deref())
    }

    /// Crawl the site and write the sitemap to a named filesystem disk.
    pub async fn write_to_disk(&self, disk: &str, path: &str) -> Result<PathBuf, SitemapError> {
        self.crawl().await;
        self.sitemap.write_to_disk(disk, path).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_quoted_and_unquoted_hrefs() {
        let html = r#"<a href="/about">About</a><a HREF='/contact'>C</a><a href=/plain>P</a><img src="/x.png">"#;
        assert_eq!(extract_links(html), vec!["/about", "/contact", "/plain"]);
    }

    #[test]
    fn extract_links_skips_nofollow_comments_and_scripts() {
        let html = r#"<!-- <a href="/comment">x</a> --><a href="/ok">ok</a><a href="/no" rel="nofollow">no</a><a href="/ugc" rel="ugc nofollow">ugc</a><script>var s = '<a href="/script">';</script><a href="/after">after</a>"#;
        assert_eq!(extract_links(html), vec!["/ok", "/after"]);
    }

    #[test]
    fn resolve_handles_relative_and_absolute_links() {
        let origin = "https://example.com";
        assert_eq!(
            resolve(origin, "https://example.com/blog/post", "/about"),
            Some("https://example.com/about".to_string())
        );
        assert_eq!(
            resolve(origin, "https://example.com/blog/post", "next"),
            Some("https://example.com/blog/next".to_string())
        );
        assert_eq!(
            resolve(
                origin,
                "https://example.com/blog/post",
                "https://other.com/x"
            ),
            Some("https://other.com/x".to_string())
        );
        assert_eq!(resolve(origin, "https://example.com/", "#top"), None);
        assert_eq!(
            resolve(origin, "https://example.com/", "mailto:a@b.c"),
            None
        );
        assert_eq!(resolve(origin, "https://example.com/", "/logo.png"), None);
        assert_eq!(
            resolve(origin, "https://example.com/", "//cdn.example.com/x"),
            Some("https://cdn.example.com/x".to_string())
        );
    }

    #[test]
    fn resolve_normalises_dot_segments() {
        let origin = "https://example.com";
        assert_eq!(
            resolve(origin, "https://example.com/blog/post", "../up"),
            Some("https://example.com/up".to_string())
        );
        assert_eq!(
            resolve(origin, "https://example.com/blog/post", "./same"),
            Some("https://example.com/blog/same".to_string())
        );
        assert_eq!(
            resolve(origin, "https://example.com/blog/post", "/a/b/../../c"),
            Some("https://example.com/c".to_string())
        );
        assert_eq!(
            resolve(origin, "https://example.com/", "/../escape"),
            Some("https://example.com/escape".to_string())
        );
    }

    #[test]
    fn resolve_rejects_non_http_schemes() {
        let origin = "https://example.com";
        assert_eq!(
            resolve(
                origin,
                "https://example.com/blog/post",
                "ftp://files.example.com/x"
            ),
            None
        );
        assert_eq!(
            resolve(
                origin,
                "https://example.com/blog/post",
                "HTTP://EXAMPLE.COM/UPPER"
            ),
            Some("HTTP://EXAMPLE.COM/UPPER".to_string())
        );
        assert_eq!(
            resolve(origin, "https://example.com/blog/post", "tel:+123"),
            None
        );
        assert_eq!(
            resolve(
                origin,
                "https://example.com/blog/post",
                "data:text/html,<p>x</p>"
            ),
            None
        );
    }

    #[test]
    fn host_equality_is_not_a_string_prefix() {
        assert!(same_host("https://example.com", "https://example.com/x"));
        assert!(same_host("https://example.com", "https://EXAMPLE.COM/x"));
        assert!(same_host(
            "https://example.com:8080",
            "https://example.com/other"
        ));
        assert!(!same_host(
            "https://example.com",
            "https://example.com.evil.com/x"
        ));
        assert!(!same_host(
            "https://example.com",
            "https://example.com@evil.com/"
        ));
        assert!(!same_host("https://example.com", "https://other.com/x"));
        assert!(!same_host("https://example.com", "not a url"));
        assert!(!same_host(
            "https://127.0.0.1:8080",
            "https://127.0.0.1:8080.evil.com/x"
        ));
        assert_eq!(
            host_of("https://user@example.com:8080/x"),
            Some("example.com".to_string())
        );
        assert_eq!(host_of("https://[::1]:8080/x"), Some("::1".to_string()));
        assert_eq!(host_of("https://127.0.0.1:8080.evil.com/x"), None);
        assert_eq!(
            host_of("https://example.com:/x"),
            Some("example.com".to_string())
        );
    }
}
