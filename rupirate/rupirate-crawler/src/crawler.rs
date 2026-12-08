//! The crawler: configuration, the crawl engine, and SSRF guards.
//!
//! [`Crawler`] starts from one URL, fetches pages, extracts links
//! with the configured [`crate::UrlParser`], and calls an
//! [`crate::Observer`] for every response. The engine runs
//! `concurrency` worker threads over a shared [`crate::CrawlQueue`]
//! (1 by default: sequential, deterministic, breadth-first).

use crate::robots::{page_disallows_following, RobotsRules};
use crate::{
    ArrayCrawlQueue, CrawlProfile, CrawlProgress, CrawlUrl, CrawlerError, ExtractedUrl,
    FinishReason, FoundUrl, JavaScriptRenderer, LinkUrlParser, Observer, Page, ResourceType,
    Throttle, UrlParser,
};
use reqwest::blocking::Client;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use url::Url;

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

/// Lock a mutex, recovering from poisoning instead of panicking:
/// a panicking observer must not take the whole crawl down.
pub(crate) fn lock<'a, T: ?Sized>(mutex: &'a Mutex<T>) -> MutexGuard<'a, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether an IP address is non-public: loopback, private (RFC-1918 /
/// unique-local), link-local, multicast, unspecified, reserved, or
/// benchmarking (CGNAT) space. Such addresses are never valid crawl
/// targets on the public internet.
fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let o = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_unspecified()
                // Reserved 240.0.0.0/4 and benchmarking 198.18.0.0/15
                // (no stable std helpers for these yet).
                || o[0] >= 240
                || (o[0] == 198 && (18..=19).contains(&o[1]))
        }
        IpAddr::V6(ip) => {
            // Loopback / multicast / unspecified first: `to_ipv4`
            // maps `::1` to the IPv4-compatible `0.0.0.1`, which
            // the IPv4 checks below would call public.
            if ip.is_loopback() || ip.is_multicast() || ip.is_unspecified() {
                return true;
            }
            // IPv4-mapped and IPv4-compatible addresses
            // (`::ffff:127.0.0.1`, `::127.0.0.1`) hide an IPv4
            // address inside an IPv6 literal; check the IPv4
            // address, or the mapping is an SSRF bypass.
            if let Some(v4) = ip.to_ipv4() {
                return is_non_public_ip(IpAddr::V4(v4));
            }
            // Unique-local fc00::/7.
            (ip.segments()[0] & 0xfe00) == 0xfc00
                // Link-local fe80::/10.
                || (ip.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Why `url` must not be fetched, or `None` when it is a public
/// HTTP(S) URL. Checks the scheme, IP literals, and — for hostnames —
/// every address the name resolves to (fail-closed: unresolvable
/// names are blocked, so DNS rebinding cannot smuggle a private
/// address past the check).
fn host_block_reason(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Some(format!("unsupported scheme {}", url.scheme()));
    }
    let port = url.port_or_known_default().unwrap_or(80);
    // Match on `url.host()`, not `host_str()`: the latter returns
    // IPv6 literals with brackets ("[::1]"), which never parses as
    // an `IpAddr`, so IPv6 literals used to fall through to DNS
    // resolution instead of the literal check.
    match url.host()? {
        url::Host::Ipv4(ip) => {
            if is_non_public_ip(IpAddr::V4(ip)) {
                return Some(format!("IP {ip} is non-public"));
            }
            None
        }
        url::Host::Ipv6(ip) => {
            if is_non_public_ip(IpAddr::V6(ip)) {
                return Some(format!("IP {ip} is non-public"));
            }
            None
        }
        url::Host::Domain(host) => match (host, port).to_socket_addrs() {
            Ok(addrs) => {
                let mut resolved = false;
                for addr in addrs {
                    resolved = true;
                    if is_non_public_ip(addr.ip()) {
                        return Some(format!("{host} resolves to non-public {addr}"));
                    }
                }
                if resolved {
                    None
                } else {
                    Some(format!("{host} did not resolve"))
                }
            }
            Err(_) => Some(format!("{host} did not resolve")),
        },
    }
}

/// Whether a redirect to `url` may be followed. Non-HTTP(S)
/// targets are never followed, even when private hosts are allowed.
fn redirect_allowed(url: &Url, allow_private: bool) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    if allow_private {
        return true;
    }
    host_block_reason(url).is_none()
}

/// Parse a start URL, adding the default scheme when the URL has
/// none (`example.com` becomes `https://example.com`). A string
/// with a scheme-like prefix but no `://` (`localhost:8080`) is
/// also retried with the scheme added.
fn parse_start_url(start_url: &str, default_scheme: &str) -> Result<Url, url::ParseError> {
    match Url::parse(start_url) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => Ok(url),
        Ok(_) if start_url.contains("://") => Url::parse(start_url),
        _ if !start_url.contains("://") => Url::parse(&format!("{default_scheme}://{start_url}")),
        _ => Url::parse(start_url),
    }
}

/// Normalize a URL for the seen-set: drop the fragment.
fn normalize(url: &Url) -> String {
    let mut url = url.clone();
    url.set_fragment(None);
    url.to_string()
}

struct EngineState {
    in_flight: usize,
    stopped: bool,
    reason: FinishReason,
}

#[derive(Default)]
struct Counters {
    crawled: usize,
    failed: usize,
}

/// Per-crawl shared state, borrowed by the worker threads.
/// `'a` is the crawl-call frame; `'b` is the caller's borrow of
/// the observer, which outlives `'a` so the observer can be taken
/// back out of its slot once the workers have joined.
struct CrawlCtx<'a, 'b> {
    client: Option<&'a Client>,
    observer: &'a Mutex<&'b mut dyn Observer>,
    queue: &'a Arc<Mutex<Box<dyn crate::CrawlQueue>>>,
    state: &'a Mutex<EngineState>,
    condvar: &'a Condvar,
    discovered: &'a Mutex<HashSet<String>>,
    counters: &'a Mutex<Counters>,
    robots: &'a Mutex<HashMap<String, Option<RobotsRules>>>,
    total_deadline: Option<Instant>,
    per_execution_deadline: Option<Instant>,
    base_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemOutcome {
    /// The URL was fetched (or the fetch failed).
    Attempted,
    /// The URL was skipped (robots.txt) before any request.
    Skipped,
}

/// Callback checked before each next request: `true` interrupts.
type StopCallback = dyn Fn(&Crawler) -> bool + Send + Sync;
/// Callback invoked right before a URL is requested.
type WillCrawlCallback = dyn Fn(&str, Option<&str>, Option<ResourceType>) + Send + Sync;
/// Callback invoked for every fetched page.
type CrawledCallback = dyn Fn(&str, &Page, &CrawlProgress) + Send + Sync;
/// Callback invoked for every failed request.
type FailedCallback = dyn Fn(&str, &CrawlerError, &CrawlProgress, Option<&str>, Option<&str>, Option<ResourceType>)
    + Send
    + Sync;
/// Callback invoked once when the crawl finishes.
type FinishedCallback = dyn Fn(FinishReason, &CrawlProgress) + Send + Sync;

/// A configurable web crawler.
pub struct Crawler {
    max_depth: usize,
    max_pages: usize,
    limit_per_execution: Option<usize>,
    time_limit: Option<Duration>,
    time_limit_per_execution: Option<Duration>,
    user_agent: String,
    delay: Duration,
    timeout: Duration,
    /// Whether non-public hosts (loopback, RFC-1918, link-local, cloud
    /// metadata) may be fetched. Default `false` (SSRF protection).
    allow_private_hosts: bool,
    /// Maximum response body size in bytes (default 10 MiB).
    max_body_bytes: usize,
    /// Worker threads (default 1: sequential, deterministic).
    concurrency: usize,
    /// Whether `robots.txt` is respected (default `true`).
    respect_robots: bool,
    /// Scheme added to start URLs without one (default `https`).
    default_scheme: String,
    /// Only these MIME types are downloaded and parsed, when set.
    allowed_mime_types: Option<Vec<String>>,
    basic_auth: Option<(String, String)>,
    proxy: Option<String>,
    headers: Vec<(String, String)>,
    always_patterns: Vec<String>,
    never_patterns: Vec<String>,
    profile: Option<Arc<dyn CrawlProfile>>,
    internal_only: bool,
    match_www: bool,
    include_subdomains: bool,
    parser: Arc<dyn UrlParser>,
    throttle: Option<Arc<Mutex<dyn Throttle>>>,
    renderer: Option<Arc<dyn JavaScriptRenderer>>,
    queue: Arc<Mutex<Box<dyn crate::CrawlQueue>>>,
    queue_is_custom: bool,
    fake: Option<Arc<HashMap<String, FakeResponse>>>,
    should_stop: Option<Arc<StopCallback>>,
    on_will_crawl: Option<Arc<WillCrawlCallback>>,
    on_crawled: Option<Arc<CrawledCallback>>,
    on_failed: Option<Arc<FailedCallback>>,
    on_finished: Option<Arc<FinishedCallback>>,
    total_start: Arc<Mutex<Option<Instant>>>,
}

impl std::fmt::Debug for Crawler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crawler")
            .field("max_depth", &self.max_depth)
            .field("max_pages", &self.max_pages)
            .field("limit_per_execution", &self.limit_per_execution)
            .field("time_limit", &self.time_limit)
            .field("time_limit_per_execution", &self.time_limit_per_execution)
            .field("user_agent", &self.user_agent)
            .field("delay", &self.delay)
            .field("timeout", &self.timeout)
            .field("allow_private_hosts", &self.allow_private_hosts)
            .field("max_body_bytes", &self.max_body_bytes)
            .field("concurrency", &self.concurrency)
            .field("respect_robots", &self.respect_robots)
            .field("default_scheme", &self.default_scheme)
            .field("allowed_mime_types", &self.allowed_mime_types)
            .field("internal_only", &self.internal_only)
            .field("match_www", &self.match_www)
            .field("include_subdomains", &self.include_subdomains)
            .finish_non_exhaustive()
    }
}

