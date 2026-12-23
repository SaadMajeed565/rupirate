//! Check robots.txt, robots meta tags, and response headers together.
//!
//! HTTP operations are blocking and use a 60-second timeout by default.
//! In an async application, run these methods on a blocking worker or
//! parse content fetched by your own HTTP client using the individual
//! parser types.
//!
//! By default only HTTP(S) page URLs are accepted. A local path is
//! refused with [`Error::UnsupportedScheme`] so a caller-supplied URL
//! cannot turn the checker into a local-file reader; opt in with
//! [`Robots::allow_local_files`] for tests and offline checks.

use std::time::Duration;

use crate::{Error, RobotsHeaders, RobotsMeta, RobotsTxt};

/// Check robots.txt, robots meta tags, and response headers together.
#[derive(Debug, Clone)]
#[must_use]
pub struct Robots {
    user_agent: Option<String>,
    txt: Option<RobotsTxt>,
    allow_local_files: bool,
    timeout: Duration,
}

impl Default for Robots {
    fn default() -> Self {
        Self {
            user_agent: None,
            txt: None,
            allow_local_files: false,
            timeout: Duration::from_secs(60),
        }
    }
}

impl Robots {
    /// Create a checker that discovers `/robots.txt` on each page's
    /// origin.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a checker that discovers `/robots.txt` on each page's
    /// origin.
    #[deprecated(since = "0.2.0", note = "use Robots::new")]
    pub fn create() -> Self {
        Self::new()
    }

    /// Set the user agent for robots.txt selection, agent-specific meta
    /// tags and headers, and page HTTP requests.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = Some(user_agent.into());
        self
    }

    /// Use an already parsed robots.txt instead of discovering it.
    pub fn with_txt(mut self, txt: RobotsTxt) -> Self {
        self.txt = Some(txt);
        self
    }

    /// Read robots.txt from a file or URL. Failed reads allow crawling.
    pub fn with_txt_from(self, source: &str) -> Self {
        self.with_txt(RobotsTxt::read_from(source))
    }

    /// Also accept local file paths as page sources. Off by default:
    /// with it off, a path such as `/etc/passwd` is refused instead of
    /// being read and meta-checked.
    pub fn allow_local_files(mut self, allow: bool) -> Self {
        self.allow_local_files = allow;
        self
    }

    /// Set the HTTP timeout for page and robots.txt requests
    /// (default 60 seconds).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn check_source(&self, url: &str) -> Result<(), Error> {
        if self.allow_local_files {
            Ok(())
        } else {
            crate::require_http_url(url)
        }
    }

    fn fetch_page(&self, url: &str) -> Result<(RobotsMeta, RobotsHeaders), Error> {
        self.check_source(url)?;
        let (html, headers) = if self.allow_local_files {
            crate::read_source_with_timeout(url, self.http_user_agent(), self.timeout)?
        } else {
            crate::read_public_url_source(url, self.http_user_agent(), self.timeout)?
        };
        Ok((RobotsMeta::parse(&html), RobotsHeaders::parse(headers)))
    }

    /// Whether robots.txt, the page's robots meta tag, and
    /// `X-Robots-Tag` headers permit indexing for the configured agent
    /// (agent-specific tags and headers included).
    ///
    /// # Errors
    /// Returns an error for invalid discovery URLs, non-HTTP(S) page
    /// sources (unless local files were allowed), an invalid configured
    /// user agent, or unreadable pages. An unreadable robots.txt is
    /// treated as empty. A denied robots.txt short-circuits the page
    /// request.
    pub fn may_index(&self, url: &str) -> Result<bool, Error> {
        self.may_index_for(url, self.user_agent.as_deref().unwrap_or("*"))
    }

    /// Check indexing for one agent: robots.txt group selection,
    /// agent-specific meta tag, and agent-specific headers all use
    /// `user_agent`. The page HTTP User-Agent stays the configured one.
    ///
    /// # Errors
    /// Returns the same source/URL errors as [`Robots::may_index`].
    pub fn may_index_for(&self, url: &str, user_agent: &str) -> Result<bool, Error> {
        self.check_source(url)?;
        let discovered;
        let txt = if let Some(txt) = &self.txt {
            txt
        } else if self.allow_local_files && !crate::is_http_url(url) {
            // A local page has no origin to discover /robots.txt on:
            // the meta tag and headers still decide.
            discovered = RobotsTxt::parse("");
            &discovered
        } else {
            let mut robots_url = url::Url::parse(url)?;
            if !matches!(robots_url.scheme(), "http" | "https") {
                return Err(Error::UnsupportedScheme(url.to_string()));
            }
            robots_url.set_path("/robots.txt");
            robots_url.set_query(None);
            robots_url.set_fragment(None);
            // robots.txt discovery uses the origin, not page credentials.
            let _ = robots_url.set_username("");
            let _ = robots_url.set_password(None);
            discovered = if self.allow_local_files {
                RobotsTxt::read_from(robots_url.as_str())
            } else {
                RobotsTxt::try_read_from_url(robots_url.as_str())
                    .unwrap_or_else(|_| RobotsTxt::parse(""))
            };
            &discovered
        };

        if !txt.allows_for(url, user_agent) {
            return Ok(false);
        }

        let (meta, headers) = self.fetch_page(url)?;
        Ok(meta.may_index_for(user_agent) && headers.may_index_for(user_agent))
    }

    /// Whether the page's robots meta tag and headers permit following
    /// links for the configured agent. robots.txt is not consulted.
    ///
    /// # Errors
    /// Returns an error if the page cannot be read or is not HTTP(S).
    pub fn may_follow_on(&self, url: &str) -> Result<bool, Error> {
        self.may_follow_on_for(url, self.user_agent.as_deref().unwrap_or("*"))
    }

    /// [`Robots::may_follow_on`] for one agent, including agent-specific
    /// meta tags and headers.
    ///
    /// # Errors
    /// Returns an error if the page cannot be read or is not HTTP(S).
    pub fn may_follow_on_for(&self, url: &str, user_agent: &str) -> Result<bool, Error> {
        let (meta, headers) = self.fetch_page(url)?;
        Ok(meta.may_follow_for(user_agent) && headers.may_follow_for(user_agent))
    }

    fn http_user_agent(&self) -> &str {
        self.user_agent.as_deref().unwrap_or("rupirate-robots-txt")
    }
}