impl Clone for Crawler {
    fn clone(&self) -> Self {
        Self {
            max_depth: self.max_depth,
            max_pages: self.max_pages,
            limit_per_execution: self.limit_per_execution,
            time_limit: self.time_limit,
            time_limit_per_execution: self.time_limit_per_execution,
            user_agent: self.user_agent.clone(),
            delay: self.delay,
            timeout: self.timeout,
            allow_private_hosts: self.allow_private_hosts,
            max_body_bytes: self.max_body_bytes,
            concurrency: self.concurrency,
            respect_robots: self.respect_robots,
            default_scheme: self.default_scheme.clone(),
            allowed_mime_types: self.allowed_mime_types.clone(),
            basic_auth: self.basic_auth.clone(),
            proxy: self.proxy.clone(),
            headers: self.headers.clone(),
            always_patterns: self.always_patterns.clone(),
            never_patterns: self.never_patterns.clone(),
            profile: self.profile.clone(),
            internal_only: self.internal_only,
            match_www: self.match_www,
            include_subdomains: self.include_subdomains,
            parser: self.parser.clone(),
            throttle: self.throttle.clone(),
            renderer: self.renderer.clone(),
            queue: self.queue.clone(),
            queue_is_custom: self.queue_is_custom,
            fake: self.fake.clone(),
            should_stop: self.should_stop.clone(),
            on_will_crawl: self.on_will_crawl.clone(),
            on_crawled: self.on_crawled.clone(),
            on_failed: self.on_failed.clone(),
            on_finished: self.on_finished.clone(),
            total_start: self.total_start.clone(),
        }
    }
}

impl Default for Crawler {
    fn default() -> Self {
        Self::new()
    }
}

impl Crawler {
    /// Create a crawler with sensible defaults: depth 3, 100 pages,
    /// same-host only, 100ms politeness delay, 10s timeout, private
    /// hosts blocked, 10 MiB body cap, sequential crawling,
    /// `robots.txt` respected, `https` as the default scheme.
    pub fn new() -> Self {
        Self {
            max_depth: 3,
            max_pages: 100,
            limit_per_execution: None,
            time_limit: None,
            time_limit_per_execution: None,
            user_agent: "rupirate-crawler/0.1".to_string(),
            delay: Duration::from_millis(100),
            timeout: Duration::from_secs(10),
            allow_private_hosts: false,
            max_body_bytes: 10 * 1024 * 1024,
            concurrency: 1,
            respect_robots: true,
            default_scheme: "https".to_string(),
            allowed_mime_types: None,
            basic_auth: None,
            proxy: None,
            headers: vec![],
            always_patterns: vec![],
            never_patterns: vec![],
            profile: None,
            internal_only: true,
            match_www: false,
            include_subdomains: false,
            parser: Arc::new(LinkUrlParser::new()),
            throttle: None,
            renderer: None,
            queue: Arc::new(Mutex::new(Box::new(ArrayCrawlQueue::new()))),
            queue_is_custom: false,
            fake: None,
            should_stop: None,
            on_will_crawl: None,
            on_crawled: None,
            on_failed: None,
            on_finished: None,
            total_start: Arc::new(Mutex::new(None)),
        }
    }

    /// Allow fetching non-public hosts (loopback, RFC-1918, link-local,
    /// cloud metadata). Default `false`. Only enable for trusted local
    /// test servers — allowing it on user-supplied URLs is an SSRF hole.
    pub fn allow_private_hosts(mut self, allow: bool) -> Self {
        self.allow_private_hosts = allow;
        self
    }

    /// Maximum response body size in bytes (default 10 MiB). Larger
    /// responses are rejected without being fully read into memory.
    pub fn max_body_bytes(mut self, bytes: usize) -> Self {
        self.max_body_bytes = bytes.max(1);
        self
    }

    /// Maximum link depth from the start URL (0 = only the start page).
    pub fn max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }

    /// Maximum number of pages to fetch in total across all
    /// executions of this crawler. Default 100.
    pub fn max_pages(mut self, pages: usize) -> Self {
        self.max_pages = pages;
        self
    }

    /// Maximum number of pages to fetch in a single `crawl` call.
    /// With a custom queue, the next call resumes where this one
    /// stopped. `None` (the default) means no per-execution limit.
    pub fn limit_per_execution(mut self, pages: usize) -> Self {
        self.limit_per_execution = Some(pages);
        self
    }

    /// Maximum total execution time across all `crawl` calls of this
    /// crawler. `None` (the default) means no total time limit.
    pub fn time_limit(mut self, limit: Duration) -> Self {
        self.time_limit = Some(limit);
        self
    }

    /// Maximum execution time of a single `crawl` call. `None` (the
    /// default) means no per-execution time limit.
    pub fn time_limit_per_execution(mut self, limit: Duration) -> Self {
        self.time_limit_per_execution = Some(limit);
        self
    }

    /// Only follow links on the same host as the start URL (default
    /// `true`). Set to `false` to crawl the whole web. A custom
    /// profile installed with [`Crawler::crawl_profile`] takes
    /// precedence over this setting.
    pub fn same_host_only(mut self, same_host_only: bool) -> Self {
        self.internal_only = same_host_only;
        self
    }

    /// Only crawl URLs on the same host as the start URL.
    pub fn internal_only(mut self) -> Self {
        self.internal_only = true;
        self
    }

    /// Also crawl subdomains of the start host. Implies
    /// [`Crawler::internal_only`].
    pub fn include_subdomains(mut self) -> Self {
        self.internal_only = true;
        self.include_subdomains = true;
        self
    }

    /// Treat `example.com` and `www.example.com` as the same host.
    /// Implies [`Crawler::internal_only`].
    pub fn match_www(mut self) -> Self {
        self.internal_only = true;
        self.match_www = true;
        self
    }

    /// Install a custom [`CrawlProfile`]. It takes precedence over
    /// the same-host settings.
    pub fn crawl_profile(mut self, profile: impl CrawlProfile + 'static) -> Self {
        self.profile = Some(Arc::new(profile));
        self
    }

    /// Always crawl URLs matching these `*` wildcard patterns, even
    /// when the profile says no. A `never_crawl` pattern still wins.
    pub fn always_crawl(mut self, patterns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.always_patterns = patterns.into_iter().map(|p| p.into()).collect();
        self
    }

    /// Never crawl URLs matching these `*` wildcard patterns.
    pub fn never_crawl(mut self, patterns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.never_patterns = patterns.into_iter().map(|p| p.into()).collect();
        self
    }

    /// The `User-Agent` header sent with every request.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Delay between requests (politeness). A `robots.txt`
    /// `Crawl-delay` larger than this wins for that host. A
    /// throttle installed with [`Crawler::throttle`] takes
    /// precedence over this delay.
    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// Per-request timeout.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// How many URLs to fetch at once (default 1: sequential,
    /// deterministic, breadth-first). Higher values fetch in
    /// parallel; the order pages reach the observer is then no
    /// longer deterministic. The page limit is approximate under
    /// concurrency: up to `concurrency - 1` extra pages can be in
    /// flight when the limit is hit.
    pub fn concurrency(mut self, concurrency: usize) -> Self {
        self.concurrency = concurrency.max(1);
        self
    }

    /// Whether `robots.txt` is respected (default `true`). When
    /// disabled, the crawler fetches `robots.txt` never and crawls
    /// disallowed paths.
    pub fn respect_robots(mut self, respect: bool) -> Self {
        self.respect_robots = respect;
        self
    }

    /// Scheme added to start URLs without one (default `https`).
    pub fn default_scheme(mut self, scheme: impl Into<String>) -> Self {
        self.default_scheme = scheme.into();
        self
    }

    /// Only download and parse responses with these MIME types
    /// (e.g. `["text/html", "text/plain"]`). Other responses still
    /// reach the observer, with an empty body and no links.
    pub fn allowed_mime_types(
        mut self,
        mime_types: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.allowed_mime_types = Some(mime_types.into_iter().map(|m| m.into()).collect());
        self
    }

    /// HTTP Basic authentication for every request.
    pub fn basic_auth(mut self, username: impl Into<String>, password: impl Into<String>) -> Self {
        self.basic_auth = Some((username.into(), password.into()));
        self
    }

    /// Route every request through this proxy URL
    /// (`http://user:pass@proxy:8080`). The SSRF host check still
    /// runs on the target URL; the proxy itself is trusted.
    pub fn proxy(mut self, proxy_url: impl Into<String>) -> Self {
        self.proxy = Some(proxy_url.into());
        self
    }

    /// Send an extra header with every request.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Install a [`Throttle`]. It takes precedence over the fixed
    /// `delay` and adapts pacing to measured response times.
    pub fn throttle(mut self, throttle: impl Throttle + 'static) -> Self {
        self.throttle = Some(Arc::new(Mutex::new(throttle)));
        self
    }

    /// Extract URLs with this parser instead of the default
    /// [`LinkUrlParser`].
    pub fn url_parser(mut self, parser: impl UrlParser + 'static) -> Self {
        self.parser = Arc::new(parser);
        self
    }

    /// Render every page with JavaScript through this renderer
    /// before extracting links. No renderer is bundled; implement
    /// [`JavaScriptRenderer`] on top of a headless browser.
    pub fn execute_javascript(mut self, renderer: impl JavaScriptRenderer + 'static) -> Self {
        self.renderer = Some(Arc::new(renderer));
        self
    }

    /// Use this queue instead of the built-in in-memory one. The
    /// queue is kept between `crawl` calls, so a second call with a
    /// per-execution limit resumes where the first stopped.
    pub fn crawl_queue(mut self, queue: impl crate::CrawlQueue + 'static) -> Self {
        self.queue = Arc::new(Mutex::new(Box::new(queue)));
        self.queue_is_custom = true;
        self
    }

    /// Test without HTTP: map URLs to faked responses. URLs missing
    /// from the map fail with [`CrawlerError::FakeUrlMissing`]. No
    /// requests are made, and SSRF and `robots.txt` checks are
    /// skipped.
    pub fn fake(mut self, responses: HashMap<String, FakeResponse>) -> Self {
        self.fake = Some(Arc::new(responses));
        self
    }

    /// Register a callback checked before each next request is
    /// scheduled. Returning `true` interrupts the crawl, which then
    /// finishes with [`FinishReason::Interrupted`]. Keep it cheap
    /// and non-blocking: it runs on the crawl's worker threads.
    pub fn should_stop_callback(
        mut self,
        callback: impl Fn(&Crawler) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.should_stop = Some(Arc::new(callback));
        self
    }

    /// Register a callback invoked right before a URL is requested.
    pub fn on_will_crawl(
        mut self,
        callback: impl Fn(&str, Option<&str>, Option<ResourceType>) + Send + Sync + 'static,
    ) -> Self {
        self.on_will_crawl = Some(Arc::new(callback));
        self
    }

    /// Register a callback invoked for every fetched page.
    pub fn on_crawled(
        mut self,
        callback: impl Fn(&str, &Page, &CrawlProgress) + Send + Sync + 'static,
    ) -> Self {
        self.on_crawled = Some(Arc::new(callback));
        self
    }

    /// Register a callback invoked for every failed request.
    pub fn on_failed(
        mut self,
        callback: impl Fn(
                &str,
                &CrawlerError,
                &CrawlProgress,
                Option<&str>,
                Option<&str>,
                Option<ResourceType>,
            ) + Send
            + Sync
            + 'static,
    ) -> Self {
        self.on_failed = Some(Arc::new(callback));
        self
    }

    /// Register a callback invoked once when the crawl finishes.
    pub fn on_finished(
        mut self,
        callback: impl Fn(FinishReason, &CrawlProgress) + Send + Sync + 'static,
    ) -> Self {
        self.on_finished = Some(Arc::new(callback));
        self
    }

    /// The URLs still pending in the queue (for resuming a crawl
    /// after a per-execution limit stopped it).
    pub fn queue_snapshot(&self) -> Vec<CrawlUrl> {
        lock(&self.queue).snapshot()
    }

    /// The URLs already processed by this crawler's queue.
    pub fn queue_processed_urls(&self) -> Vec<String> {
        lock(&self.queue).processed_urls()
    }

    /// Replace the queue contents (pending + processed), e.g. after
    /// loading them from storage. The queue is then kept between
    /// `crawl` calls.
    pub fn restore_queue(mut self, pending: Vec<CrawlUrl>, processed: Vec<String>) -> Self {
        lock(&self.queue).restore(pending, processed);
        self.queue_is_custom = true;
        self
    }

    /// Crawl from `start_url` and return every crawled URL, with
    /// where it was found and at what depth. A shortcut for a crawl
    /// with a collecting observer.
    pub fn found_urls(&self, start_url: &str) -> Result<Vec<FoundUrl>, CrawlerError> {
        struct Collector(Vec<FoundUrl>);
        impl Observer for Collector {
            fn on_page(&mut self, page: &Page) {
                self.0.push(FoundUrl {
                    url: page.url.clone(),
                    found_on_url: page.found_on_url.clone(),
                    link_text: page.link_text.clone(),
                    resource_type: page.resource_type,
                    depth: page.depth,
                });
            }
        }
        let mut collector = Collector(vec![]);
        self.crawl(start_url, &mut collector)?;
        Ok(collector.0)
    }

    /// Crawl from `start_url`, calling `observer` for each page.
    /// Returns a summary report.
    ///
    /// The start URL is rejected before any connection is attempted
    /// when it points at a non-public host and private hosts are not
    /// allowed (see [`Crawler::allow_private_hosts`]).
    pub fn crawl(
        &self,
        start_url: &str,
        observer: &mut dyn Observer,
    ) -> Result<CrawlReport, CrawlerError> {
        let start = parse_start_url(start_url, &self.default_scheme)
            .map_err(|e| CrawlerError::InvalidUrl(start_url.to_string(), e))?;
        let fake_mode = self.fake.is_some();
        if !fake_mode {
            self.check_host(&start)?;
        }
        let client = if fake_mode {
            None
        } else {
            Some(self.build_client()?)
        };
        if !self.queue_is_custom {
            *lock(&self.queue) = Box::new(ArrayCrawlQueue::new());
        }
        let start_item = CrawlUrl::new(normalize(&start), 0);
        let discovered = Mutex::new(HashSet::from([normalize(&start)]));
        lock(&self.queue).push(start_item);

        let call_start = Instant::now();
        let total_start = {
            let mut guard = lock(&self.total_start);
            *guard.get_or_insert(call_start)
        };
        let total_deadline = self.time_limit.map(|d| total_start + d);
        let per_execution_deadline = self.time_limit_per_execution.map(|d| call_start + d);

        let state = Mutex::new(EngineState {
            in_flight: 0,
            stopped: false,
            reason: FinishReason::Completed,
        });
        let condvar = Condvar::new();
        let counters = Mutex::new(Counters::default());
        let robots = Mutex::new(HashMap::new());
        let observer_slot: Mutex<&mut dyn Observer> = Mutex::new(observer);
        {
            let ctx = CrawlCtx {
                client: client.as_ref(),
                observer: &observer_slot,
                queue: &self.queue,
                state: &state,
                condvar: &condvar,
                discovered: &discovered,
                counters: &counters,
                robots: &robots,
                total_deadline,
                per_execution_deadline,
                base_url: start.to_string(),
            };
            std::thread::scope(|s| {
                for _ in 0..self.concurrency {
                    s.spawn(|| self.worker_loop(&ctx));
                }
            });
        }

        let (crawled, failed) = {
            let c = lock(&counters);
            (c.crawled, c.failed)
        };
        let progress = CrawlProgress {
            urls_found: lock(&discovered).len(),
            urls_processed: crawled + failed,
            urls_crawled: crawled,
            urls_failed: failed,
        };
        let mut reason = lock(&state).reason;
        if reason == FinishReason::Completed {
            // The queue drained, but the crawl may still have run
            // past a time limit (a slow final request) or past a
            // stop request that arrived mid-fetch. Say so: the
            // limit is a bound on the crawl, not just on scheduling.
            if let Some(callback) = &self.should_stop {
                if callback(self) {
                    reason = FinishReason::Interrupted;
                }
            }
            if reason == FinishReason::Completed {
                let now = Instant::now();
                if total_deadline.map(|d| now >= d).unwrap_or(false)
                    || per_execution_deadline.map(|d| now >= d).unwrap_or(false)
                {
                    reason = FinishReason::TimeLimitReached;
                }
            }
        }
        let observer = observer_slot
            .into_inner()
            .unwrap_or_else(|e| e.into_inner());
        observer.on_finished(reason, &progress);
        if let Some(callback) = &self.on_finished {
            callback(reason, &progress);
        }
        Ok(CrawlReport {
            pages_crawled: crawled,
            pages_failed: failed,
            urls_seen: progress.urls_found,
            finish_reason: reason,
        })
    }

    /// One worker thread: take URLs from the queue until it drains
    /// or the crawl is stopped. Limits are checked after popping:
    /// a crawl whose queue drains exactly at the limit still
    /// finishes `Completed`, and an item popped past a limit goes
    /// back on the queue unprocessed so a later crawl with the same
    /// queue resumes with it.
    fn worker_loop(&self, ctx: &CrawlCtx) {
        loop {
            let item = {
                let mut st = lock(ctx.state);
                loop {
                    if st.stopped {
                        return;
                    }
                    if let Some(item) = lock(ctx.queue).pop() {
                        st.in_flight += 1;
                        break item;
                    }
                    if st.in_flight == 0 {
                        return;
                    }
                    st = ctx.condvar.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            };
            if let Some(reason) = self.stop_reason(ctx) {
                let mut st = lock(ctx.state);
                lock(ctx.queue).requeue(item);
                st.stopped = true;
                st.reason = reason;
                st.in_flight -= 1;
                ctx.condvar.notify_all();
                return;
            }
            let outcome = self.process_item(&item, ctx);
            if outcome == ItemOutcome::Attempted {
                lock(ctx.queue).mark_processed(&item.url);
            }
            {
                let mut st = lock(ctx.state);
                st.in_flight -= 1;
                ctx.condvar.notify_all();
            }
        }
    }

    /// Why the crawl should stop now, if it should: the stop
    /// callback, a time limit, or a page limit.
    fn stop_reason(&self, ctx: &CrawlCtx) -> Option<FinishReason> {
        if let Some(callback) = &self.should_stop {
            if callback(self) {
                return Some(FinishReason::Interrupted);
            }
        }
        let now = Instant::now();
        if let Some(deadline) = ctx.total_deadline {
            if now >= deadline {
                return Some(FinishReason::TimeLimitReached);
            }
        }
        if let Some(deadline) = ctx.per_execution_deadline {
            if now >= deadline {
                return Some(FinishReason::TimeLimitReached);
            }
        }
        let processed = {
            let c = lock(ctx.counters);
            c.crawled + c.failed
        };
        if processed >= self.max_pages {
            return Some(FinishReason::CrawlLimitReached);
        }
        if let Some(limit) = self.limit_per_execution {
            if processed >= limit {
                return Some(FinishReason::CrawlLimitReached);
            }
        }
        None
    }

    /// The effective profile: the custom one when installed, else
    /// same-host or all-URLs from the scope settings.
    fn effective_profile(&self) -> Arc<dyn CrawlProfile> {
        if let Some(profile) = &self.profile {
            return profile.clone();
        }
        if self.internal_only {
            Arc::new(
                crate::CrawlInternalUrls::new()
                    .match_www(self.match_www)
                    .include_subdomains(self.include_subdomains),
            )
        } else {
            Arc::new(crate::CrawlAllUrls)
        }
    }

    fn progress(&self, ctx: &CrawlCtx) -> CrawlProgress {
        let (crawled, failed) = {
            let c = lock(ctx.counters);
            (c.crawled, c.failed)
        };
        CrawlProgress {
            urls_found: lock(ctx.discovered).len(),
            urls_processed: crawled + failed,
            urls_crawled: crawled,
            urls_failed: failed,
        }
    }

    fn report_error(&self, ctx: &CrawlCtx, item: &CrawlUrl, error: CrawlerError) {
        lock(ctx.counters).failed += 1;
        let progress = self.progress(ctx);
        {
            let mut observer = lock(ctx.observer);
            observer.on_error(&item.url, &error);
        }
        if let Some(callback) = &self.on_failed {
            callback(
                &item.url,
                &error,
                &progress,
                item.found_on_url.as_deref(),
                item.link_text.as_deref(),
                Some(item.resource_type),
            );
        }
    }

    /// Queue `item`, waking a waiting worker. The state lock is held
    /// across the push so a worker cannot miss the wakeup between
    /// checking the queue and sleeping on the condvar.
    fn enqueue(&self, ctx: &CrawlCtx, item: CrawlUrl) {
        let _state = lock(ctx.state);
        lock(ctx.queue).push(item);
        ctx.condvar.notify_all();
    }

    fn process_item(&self, item: &CrawlUrl, ctx: &CrawlCtx) -> ItemOutcome {
        let url_str = item.url.clone();
        let Ok(url) = Url::parse(&url_str) else {
            self.report_error(
                ctx,
                item,
                CrawlerError::MalformedUrl {
                    url: url_str,
                    found_on: item.found_on_url.clone().unwrap_or_default(),
                    reason: "could not parse URL".to_string(),
                },
            );
            return ItemOutcome::Attempted;
        };
        if ctx.client.is_some() {
            if let Err(e) = self.check_host(&url) {
                self.report_error(ctx, item, e);
                return ItemOutcome::Attempted;
            }
        }
        if ctx.client.is_some() && self.respect_robots && !self.robots_allowed(ctx, &url) {
            return ItemOutcome::Skipped;
        }
        {
            let mut observer = lock(ctx.observer);
            observer.on_will_crawl(
                &url_str,
                item.link_text.as_deref(),
                Some(item.resource_type),
            );
        }
        if let Some(callback) = &self.on_will_crawl {
            callback(
                &url_str,
                item.link_text.as_deref(),
                Some(item.resource_type),
            );
        }
        let started = Instant::now();
        let fetched = self.fetch_item(ctx, &url, item);
        let elapsed = started.elapsed();
        if let Some(throttle) = &self.throttle {
            lock(throttle).record_response_time(elapsed.as_secs_f64());
        }
        match fetched {
            Ok((page, extracted)) => {
                lock(ctx.counters).crawled += 1;
                self.process_links(ctx, &extracted, item);
                let progress = self.progress(ctx);
                {
                    let mut observer = lock(ctx.observer);
                    observer.on_page(&page);
                }
                if let Some(callback) = &self.on_crawled {
                    callback(&url_str, &page, &progress);
                }
            }
            Err(e) => {
                self.report_error(ctx, item, e);
            }
        }
        if let Some(throttle) = &self.throttle {
            lock(throttle).sleep();
        } else if ctx.client.is_some() && !self.delay.is_zero() {
            // A robots.txt Crawl-delay larger than the configured
            // delay wins for this host. With robots disabled there
            // is no robots.txt fetch at all.
            let robots_delay = if self.respect_robots {
                self.robots_delay(ctx, &url)
            } else {
                Duration::ZERO
            };
            let delay = self.delay.max(robots_delay);
            std::thread::sleep(delay);
        }
        ItemOutcome::Attempted
    }

    fn process_links(&self, ctx: &CrawlCtx, extracted: &[ExtractedUrl], item: &CrawlUrl) {
        if item.depth >= self.max_depth {
            return;
        }
        let profile = self.effective_profile();
        for ex in extracted {
            if let Some(reason) = &ex.malformed_reason {
                let error = CrawlerError::MalformedUrl {
                    url: ex.url.clone(),
                    found_on: item.url.clone(),
                    reason: reason.clone(),
                };
                lock(ctx.counters).failed += 1;
                let progress = self.progress(ctx);
                {
                    let mut observer = lock(ctx.observer);
                    observer.on_error(&ex.url, &error);
                }
                if let Some(callback) = &self.on_failed {
                    callback(
                        &ex.url,
                        &error,
                        &progress,
                        Some(&item.url),
                        ex.link_text.as_deref(),
                        Some(ex.resource_type),
                    );
                }
                continue;
            }
            let normalized = crate::queue::normalize_url(&ex.url).to_string();
            lock(ctx.discovered).insert(normalized.clone());
            if self
                .never_patterns
                .iter()
                .any(|p| crate::wildcard_matches(p, &normalized))
            {
                continue;
            }
            let always = self
                .always_patterns
                .iter()
                .any(|p| crate::wildcard_matches(p, &normalized));
            if !always && !profile.should_crawl(&normalized, &ctx.base_url) {
                continue;
            }
            self.enqueue(
                ctx,
                CrawlUrl {
                    url: normalized,
                    depth: item.depth + 1,
                    found_on_url: Some(item.url.clone()),
                    link_text: ex.link_text.clone(),
                    resource_type: ex.resource_type,
                },
            );
        }
    }

    fn fetch_item(
        &self,
        ctx: &CrawlCtx,
        url: &Url,
        item: &CrawlUrl,
    ) -> Result<(Page, Vec<ExtractedUrl>), CrawlerError> {
        if let Some(fake) = &self.fake {
            let key = crate::queue::normalize_url(&item.url);
            let Some(response) = fake.get(&item.url).or_else(|| fake.get(key)) else {
                return Err(CrawlerError::FakeUrlMissing(item.url.clone()));
            };
            let headers = response
                .content_type
                .clone()
                .map(|ct| vec![("Content-Type".to_string(), ct)])
                .unwrap_or_default();
            return Ok(self.make_page(
                url,
                response.status,
                &response.body,
                headers,
                item,
                Duration::ZERO,
            ));
        }
        if let Some(renderer) = &self.renderer {
            let rendered = renderer.render(&item.url)?;
            return Ok(self.make_page(
                url,
                rendered.status,
                &rendered.body,
                vec![],
                item,
                Duration::ZERO,
            ));
        }
        let client = ctx.client.expect("a client exists outside fake mode");
        self.fetch_http(client, url, item)
    }

    fn fetch_http(
        &self,
        client: &Client,
        url: &Url,
        item: &CrawlUrl,
    ) -> Result<(Page, Vec<ExtractedUrl>), CrawlerError> {
        let started = Instant::now();
        let mut request = client.get(url.clone());
        if let Some((user, pass)) = &self.basic_auth {
            request = request.basic_auth(user, Some(pass));
        }
        let response = request.send().map_err(|e| CrawlerError::RequestFailed {
            url: url.to_string(),
            source: e,
        })?;
        let status = response.status().as_u16();
        let final_url = response.url().clone();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.to_string(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect();
        // Refuse oversized bodies without loading them fully into memory.
        if let Some(len) = response.content_length() {
            if len > self.max_body_bytes as u64 {
                return Err(CrawlerError::BodyTooLarge {
                    url: url.to_string(),
                    limit: self.max_body_bytes,
                });
            }
        }
        let mut bytes: Vec<u8> = Vec::new();
        {
            use std::io::Read as _;
            let mut limited = response.take(self.max_body_bytes as u64 + 1);
            limited
                .read_to_end(&mut bytes)
                .map_err(|e| CrawlerError::ReadFailed {
                    url: url.to_string(),
                    source: e,
                })?;
        }
        if bytes.len() > self.max_body_bytes {
            return Err(CrawlerError::BodyTooLarge {
                url: url.to_string(),
                limit: self.max_body_bytes,
            });
        }
        let body = String::from_utf8_lossy(&bytes).into_owned();
        let elapsed = started.elapsed();
        Ok(self.make_page(&final_url, status, &body, headers, item, elapsed))
    }

    /// Build a [`Page`] (and its extracted URLs) from a raw response.
    /// MIME filtering, the HTML check and the `nofollow` check all
    /// happen here, so fake, rendered and real fetches behave alike.
    fn make_page(
        &self,
        url: &Url,
        status: u16,
        body: &str,
        headers: Vec<(String, String)>,
        item: &CrawlUrl,
        response_time: Duration,
    ) -> (Page, Vec<ExtractedUrl>) {
        let content_type = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| value.clone());
        let mime = content_type.as_deref().map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        });
        let mime_allowed = match (&self.allowed_mime_types, &mime) {
            (Some(allowed), Some(mime)) => allowed.iter().any(|a| a.eq_ignore_ascii_case(mime)),
            _ => true,
        };
        let is_html = match &mime {
            None => true,
            Some(mime) => mime == "text/html" || mime == "application/xhtml+xml",
        };
        let mut extracted = Vec::new();
        let mut links = Vec::new();
        if mime_allowed && is_html && !page_disallows_following(body, &headers) {
            extracted = self.parser.extract_urls(body, url.as_str());
            for ex in &extracted {
                if ex.malformed_reason.is_none() && ex.resource_type == ResourceType::Link {
                    links.push(ex.url.clone());
                }
            }
        }
        let body = if mime_allowed {
            body.to_string()
        } else {
            String::new()
        };
        let page = Page {
            url: url.to_string(),
            status,
            body,
            links,
            headers,
            depth: item.depth,
            found_on_url: item.found_on_url.clone(),
            link_text: item.link_text.clone(),
            resource_type: item.resource_type,
            response_time,
        };
        (page, extracted)
    }

    /// Reject a URL whose host is non-public, unless private hosts are
    /// allowed. Runs before any connection is attempted.
    fn check_host(&self, url: &Url) -> Result<(), CrawlerError> {
        if self.allow_private_hosts {
            return Ok(());
        }
        match host_block_reason(url) {
            Some(reason) => Err(CrawlerError::BlockedHost(format!(
                "{} ({reason})",
                url.as_str()
            ))),
            None => Ok(()),
        }
    }

    fn build_client(&self) -> Result<Client, CrawlerError> {
        let allow_private = self.allow_private_hosts;
        let mut builder = Client::builder()
            .user_agent(&self.user_agent)
            .timeout(self.timeout)
            // Redirects are re-checked: a public URL that redirects to
            // a loopback / metadata address is stopped, not followed,
            // and a redirect to a non-HTTP(S) scheme is never followed.
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                if redirect_allowed(attempt.url(), allow_private) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }));
        if let Some(proxy_url) = &self.proxy {
            let proxy = reqwest::Proxy::all(proxy_url).map_err(|e| {
                CrawlerError::InvalidConfiguration(format!("invalid proxy {proxy_url:?}: {e}"))
            })?;
            builder = builder.proxy(proxy);
        }
        if !self.headers.is_empty() {
            let mut map = reqwest::header::HeaderMap::new();
            for (name, value) in &self.headers {
                let name =
                    reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|e| {
                        CrawlerError::InvalidConfiguration(format!(
                            "invalid header name {name:?}: {e}"
                        ))
                    })?;
                let value = reqwest::header::HeaderValue::from_str(value).map_err(|e| {
                    CrawlerError::InvalidConfiguration(format!(
                        "invalid header value for {name:?}: {e}"
                    ))
                })?;
                map.insert(name, value);
            }
            builder = builder.default_headers(map);
        }
        builder.build().map_err(|e| {
            CrawlerError::InvalidConfiguration(format!("could not build HTTP client: {e}"))
        })
    }

    /// The `robots.txt` rules for `url`'s host, fetched once per
    /// crawl and cached. `None` means no rules (fetch failed or no
    /// `robots.txt`): everything is allowed.
    fn robots_rules_for(&self, ctx: &CrawlCtx, url: &Url) -> Option<RobotsRules> {
        let host = url.host_str()?;
        let port = url.port_or_known_default().unwrap_or(80);
        let key = format!("{}://{host}:{port}", url.scheme());
        if let Some(cached) = lock(ctx.robots).get(&key) {
            return cached.clone();
        }
        let rules = self.fetch_robots(ctx, url);
        lock(ctx.robots).insert(key, rules.clone());
        rules
    }

    fn fetch_robots(&self, ctx: &CrawlCtx, url: &Url) -> Option<RobotsRules> {
        let client = ctx.client?;
        let host = url.host_str()?;
        let port_part = match url.port() {
            Some(port) => format!(":{port}"),
            None => String::new(),
        };
        let robots_url =
            Url::parse(&format!("{}://{host}{port_part}/robots.txt", url.scheme())).ok()?;
        let response = client.get(robots_url).send().ok()?;
        if !response.status().is_success() {
            return None;
        }
        // Cap the document at 1 MiB: a hostile robots.txt must not
        // exhaust memory.
        if let Some(len) = response.content_length() {
            if len > 1024 * 1024 {
                return None;
            }
        }
        let mut bytes: Vec<u8> = Vec::new();
        {
            use std::io::Read as _;
            let mut limited = response.take(1024 * 1024 + 1);
            limited.read_to_end(&mut bytes).ok()?;
        }
        if bytes.len() > 1024 * 1024 {
            return None;
        }
        Some(RobotsRules::parse(&String::from_utf8_lossy(&bytes)))
    }

    fn robots_allowed(&self, ctx: &CrawlCtx, url: &Url) -> bool {
        let Some(rules) = self.robots_rules_for(ctx, url) else {
            return true;
        };
        let path = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_string(),
        };
        rules.is_allowed(&self.user_agent, &path)
    }

    fn robots_delay(&self, ctx: &CrawlCtx, url: &Url) -> Duration {
        self.robots_rules_for(ctx, url)
            .and_then(|rules| rules.crawl_delay(&self.user_agent))
            .unwrap_or(Duration::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RenderedPage;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn parse_start_url_adds_the_default_scheme() {
        assert_eq!(
            parse_start_url("example.com", "https").unwrap().as_str(),
            "https://example.com/"
        );
        assert_eq!(
            parse_start_url("example.com/docs", "https")
                .unwrap()
                .as_str(),
            "https://example.com/docs"
        );
        assert_eq!(
            parse_start_url("localhost:8080", "http").unwrap().as_str(),
            "http://localhost:8080/"
        );
        assert_eq!(
            parse_start_url("https://example.com/", "https")
                .unwrap()
                .as_str(),
            "https://example.com/"
        );
        assert!(parse_start_url("not a url", "https").is_err());
    }

    #[test]
    fn redirect_policy_blocks_private_and_non_http_targets() {
        // IP literals are used for the public case: this VM has no
        // DNS for example.com, and the check does a real lookup.
        assert!(redirect_allowed(
            &Url::parse("https://8.8.8.8/x").unwrap(),
            false
        ));
        assert!(!redirect_allowed(
            &Url::parse("http://127.0.0.1/x").unwrap(),
            false
        ));
        assert!(!redirect_allowed(
            &Url::parse("http://169.254.169.254/latest/meta-data/").unwrap(),
            false
        ));
        assert!(redirect_allowed(
            &Url::parse("http://127.0.0.1/x").unwrap(),
            true
        ));
        assert!(!redirect_allowed(
            &Url::parse("file:///etc/passwd").unwrap(),
            true
        ));
        assert!(!redirect_allowed(
            &Url::parse("ftp://example.com/x").unwrap(),
            true
        ));
    }

    #[test]
    fn ipv4_mapped_ipv6_literals_are_blocked() {
        // SECURITY: ::ffff:127.0.0.1 is 127.0.0.1 in disguise. An
        // earlier version of the check only looked at the IPv6
        // ranges and let this through.
        for url in [
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:10.0.0.5]/",
            "http://[::ffff:169.254.169.254]/",
            "http://[::127.0.0.1]/",
        ] {
            let parsed = Url::parse(url).unwrap();
            assert!(
                host_block_reason(&parsed).is_some(),
                "{url} must be blocked"
            );
        }
        assert!(host_block_reason(&Url::parse("http://[::ffff:8.8.8.8]/").unwrap()).is_none());
    }

    #[test]
    fn invalid_header_and_proxy_are_configuration_errors() {
        struct Noop;
        impl Observer for Noop {
            fn on_page(&mut self, _page: &Page) {}
        }
        let err = Crawler::new()
            .header("not a header name", "x")
            .allow_private_hosts(true)
            .crawl("http://127.0.0.1:9/", &mut Noop)
            .unwrap_err();
        assert!(matches!(err, CrawlerError::InvalidConfiguration(_)));
        let err = Crawler::new()
            .proxy("://bad proxy url")
            .allow_private_hosts(true)
            .crawl("http://127.0.0.1:9/", &mut Noop)
            .unwrap_err();
        assert!(matches!(err, CrawlerError::InvalidConfiguration(_)));
    }

    /// A tiny two-page site served on localhost for the crawl test.
    fn serve_site() -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let pages: Arc<std::collections::HashMap<String, String>> = Arc::new(
            [
                (
                    "/".to_string(),
                    "<a href=\"/page2\">two</a><a href=\"/missing\">gone</a>".to_string(),
                ),
                ("/page2".to_string(), "<p>page two</p>".to_string()),
            ]
            .into_iter()
            .collect(),
        );
        let handle = thread::spawn(move || {
            // Serve up to 8 requests, then stop (the crawl fetches
            // /robots.txt first, which 404s).
            for mut stream in listener.incoming().take(8).flatten() {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/")
                    .to_string();
                let (status, body) = match pages.get(&path) {
                    Some(body) => ("200 OK", body.clone()),
                    None => ("404 Not Found", "not found".to_string()),
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (port, handle)
    }

    struct Collector {
        pages: Vec<Page>,
        errors: Vec<String>,
    }

    impl Observer for Collector {
        fn on_page(&mut self, page: &Page) {
            self.pages.push(page.clone());
        }
        fn on_error(&mut self, url: &str, _error: &CrawlerError) {
            self.errors.push(url.to_string());
        }
    }

    #[test]
    fn crawl_follows_links_and_reports_statuses() {
        let (port, server) = serve_site();
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let report = Crawler::new()
            .max_depth(2)
            .delay(Duration::from_millis(0))
            .allow_private_hosts(true)
            .crawl(&format!("http://127.0.0.1:{port}/"), &mut collector)
            .unwrap();
        assert_eq!(report.pages_crawled, 3); // /, /page2, /missing (404)
        assert_eq!(report.pages_failed, 0);
        assert_eq!(report.finish_reason, FinishReason::Completed);
        let urls: Vec<&str> = collector.pages.iter().map(|p| p.url.as_str()).collect();
        assert!(urls.iter().any(|u| u.ends_with("/page2")));
        let missing = collector
            .pages
            .iter()
            .find(|p| p.url.ends_with("/missing"))
            .unwrap();
        assert_eq!(missing.status, 404);
        drop(server);
    }

    #[test]
    fn max_pages_limits_the_crawl() {
        let (port, server) = serve_site();
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let report = Crawler::new()
            .max_pages(1)
            .delay(Duration::from_millis(0))
            .allow_private_hosts(true)
            .crawl(&format!("http://127.0.0.1:{port}/"), &mut collector)
            .unwrap();
        assert_eq!(report.pages_crawled, 1);
        assert_eq!(collector.pages.len(), 1);
        assert_eq!(report.finish_reason, FinishReason::CrawlLimitReached);
        drop(server);
    }

    #[test]
    fn unreachable_host_reports_errors_through_observer() {
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let report = Crawler::new()
            .timeout(Duration::from_millis(300))
            .delay(Duration::from_millis(0))
            .allow_private_hosts(true)
            .crawl("http://127.0.0.1:1/", &mut collector)
            .unwrap();
        assert_eq!(report.pages_failed, 1);
        assert_eq!(collector.errors.len(), 1);
    }

    #[test]
    fn private_hosts_are_blocked_by_default() {
        // SECURITY: without any host check the crawler happily
        // fetches loopback, RFC-1918, link-local (cloud metadata
        // 169.254.169.254), and other non-public addresses. These
        // must fail BEFORE any connection is attempted.
        struct Noop;
        impl Observer for Noop {
            fn on_page(&mut self, _page: &Page) {}
        }
        for url in [
            "http://127.0.0.1:9/",
            "http://10.0.0.5/",
            "http://192.168.1.1/",
            "http://172.16.0.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
        ] {
            let err = Crawler::new()
                .timeout(Duration::from_millis(500))
                .delay(Duration::from_millis(0))
                .crawl(url, &mut Noop)
                .unwrap_err();
            assert!(
                matches!(err, CrawlerError::BlockedHost(_)),
                "{url} must be blocked, got {err:?}"
            );
        }
    }

    #[test]
    fn private_host_opt_in_allows_local_test_servers() {
        // The block is opt-out: local test servers keep working when the
        // caller explicitly allows private hosts.
        let (port, server) = serve_site();
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let report = Crawler::new()
            .max_depth(2)
            .delay(Duration::from_millis(0))
            .allow_private_hosts(true)
            .crawl(&format!("http://127.0.0.1:{port}/"), &mut collector)
            .unwrap();
        assert_eq!(report.pages_crawled, 3);
        drop(server);
    }

    #[test]
    fn fake_mode_crawls_without_http() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"/about\">About</a>"),
        );
        responses.insert(
            "https://example.com/about".to_string(),
            FakeResponse::html("<p>about</p>"),
        );
        let urls = Crawler::new()
            .fake(responses)
            .found_urls("https://example.com/")
            .unwrap();
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0].depth, 0);
        assert_eq!(urls[1].url, "https://example.com/about");
        assert_eq!(urls[1].depth, 1);
        assert_eq!(urls[1].link_text.as_deref(), Some("About"));
        assert_eq!(
            urls[1].found_on_url.as_deref(),
            Some("https://example.com/")
        );
    }

    #[test]
    fn fake_mode_reports_missing_urls_as_failures() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"/gone\">Gone</a>"),
        );
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let report = Crawler::new()
            .fake(responses)
            .crawl("https://example.com/", &mut collector)
            .unwrap();
        assert_eq!(report.pages_crawled, 1);
        assert_eq!(report.pages_failed, 1);
        assert_eq!(collector.errors, vec!["https://example.com/gone"]);
    }

    #[test]
    fn per_execution_limit_resumes_with_a_shared_queue() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"/a\">A</a><a href=\"/b\">B</a>"),
        );
        responses.insert(
            "https://example.com/a".to_string(),
            FakeResponse::html("<p>a</p>"),
        );
        responses.insert(
            "https://example.com/b".to_string(),
            FakeResponse::html("<p>b</p>"),
        );
        let crawler = Crawler::new()
            .fake(responses)
            .crawl_queue(ArrayCrawlQueue::new())
            .limit_per_execution(1);
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let first = crawler
            .crawl("https://example.com/", &mut collector)
            .unwrap();
        assert_eq!(first.pages_crawled, 1);
        assert_eq!(first.finish_reason, FinishReason::CrawlLimitReached);
        assert_eq!(crawler.queue_snapshot().len(), 2);
        let second = crawler
            .crawl("https://example.com/", &mut collector)
            .unwrap();
        assert_eq!(second.pages_crawled, 1);
        let third = crawler
            .crawl("https://example.com/", &mut collector)
            .unwrap();
        assert_eq!(third.pages_crawled, 1);
        assert_eq!(third.finish_reason, FinishReason::Completed);
        assert_eq!(collector.pages.len(), 3);
    }

    #[test]
    fn should_stop_callback_interrupts_the_crawl() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"/a\">A</a>"),
        );
        responses.insert(
            "https://example.com/a".to_string(),
            FakeResponse::html("<p>a</p>"),
        );
        let crawler = Crawler::new()
            .fake(responses)
            .should_stop_callback(|_| true);
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let report = crawler
            .crawl("https://example.com/", &mut collector)
            .unwrap();
        assert_eq!(report.pages_crawled, 0);
        assert_eq!(report.finish_reason, FinishReason::Interrupted);
    }

    #[test]
    fn time_limit_per_execution_stops_the_crawl() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"/a\">A</a>"),
        );
        responses.insert(
            "https://example.com/a".to_string(),
            FakeResponse::html("<p>a</p>"),
        );
        let crawler = Crawler::new()
            .fake(responses)
            .time_limit_per_execution(Duration::from_nanos(1));
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let report = crawler
            .crawl("https://example.com/", &mut collector)
            .unwrap();
        assert_eq!(report.finish_reason, FinishReason::TimeLimitReached);
    }

    #[test]
    fn custom_profile_and_never_patterns_filter_urls() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html(
                "<a href=\"/docs/guide\">Guide</a><a href=\"/admin\">Admin</a><a href=\"/private/x\">P</a>",
            ),
        );
        responses.insert(
            "https://example.com/docs/guide".to_string(),
            FakeResponse::html("<p>guide</p>"),
        );
        responses.insert(
            "https://example.com/admin".to_string(),
            FakeResponse::html("<p>admin</p>"),
        );
        responses.insert(
            "https://example.com/private/x".to_string(),
            FakeResponse::html("<p>private</p>"),
        );
        struct DocsOnly;
        impl CrawlProfile for DocsOnly {
            fn should_crawl(&self, url: &str, _base: &str) -> bool {
                url.contains("/docs/")
            }
        }
        let urls = Crawler::new()
            .fake(responses)
            .crawl_profile(DocsOnly)
            .never_crawl(["*/admin*"])
            .found_urls("https://example.com/")
            .unwrap();
        // /docs/guide via the profile; /admin blocked by the pattern
        // even though the profile would reject it anyway; /private/x
        // rejected by the profile.
        assert_eq!(
            urls.iter().map(|u| u.url.as_str()).collect::<Vec<_>>(),
            vec!["https://example.com/", "https://example.com/docs/guide"]
        );
    }

    #[test]
    fn always_crawl_overrides_the_profile() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html(
                "<a href=\"/critical-page\">Critical</a><a href=\"/other\">Other</a>",
            ),
        );
        responses.insert(
            "https://example.com/critical-page".to_string(),
            FakeResponse::html("<p>critical</p>"),
        );
        responses.insert(
            "https://example.com/other".to_string(),
            FakeResponse::html("<p>other</p>"),
        );
        struct Nothing;
        impl CrawlProfile for Nothing {
            fn should_crawl(&self, _url: &str, _base: &str) -> bool {
                false
            }
        }
        let urls = Crawler::new()
            .fake(responses)
            .crawl_profile(Nothing)
            .always_crawl(["*/critical-page*"])
            .found_urls("https://example.com/")
            .unwrap();
        assert_eq!(
            urls.iter().map(|u| u.url.as_str()).collect::<Vec<_>>(),
            vec!["https://example.com/", "https://example.com/critical-page"]
        );
    }

    #[test]
    fn subdomains_and_www_scope_work() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"https://blog.example.com/p\">Blog</a><a href=\"https://www.example.com/w\">W</a>"),
        );
        responses.insert(
            "https://blog.example.com/p".to_string(),
            FakeResponse::html("<p>blog</p>"),
        );
        responses.insert(
            "https://www.example.com/w".to_string(),
            FakeResponse::html("<p>www</p>"),
        );
        let plain = Crawler::new()
            .fake(responses.clone())
            .found_urls("https://example.com/")
            .unwrap();
        assert_eq!(plain.len(), 1);
        let wide = Crawler::new()
            .fake(responses)
            .include_subdomains()
            .match_www()
            .found_urls("https://example.com/")
            .unwrap();
        assert_eq!(wide.len(), 3);
    }

    #[test]
    fn allowed_mime_types_empty_the_body_of_other_types() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"/data\">Data</a>"),
        );
        responses.insert(
            "https://example.com/data".to_string(),
            FakeResponse::new(200, "<a href=\"/deep\">Deep</a>")
                .with_content_type("application/json"),
        );
        responses.insert(
            "https://example.com/deep".to_string(),
            FakeResponse::html("<p>deep</p>"),
        );
        struct Capture(Vec<Page>);
        impl Observer for Capture {
            fn on_page(&mut self, page: &Page) {
                self.0.push(page.clone());
            }
        }
        let mut capture = Capture(vec![]);
        let report = Crawler::new()
            .fake(responses)
            .allowed_mime_types(["text/html"])
            .crawl("https://example.com/", &mut capture)
            .unwrap();
        assert_eq!(report.pages_crawled, 2);
        let data = capture.0.iter().find(|p| p.url.ends_with("/data")).unwrap();
        assert_eq!(data.body, "");
        assert!(data.links.is_empty());
    }

    #[test]
    fn concurrent_crawl_fetches_everything() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"/a\">A</a><a href=\"/b\">B</a><a href=\"/c\">C</a>"),
        );
        for name in ["a", "b", "c"] {
            responses.insert(
                format!("https://example.com/{name}"),
                FakeResponse::html("<p>page</p>"),
            );
        }
        let mut collector = Collector {
            pages: vec![],
            errors: vec![],
        };
        let report = Crawler::new()
            .fake(responses)
            .concurrency(4)
            .crawl("https://example.com/", &mut collector)
            .unwrap();
        assert_eq!(report.pages_crawled, 4);
        assert_eq!(report.finish_reason, FinishReason::Completed);
        assert_eq!(collector.pages.len(), 4);
    }

    #[test]
    fn renderer_replaces_the_fetch() {
        // The renderer answers the start URL with rendered HTML
        // (the server's own "/" body is ignored); the link it
        // extracts is then fetched from the local server for real.
        struct StaticRenderer;
        impl JavaScriptRenderer for StaticRenderer {
            fn render(&self, url: &str) -> Result<RenderedPage, CrawlerError> {
                Ok(RenderedPage {
                    status: 200,
                    body: format!("<p>rendered {url}</p><a href=\"/page2\">Next</a>"),
                })
            }
        }
        let (port, server) = serve_site();
        let urls = Crawler::new()
            .execute_javascript(StaticRenderer)
            .delay(Duration::from_millis(0))
            .allow_private_hosts(true)
            .found_urls(&format!("http://127.0.0.1:{port}/"))
            .unwrap();
        assert_eq!(urls.len(), 2);
        assert!(urls[0].url.ends_with('/'));
        assert!(urls[1].url.ends_with("/page2"));
        drop(server);
    }

    #[test]
    fn on_finished_is_called_with_progress() {
        struct Finisher {
            reason: Option<FinishReason>,
            progress: Option<CrawlProgress>,
        }
        impl Observer for Finisher {
            fn on_page(&mut self, _page: &Page) {}
            fn on_finished(&mut self, reason: FinishReason, progress: &CrawlProgress) {
                self.reason = Some(reason);
                self.progress = Some(*progress);
            }
        }
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/".to_string(),
            FakeResponse::html("<a href=\"/a\">A</a>"),
        );
        responses.insert(
            "https://example.com/a".to_string(),
            FakeResponse::html("<p>a</p>"),
        );
        let mut finisher = Finisher {
            reason: None,
            progress: None,
        };
        Crawler::new()
            .fake(responses)
            .crawl("https://example.com/", &mut finisher)
            .unwrap();
        assert_eq!(finisher.reason, Some(FinishReason::Completed));
        let progress = finisher.progress.unwrap();
        assert_eq!(progress.urls_crawled, 2);
        assert_eq!(progress.urls_found, 2);
        assert_eq!(progress.urls_processed, 2);
    }
}
