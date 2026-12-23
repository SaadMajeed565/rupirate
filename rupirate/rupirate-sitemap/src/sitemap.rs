use std::collections::HashSet;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use crate::config::SitemapConfig;
use crate::tags::{is_safe_xml_name, is_valid_xml_char, Alternate, Image, News, Video};

/// Errors sitemap building/crawling can return.
#[derive(Debug, thiserror::Error)]
pub enum SitemapError {
    #[error("invalid video for {loc}: {message}")]
    InvalidVideo { loc: String, message: String },
    #[error("invalid option name {0:?}: option names must be valid XML element names")]
    InvalidOptionName(String),
    #[error("invalid XML in {field}: {message}")]
    InvalidXml { field: String, message: String },
    #[error("path conflict: {0}")]
    PathConflict(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// How often a URL is likely to change (`<changefreq>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changefreq {
    Always,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
    Never,
}

impl Changefreq {
    /// Parse `daily`, `weekly`, … (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "always" => Self::Always,
            "hourly" => Self::Hourly,
            "daily" => Self::Daily,
            "weekly" => Self::Weekly,
            "monthly" => Self::Monthly,
            "yearly" => Self::Yearly,
            "never" => Self::Never,
            _ => return None,
        })
    }
}

impl fmt::Display for Changefreq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Always => "always",
            Self::Hourly => "hourly",
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
            Self::Never => "never",
        })
    }
}

/// One URL in a sitemap (`<url>`).
#[derive(Clone, Debug)]
pub struct Url {
    /// Absolute URL.
    pub loc: String,
    /// Last modification date (`YYYY-MM-DD` or W3C datetime).
    pub lastmod: Option<String>,
    /// How often the page changes.
    pub changefreq: Option<Changefreq>,
    /// Priority relative to other URLs (0.0–1.0).
    pub priority: Option<f32>,
    /// Alternate language versions (`<xhtml:link>`).
    pub alternates: Vec<Alternate>,
    /// Google image metadata.
    pub images: Vec<Image>,
    /// Google video metadata.
    pub videos: Vec<Video>,
    /// Google News metadata.
    pub news: Vec<News>,
    /// Free-form extension tags, rendered as `<{name}>{value}</{name}>`.
    /// Names must be valid XML element names; anything else fails
    /// rendering. An escape hatch for extensions the package does not model.
    pub custom_tags: Vec<(String, String)>,
}

impl Url {
    /// A URL with no optional fields set.
    pub fn new(loc: impl Into<String>) -> Self {
        Self {
            loc: loc.into(),
            lastmod: None,
            changefreq: None,
            priority: None,
            alternates: Vec::new(),
            images: Vec::new(),
            videos: Vec::new(),
            news: Vec::new(),
            custom_tags: Vec::new(),
        }
    }

    /// Last modification date (`YYYY-MM-DD` or W3C datetime).
    pub fn lastmod(mut self, date: impl Into<String>) -> Self {
        self.lastmod = Some(date.into());
        self
    }

    /// How often the page changes.
    pub fn changefreq(mut self, changefreq: Changefreq) -> Self {
        self.changefreq = Some(changefreq);
        self
    }

    /// Priority relative to other URLs; clamped to 0.0–1.0.
    pub fn priority(mut self, priority: f32) -> Self {
        // clamp() does not sanitize NaN; a non-finite priority is
        // omitted rather than rendered as `NaN`/`inf`.
        self.priority = priority.is_finite().then(|| priority.clamp(0.0, 1.0));
        self
    }

    /// Add an alternate language version of this page.
    pub fn add_alternate(mut self, url: impl Into<String>, locale: impl Into<String>) -> Self {
        self.alternates.push(Alternate::new(url, locale));
        self
    }

    /// Add Google image metadata for this page.
    pub fn add_image(mut self, image: Image) -> Self {
        self.images.push(image);
        self
    }

    /// Add Google video metadata for this page. Rendering fails when
    /// the video has neither a content location nor a player location.
    pub fn add_video(mut self, video: Video) -> Self {
        self.videos.push(video);
        self
    }

    /// Add Google News metadata for this page.
    pub fn add_news(mut self, news: News) -> Self {
        self.news.push(news);
        self
    }

    /// Add a free-form extension tag, rendered as
    /// `<{name}>{value}</{name}>`. The name must be a valid XML
    /// element name or rendering fails.
    pub fn add_custom_tag(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.custom_tags.push((name.into(), value.into()));
        self
    }

    /// The path part of the URL (`/blog/post` for
    /// `https://example.com/blog/post?x=1`), without query or fragment.
    pub fn path(&self) -> String {
        url_path(&self.loc)
    }

    /// The path segments (`["blog", "post"]` for `/blog/post`).
    pub fn segments(&self) -> Vec<String> {
        self.path()
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// The `index`-th path segment (1-based), or `None` when the URL
    /// has fewer segments. `segment(1)` is the first segment.
    pub fn segment(&self, index: usize) -> Option<String> {
        if index == 0 {
            return None;
        }
        self.segments().into_iter().nth(index - 1)
    }
}

/// The path part of a URL: scheme and host stripped, query and fragment
/// stripped.
fn url_path(url: &str) -> String {
    let after_scheme = match url.find("://") {
        Some(pos) => &url[pos + 3..],
        None => url,
    };
    let after_host = match after_scheme.find('/') {
        Some(pos) => &after_scheme[pos..],
        None => "",
    };
    let end = after_host.find(['?', '#']).unwrap_or(after_host.len());
    after_host[..end].to_string()
}

/// What a [`Sitemapable`] model turns into: one URL, one location
/// string, or several of either.
pub enum SitemapTag {
    /// A fully built URL tag.
    Url(Url),
    /// A location string, resolved against the sitemap's base URL.
    Loc(String),
    /// Several tags at once.
    Many(Vec<SitemapTag>),
}

// Manual Clone/Debug/Drop: derived impls recurse on `Many`
// nesting, so a deeply nested tag (100k levels) overflowed the
// stack on clone, debug-print, or drop.
impl Clone for SitemapTag {
    fn clone(&self) -> Self {
        enum Work<'a> {
            Visit(&'a SitemapTag),
            Build(usize),
        }
        let mut stack = vec![Work::Visit(self)];
        let mut results: Vec<SitemapTag> = Vec::new();
        while let Some(work) = stack.pop() {
            match work {
                Work::Visit(SitemapTag::Url(url)) => results.push(SitemapTag::Url(url.clone())),
                Work::Visit(SitemapTag::Loc(loc)) => results.push(SitemapTag::Loc(loc.clone())),
                Work::Visit(SitemapTag::Many(tags)) => {
                    stack.push(Work::Build(tags.len()));
                    for tag in tags.iter().rev() {
                        stack.push(Work::Visit(tag));
                    }
                }
                Work::Build(count) => {
                    let children = results.split_off(results.len() - count);
                    results.push(SitemapTag::Many(children));
                }
            }
        }
        results.pop().unwrap_or(SitemapTag::Many(Vec::new()))
    }
}

impl std::fmt::Debug for SitemapTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn write_tag(
            tag: &SitemapTag,
            depth: usize,
            f: &mut std::fmt::Formatter<'_>,
        ) -> std::fmt::Result {
            match tag {
                SitemapTag::Url(url) => write!(f, "Url({url:?})"),
                SitemapTag::Loc(loc) => write!(f, "Loc({loc:?})"),
                SitemapTag::Many(tags) => {
                    if depth >= 16 {
                        return write!(f, "Many([.. {} nested ..])", tags.len());
                    }
                    write!(f, "Many([")?;
                    for (i, child) in tags.iter().take(32).enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write_tag(child, depth + 1, f)?;
                    }
                    if tags.len() > 32 {
                        write!(f, ", .. {} more", tags.len() - 32)?;
                    }
                    write!(f, "])")
                }
            }
        }
        write_tag(self, 0, f)
    }
}

impl Drop for SitemapTag {
    fn drop(&mut self) {
        if let SitemapTag::Many(tags) = self {
            // Dismantle iteratively: children are moved onto a
            // work stack and emptied level by level, so dropping
            // never recurses into nested `Many` values.
            let mut stack: Vec<SitemapTag> = std::mem::take(tags);
            while let Some(mut tag) = stack.pop() {
                if let SitemapTag::Many(inner) = &mut tag {
                    stack.append(inner);
                }
            }
        }
    }
}

/// A model that can add itself to a sitemap.
pub trait Sitemapable {
    /// The tag (or tags) this model contributes to a sitemap.
    fn to_sitemap_tag(&self) -> SitemapTag;
}

/// Severity of a [`ValidationIssue`] found by [`Sitemap::validate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueSeverity {
    /// The sitemap breaks the protocol or cannot be rendered.
    Error,
    /// The sitemap renders but may be rejected or ignored.
    Warning,
}

/// One problem found by [`Sitemap::validate`] or
/// [`SitemapIndex::validate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationIssue {
    /// Whether the problem breaks the sitemap or only risks rejection.
    pub severity: IssueSeverity,
    /// What is wrong, naming the URL or field involved.
    pub message: String,
}

impl ValidationIssue {
    fn error(message: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Error,
            message: message.into(),
        }
    }

    fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Warning,
            message: message.into(),
        }
    }
}

/// The sitemaps.org limits: at most 50,000 URLs and 50 MB uncompressed
/// per sitemap file.
pub const MAX_URLS_PER_SITEMAP: usize = 50_000;
pub const MAX_SITEMAP_BYTES: usize = 50_000_000;

/// A sitemap (`<urlset>`): a list of URLs for one site.
///
/// Cloneable and cheap to share: clones point at the same URL list.
/// The list is shared, but the settings (stylesheet, tag limit,
/// defaults) belong to each clone.
/// The shared URL list plus a loc index, so duplicate checks are
/// O(1) instead of a full scan per add (50k URLs was ~1.25B
/// comparisons).
#[derive(Debug, Default)]
struct UrlList {
    urls: Vec<Url>,
    locs: HashSet<String>,
}

#[derive(Clone, Debug)]
pub struct Sitemap {
    base_url: String,
    urls: Arc<RwLock<UrlList>>,
    default_changefreq: Option<Changefreq>,
    default_priority: Option<f32>,
    path: String,
    crawl_max_pages: usize,
    stylesheet: Option<String>,
    max_tags_per_sitemap: usize,
}

impl Sitemap {
    /// A sitemap for `base_url` (trailing `/` stripped).
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            urls: Arc::new(RwLock::new(UrlList::default())),
            default_changefreq: None,
            default_priority: None,
            path: "public/sitemap.xml".to_string(),
            crawl_max_pages: 200,
            stylesheet: None,
            max_tags_per_sitemap: 0,
        }
    }

    /// Build from the package config section.
    pub fn from_config(config: &SitemapConfig) -> Self {
        Self {
            base_url: config.base_url.trim_end_matches('/').to_string(),
            urls: Arc::new(RwLock::new(UrlList::default())),
            default_changefreq: Changefreq::parse(&config.default_changefreq),
            default_priority: config
                .default_priority
                .is_finite()
                .then(|| config.default_priority.clamp(0.0, 1.0)),
            path: config.path.clone(),
            crawl_max_pages: config.crawl_max_pages.max(1),
            stylesheet: config.stylesheet.clone().filter(|s| !s.is_empty()),
            max_tags_per_sitemap: config.max_tags_per_sitemap.min(MAX_URLS_PER_SITEMAP),
        }
    }

    /// The base URL this sitemap is built for.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Default output path for `save` / `sitemap:generate`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Maximum pages the crawler visits.
    pub fn crawl_max_pages(&self) -> usize {
        self.crawl_max_pages
    }

    /// XSL stylesheet URL, if one is set.
    pub fn stylesheet(&self) -> Option<&str> {
        self.stylesheet.as_deref()
    }

    /// Default changefreq applied to URLs added without one.
    pub fn default_changefreq(mut self, changefreq: Changefreq) -> Self {
        self.default_changefreq = Some(changefreq);
        self
    }

    /// Default priority applied to URLs added without one.
    pub fn default_priority(mut self, priority: f32) -> Self {
        self.default_priority = priority.is_finite().then(|| priority.clamp(0.0, 1.0));
        self
    }

    /// XSL stylesheet for human-readable sitemaps in browsers. The
    /// stylesheet is propagated to chunk sitemaps and the generated
    /// index when the sitemap is split.
    pub fn set_stylesheet(mut self, url: impl Into<String>) -> Self {
        self.stylesheet = Some(url.into());
        self
    }

    /// Split the sitemap into several files when it holds more than
    /// `maximum` URLs (`0` disables splitting). Chunk files are named
    /// `sitemap_0.xml`, `sitemap_1.xml`, …, and the requested path
    /// receives a sitemap index listing them.
    pub fn max_tags_per_sitemap(mut self, maximum: usize) -> Self {
        self.max_tags_per_sitemap = maximum.min(MAX_URLS_PER_SITEMAP);
        self
    }

    /// Add a URL. Returns `self` for chaining; duplicates (same `loc`)
    /// are ignored. This is a builder-style `add`, not `std::ops::Add`:
    /// callers use `sitemap.add(url)` without importing the trait, so
    /// implementing the trait instead would break them.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, url: Url) -> Self {
        self.add_mut(url);
        self
    }

    /// Add a URL without chaining. Takes `&self`: the sitemap is a
    /// shared service, so the URL list is behind a lock.
    pub fn add_mut(&self, url: Url) {
        let mut url = url;
        if url.changefreq.is_none() {
            url.changefreq = self.default_changefreq;
        }
        if url.priority.is_none() {
            url.priority = self.default_priority;
        }
        let mut list = self.urls.write().unwrap_or_else(|e| e.into_inner());
        if list.locs.insert(url.loc.clone()) {
            list.urls.push(url);
        }
    }

    /// Add a path relative to the base URL, e.g. `add_url("/about")`.
    pub fn add_url(self, path: impl AsRef<str>) -> Self {
        self.add_url_mut(path);
        self
    }

    /// Add a path relative to the base URL, without chaining.
    pub fn add_url_mut(&self, path: impl AsRef<str>) {
        let path = path.as_ref();
        let loc = if is_http_url(path) {
            path.to_string()
        } else {
            format!("{}{}", self.base_url, ensure_leading_slash(path))
        };
        self.add_mut(Url::new(loc));
    }

    /// Add many URLs at once.
    pub fn add_all(self, urls: impl IntoIterator<Item = Url>) -> Self {
        for url in urls {
            self.add_mut(url);
        }
        self
    }

    /// Add a [`Sitemapable`] model (or anything implementing the trait)
    /// to the sitemap.
    pub fn add_sitemapable(&self, item: &dyn Sitemapable) {
        self.add_sitemap_tag(item.to_sitemap_tag());
    }

    /// Add several [`Sitemapable`] models at once.
    pub fn add_sitemapables<'a>(&self, items: impl IntoIterator<Item = &'a dyn Sitemapable>) {
        for item in items {
            self.add_sitemapable(item);
        }
    }

    fn add_sitemap_tag(&self, tag: SitemapTag) {
        // Iterative with a depth cap: a model returning deeply
        // nested Many tags must not overflow the stack (recursion
        // here aborted the process at ~100k depth). Tags past the
        // cap are dropped; dropping the nested values level by
        // level as they are popped avoids recursive drop too.
        const MAX_TAG_DEPTH: usize = 64;
        let mut stack: Vec<(SitemapTag, usize)> = vec![(tag, 0)];
        while let Some((mut tag, depth)) = stack.pop() {
            // SitemapTag implements Drop (iterative dismantle),
            // so fields are taken by reference / mem::take.
            let mut replaced = std::mem::replace(&mut tag, SitemapTag::Loc(String::new()));
            match &mut replaced {
                SitemapTag::Url(url) => self.add_mut(url.clone()),
                SitemapTag::Loc(loc) => self.add_url_mut(loc),
                SitemapTag::Many(tags) => {
                    let tags = std::mem::take(tags);
                    if depth < MAX_TAG_DEPTH {
                        for tag in tags.into_iter().rev() {
                            stack.push((tag, depth + 1));
                        }
                    } else {
                        // Past the cap: Drop dismantles iteratively.
                        drop(tags);
                    }
                }
            }
        }
    }

    /// All URLs, in insertion order.
    pub fn urls(&self) -> Vec<Url> {
        self.urls
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .urls
            .clone()
    }

    /// Number of URLs.
    pub fn len(&self) -> usize {
        self.urls
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .urls
            .len()
    }

    /// `true` when the sitemap holds no URLs.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The URL tag for `loc`, if this sitemap holds it.
    pub fn get_url(&self, loc: &str) -> Option<Url> {
        self.urls().into_iter().find(|u| u.loc == loc)
    }

    /// `true` when this sitemap holds a URL tag for `loc`.
    pub fn has_url(&self, loc: &str) -> bool {
        self.get_url(loc).is_some()
    }

    /// Sort the URLs alphabetically by `loc` (case-sensitive, so
    /// uppercase sorts before lowercase).
    /// Returns `self` for chaining.
    pub fn sort(self) -> Self {
        self.sort_mut();
        self
    }

    /// Sort the URLs alphabetically by `loc`, in place. Use this on
    /// the shared service sitemap.
    pub fn sort_mut(&self) {
        let mut list = self.urls.write().unwrap_or_else(|e| e.into_inner());
        list.urls.sort_by(|a, b| a.loc.cmp(&b.loc));
    }

    /// Render the sitemap as XML. Fails when a URL cannot be rendered
    /// (an empty `loc`, a video without content or player location,
    /// an invalid option or custom-tag name). Characters illegal in
    /// XML 1.0 are dropped from text; see [`Self::validate`] to find
    /// them.
    pub fn to_xml(&self) -> Result<String, SitemapError> {
        render_urlset(&self.urls(), self.stylesheet.as_deref())
    }

    /// The sitemap as gzip-compressed XML bytes, for a `.xml.gz` file.
    pub fn to_gzip(&self) -> Result<Vec<u8>, SitemapError> {
        gzip_bytes(&self.to_xml()?)
    }

    /// Check the sitemap against the sitemaps.org protocol and
    /// Google's extensions. Returns every problem found; an empty
    /// list means the sitemap is valid. Errors break the sitemap,
    /// warnings risk rejection (over 50,000 URLs, over 50 MB, `loc`
    /// over 2048 characters).
    pub fn validate(&self) -> Vec<ValidationIssue> {
        let urls = self.urls();
        let mut issues = Vec::new();
        if urls.len() > MAX_URLS_PER_SITEMAP {
            issues.push(ValidationIssue::error(format!(
                "{} URLs exceeds the sitemaps.org limit of {} per file; set max_tags_per_sitemap so save() splits it",
                urls.len(),
                MAX_URLS_PER_SITEMAP
            )));
        }
        match self.to_xml() {
            Ok(xml) => {
                if xml.len() > MAX_SITEMAP_BYTES {
                    issues.push(ValidationIssue::error(format!(
                        "uncompressed size {} bytes exceeds the 50 MB limit",
                        xml.len()
                    )));
                }
            }
            Err(e) => issues.push(ValidationIssue::error(e.to_string())),
        }
        for url in &urls {
            validate_url(url, &mut issues);
        }
        issues
    }

    /// `true` when [`Self::validate`] finds no errors. Warnings do not
    /// fail validation.
    pub fn is_valid(&self) -> bool {
        self.validate()
            .iter()
            .all(|i| i.severity != IssueSeverity::Error)
    }

    /// Render and write the sitemap to `path` (defaults to the configured
    /// path). When `max_tags_per_sitemap` is set and the sitemap holds
    /// more URLs, chunk files `sitemap_0.xml`, `sitemap_1.xml`, … are
    /// written and the requested path receives a sitemap index listing
    /// them. A path ending in `.gz` is written gzip-compressed.
    /// Returns the path written (the index path when split).
    pub fn save(&self, path: Option<&str>) -> Result<PathBuf, SitemapError> {
        let path = path
            .map(str::to_string)
            .unwrap_or_else(|| self.path.clone());
        if self.should_split() {
            self.save_split(&path)?;
        } else {
            write_text_or_gzip(Path::new(&path), &self.to_xml()?)?;
        }
        Ok(PathBuf::from(path))
    }

    /// Write the sitemap to a named filesystem disk (see
    /// `laravel::storage`), e.g. `write_to_disk("public",
    /// "sitemap.xml")`. Splitting and gzip (`.gz` suffix) behave like
    /// [`Self::save`]. Visibility comes from the disk's own
    /// configuration.
    pub async fn write_to_disk(&self, disk: &str, path: &str) -> Result<PathBuf, SitemapError> {
        let disk =
            laravel::storage::disk(disk).map_err(|e| SitemapError::Storage(e.to_string()))?;
        let path = path.trim_start_matches('/');
        if self.should_split() {
            let urls = self.urls();
            for (i, chunk) in urls.chunks(self.max_tags_per_sitemap).enumerate() {
                let chunk_path = chunk_path(path, i);
                let xml = render_urlset(chunk, self.stylesheet.as_deref())?;
                put_to_disk(&disk, &chunk_path, &xml).await?;
            }
            let index = self.split_index(path);
            put_to_disk(&disk, path, &index.to_xml()?).await?;
        } else {
            put_to_disk(&disk, path, &self.to_xml()?).await?;
        }
        Ok(PathBuf::from(path))
    }

    /// Write the URLs into several files, one per group. `determine_path`
    /// receives each URL and returns the file it belongs in; `None` or
    /// an empty path excludes the URL. Groups over
    /// `max_tags_per_sitemap` split into numbered files. When
    /// `index_path` is given, a sitemap index listing every written
    /// file is written there. Group files and the index must share one
    /// directory, and no two destinations may collide; violations fail
    /// before anything is written.
    pub fn write_grouped_to_file(
        &self,
        determine_path: impl Fn(&Url) -> Option<String>,
        index_path: Option<&str>,
    ) -> Result<GroupedReport, SitemapError> {
        let mut groups: Vec<(String, Vec<Url>)> = Vec::new();
        for url in self.urls() {
            let Some(path) = determine_path(&url) else {
                continue;
            };
            if path.is_empty() {
                continue;
            }
            match groups.iter_mut().find(|(p, _)| *p == path) {
                Some((_, urls)) => urls.push(url),
                None => groups.push((path, vec![url])),
            }
        }
        let mut plan: Vec<(PathBuf, Vec<Url>)> = Vec::new();
        for (path, urls) in &groups {
            if self.max_tags_per_sitemap > 0 && urls.len() > self.max_tags_per_sitemap {
                for (i, chunk) in urls.chunks(self.max_tags_per_sitemap).enumerate() {
                    plan.push((PathBuf::from(chunk_path(path, i)), chunk.to_vec()));
                }
            } else {
                plan.push((PathBuf::from(path), urls.clone()));
            }
        }
        let mut seen: HashSet<&Path> = HashSet::new();
        for (dest, _) in &plan {
            if !seen.insert(dest.as_path()) {
                return Err(SitemapError::PathConflict(format!(
                    "two groups write to {}",
                    dest.display()
                )));
            }
        }
        let index_path = index_path.map(PathBuf::from);
        if let Some(index) = &index_path {
            if plan.iter().any(|(dest, _)| dest == index) {
                return Err(SitemapError::PathConflict(format!(
                    "a group file collides with the index path {}",
                    index.display()
                )));
            }
            let index_parent = index.parent();
            for (dest, _) in &plan {
                if dest.parent() != index_parent {
                    return Err(SitemapError::PathConflict(
                        "group files and the sitemap index must share one directory".to_string(),
                    ));
                }
            }
        }
        let mut files = Vec::new();
        for (dest, urls) in &plan {
            let xml = render_urlset(urls, self.stylesheet.as_deref())?;
            write_text_or_gzip(dest, &xml)?;
            files.push(dest.clone());
        }
        let index = match index_path {
            Some(index_path) => {
                let mut index_doc = SitemapIndex::new();
                if let Some(stylesheet) = &self.stylesheet {
                    index_doc = index_doc.set_stylesheet(stylesheet.clone());
                }
                for dest in &files {
                    let name = dest
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    index_doc = index_doc.add(format!("{}/{}", self.base_url, name), None);
                }
                write_text_or_gzip(&index_path, &index_doc.to_xml()?)?;
                Some(index_path)
            }
            None => None,
        };
        Ok(GroupedReport { index, files })
    }

    fn should_split(&self) -> bool {
        self.max_tags_per_sitemap > 0 && self.len() > self.max_tags_per_sitemap
    }

    fn save_split(&self, path: &str) -> Result<Vec<PathBuf>, SitemapError> {
        let urls = self.urls();
        let mut written = Vec::new();
        for (i, chunk) in urls.chunks(self.max_tags_per_sitemap).enumerate() {
            let chunk_path = chunk_path(path, i);
            let xml = render_urlset(chunk, self.stylesheet.as_deref())?;
            write_text_or_gzip(Path::new(&chunk_path), &xml)?;
            written.push(PathBuf::from(chunk_path));
        }
        let index = self.split_index(path);
        write_text_or_gzip(Path::new(path), &index.to_xml()?)?;
        written.push(PathBuf::from(path));
        Ok(written)
    }

    /// The sitemap index listing this sitemap's chunk files for
    /// `path`. Chunk locs are absolute (`{base_url}/{chunk file}`).
    fn split_index(&self, path: &str) -> SitemapIndex {
        let mut index = SitemapIndex::new();
        if let Some(stylesheet) = &self.stylesheet {
            index = index.set_stylesheet(stylesheet.clone());
        }
        let count = self.urls().len().div_ceil(self.max_tags_per_sitemap);
        for i in 0..count {
            let name = Path::new(&chunk_path(path, i))
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            index = index.add(format!("{}/{}", self.base_url, name), None);
        }
        index
    }
}

/// What [`Sitemap::write_grouped_to_file`] wrote.
#[derive(Clone, Debug)]
pub struct GroupedReport {
    /// The sitemap index path, when one was requested.
    pub index: Option<PathBuf>,
    /// Every sitemap file written, in group order.
    pub files: Vec<PathBuf>,
}

fn ensure_leading_slash(path: &str) -> String {
    if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    }
}

/// Escape text for embedding in XML. Characters illegal in XML 1.0
/// (control characters other than tab, LF, CR) are dropped, so the
/// output always parses.
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if !is_valid_xml_char(c) {
            continue;
        }
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// The first character in `input` that is illegal in XML 1.0, if any.
fn first_invalid_xml_char(input: &str) -> Option<char> {
    input.chars().find(|c| !is_valid_xml_char(*c))
}

/// A URL that will be published in a sitemap must be absolute
/// HTTP(S) with a valid host and no embedded credentials:
/// `javascript:`/`data:` locs are payloads, and
/// `https://user:pass@host/` hands the password to every reader.
/// Rendering fails closed instead of relying on callers running
/// `validate()` first. The error never echoes the URL.
fn check_publishable_url(field: &str, url: &str) -> Result<(), SitemapError> {
    let invalid = |message: &str| SitemapError::InvalidXml {
        field: field.to_string(),
        message: message.to_string(),
    };
    if !is_http_url(url) {
        return Err(invalid("URL is not an absolute http(s) URL"));
    }
    let authority = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    if authority.contains('@') {
        return Err(invalid("URL must not contain embedded credentials"));
    }
    if authority
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(invalid("URL authority contains whitespace or controls"));
    }
    if crate::crawler::host_of(url).is_none() {
        return Err(invalid("URL has no valid host"));
    }
    Ok(())
}

/// Stylesheet hrefs may be relative (`/sitemap.xsl`) or absolute
/// HTTP(S); anything with another scheme, protocol-relative, or
/// credential-bearing is refused (XSL is active content in a
/// browser).
fn check_stylesheet_url(url: &str) -> Result<(), SitemapError> {
    // Browsers trim leading space/tab and treat backslash as slash,
    // so `/\evil.example/x.xsl`, `\\evil...`, and ` //evil...`
    // are protocol-relative in disguise. Refuse those forms.
    if url.trim() != url
        || url.contains('\\')
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(SitemapError::InvalidXml {
            field: "stylesheet".to_string(),
            message: "stylesheet must be a relative path or absolute http(s) URL".to_string(),
        });
    }
    if is_http_url(url) {
        return check_publishable_url("stylesheet", url);
    }
    let lower = url.to_ascii_lowercase();
    if url.starts_with("//") || lower.contains(':') {
        return Err(SitemapError::InvalidXml {
            field: "stylesheet".to_string(),
            message: "stylesheet must be a relative path or absolute http(s) URL".to_string(),
        });
    }
    Ok(())
}

fn render_urlset(urls: &[Url], stylesheet: Option<&str>) -> Result<String, SitemapError> {
    // Hard protocol caps at render, not only in validate().
    if urls.len() > MAX_URLS_PER_SITEMAP {
        return Err(SitemapError::InvalidXml {
            field: "urlset".to_string(),
            message: format!(
                "{} URLs exceeds the limit of {} per sitemap",
                urls.len(),
                MAX_URLS_PER_SITEMAP
            ),
        });
    }
    let use_xhtml = urls.iter().any(|u| !u.alternates.is_empty());
    let use_image = urls.iter().any(|u| !u.images.is_empty());
    let use_video = urls.iter().any(|u| !u.videos.is_empty());
    let use_news = urls.iter().any(|u| !u.news.is_empty());
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    if let Some(stylesheet) = stylesheet {
        check_stylesheet_url(stylesheet)?;
        out.push_str(&format!(
            "<?xml-stylesheet type=\"text/xsl\" href=\"{}\"?>\n",
            escape_xml(stylesheet)
        ));
    }
    out.push_str("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"");
    if use_xhtml {
        out.push_str(" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\"");
    }
    if use_image {
        out.push_str(" xmlns:image=\"http://www.google.com/schemas/sitemap-image/1.1\"");
    }
    if use_video {
        out.push_str(" xmlns:video=\"http://www.google.com/schemas/sitemap-video/1.1\"");
    }
    if use_news {
        out.push_str(" xmlns:news=\"http://www.google.com/schemas/sitemap-news/0.9\"");
    }
    out.push_str(">\n");
    for url in urls {
        out.push_str(&render_url(url)?);
        if out.len() > MAX_SITEMAP_BYTES {
            return Err(SitemapError::InvalidXml {
                field: "urlset".to_string(),
                message: format!("rendered sitemap exceeds {MAX_SITEMAP_BYTES} bytes"),
            });
        }
    }
    out.push_str("</urlset>\n");
    Ok(out)
}

fn render_url(url: &Url) -> Result<String, SitemapError> {
    check_publishable_url("loc", &url.loc)?;
    for alternate in &url.alternates {
        if !alternate.url.is_empty() {
            check_publishable_url("alternate", &alternate.url)?;
        }
    }
    for image in &url.images {
        if !image.loc.is_empty() {
            check_publishable_url("image loc", &image.loc)?;
        }
        if let Some(license) = &image.license {
            if !license.is_empty() {
                check_publishable_url("image license", license)?;
            }
        }
    }
    for video in &url.videos {
        if !video.thumbnail_loc.is_empty() {
            check_publishable_url("video thumbnail_loc", &video.thumbnail_loc)?;
        }
        if let Some(content_loc) = &video.content_loc {
            check_publishable_url("video content_loc", content_loc)?;
        }
        if let Some(player_loc) = &video.player_loc {
            check_publishable_url("video player_loc", player_loc)?;
        }
    }
    if url.loc.is_empty() {
        return Err(SitemapError::InvalidXml {
            field: "loc".to_string(),
            message: "loc must not be empty".to_string(),
        });
    }
    let mut out = String::new();
    out.push_str("  <url>\n");
    out.push_str(&format!("    <loc>{}</loc>\n", escape_xml(&url.loc)));
    for alternate in &url.alternates {
        out.push_str(&format!(
            "    <xhtml:link rel=\"alternate\" hreflang=\"{}\" href=\"{}\" />\n",
            escape_xml(&alternate.locale),
            escape_xml(&alternate.url)
        ));
    }
    if let Some(lastmod) = &url.lastmod {
        out.push_str(&format!("    <lastmod>{}</lastmod>\n", escape_xml(lastmod)));
    }
    if let Some(changefreq) = &url.changefreq {
        out.push_str(&format!("    <changefreq>{changefreq}</changefreq>\n"));
    }
    if let Some(priority) = url.priority.filter(|p| p.is_finite()) {
        let priority = priority.clamp(0.0, 1.0);
        out.push_str(&format!("    <priority>{priority:.1}</priority>\n"));
    }
    for image in &url.images {
        out.push_str(&render_image(image));
    }
    for video in &url.videos {
        out.push_str(&render_video(video, &url.loc)?);
    }
    for news in &url.news {
        out.push_str(&render_news(news)?);
    }
    for (name, value) in &url.custom_tags {
        if !is_safe_xml_name(name) {
            return Err(SitemapError::InvalidOptionName(name.clone()));
        }
        out.push_str(&format!("    <{name}>{}</{name}>\n", escape_xml(value)));
    }
    out.push_str("  </url>\n");
    Ok(out)
}

fn render_image(image: &Image) -> String {
    let mut out = String::new();
    out.push_str("    <image:image>\n");
    if !image.loc.is_empty() {
        out.push_str(&format!(
            "      <image:loc>{}</image:loc>\n",
            escape_xml(&image.loc)
        ));
    }
    if let Some(caption) = &image.caption {
        if !caption.is_empty() {
            out.push_str(&format!(
                "      <image:caption>{}</image:caption>\n",
                escape_xml(caption)
            ));
        }
    }
    if let Some(geo_location) = &image.geo_location {
        if !geo_location.is_empty() {
            out.push_str(&format!(
                "      <image:geo_location>{}</image:geo_location>\n",
                escape_xml(geo_location)
            ));
        }
    }
    if let Some(title) = &image.title {
        if !title.is_empty() {
            out.push_str(&format!(
                "      <image:title>{}</image:title>\n",
                escape_xml(title)
            ));
        }
    }
    if let Some(license) = &image.license {
        if !license.is_empty() {
            out.push_str(&format!(
                "      <image:license>{}</image:license>\n",
                escape_xml(license)
            ));
        }
    }
    out.push_str("    </image:image>\n");
    out
}

fn render_video(video: &Video, loc: &str) -> Result<String, SitemapError> {
    if video.content_loc.is_none() && video.player_loc.is_none() {
        return Err(SitemapError::InvalidVideo {
            loc: loc.to_string(),
            message: "a video needs either a content location or a player location".to_string(),
        });
    }
    for (name, _) in video
        .options
        .iter()
        .chain(video.allow.iter())
        .chain(video.deny.iter())
    {
        if !is_safe_xml_name(name) {
            return Err(SitemapError::InvalidOptionName(name.clone()));
        }
    }
    let mut out = String::new();
    out.push_str("    <video:video>\n");
    out.push_str(&format!(
        "      <video:thumbnail_loc>{}</video:thumbnail_loc>\n",
        escape_xml(&video.thumbnail_loc)
    ));
    out.push_str(&format!(
        "      <video:title>{}</video:title>\n",
        escape_xml(&video.title)
    ));
    out.push_str(&format!(
        "      <video:description>{}</video:description>\n",
        escape_xml(&video.description)
    ));
    if let Some(content_loc) = &video.content_loc {
        out.push_str(&format!(
            "      <video:content_loc>{}</video:content_loc>\n",
            escape_xml(content_loc)
        ));
    }
    if let Some(player_loc) = &video.player_loc {
        out.push_str(&format!(
            "      <video:player_loc>{}</video:player_loc>\n",
            escape_xml(player_loc)
        ));
    }
    for (name, value) in &video.options {
        out.push_str(&format!(
            "      <video:{name}>{}</video:{name}>\n",
            escape_xml(value)
        ));
    }
    for (name, value) in &video.allow {
        out.push_str(&format!(
            "      <video:{name} relationship=\"allow\">{}</video:{name}>\n",
            escape_xml(value)
        ));
    }
    for (name, value) in &video.deny {
        out.push_str(&format!(
            "      <video:{name} relationship=\"deny\">{}</video:{name}>\n",
            escape_xml(value)
        ));
    }
    for tag in &video.tags {
        out.push_str(&format!(
            "      <video:tag>{}</video:tag>\n",
            escape_xml(tag)
        ));
    }
    out.push_str("    </video:video>\n");
    Ok(out)
}

fn render_news(news: &News) -> Result<String, SitemapError> {
    for (name, _) in &news.options {
        if !is_safe_xml_name(name) {
            return Err(SitemapError::InvalidOptionName(name.clone()));
        }
    }
    let mut out = String::new();
    out.push_str("    <news:news>\n");
    out.push_str("      <news:publication>\n");
    out.push_str(&format!(
        "        <news:name>{}</news:name>\n",
        escape_xml(&news.name)
    ));
    out.push_str(&format!(
        "        <news:language>{}</news:language>\n",
        escape_xml(&news.language)
    ));
    out.push_str("      </news:publication>\n");
    out.push_str(&format!(
        "      <news:title>{}</news:title>\n",
        escape_xml(&news.title)
    ));
    out.push_str(&format!(
        "      <news:publication_date>{}</news:publication_date>\n",
        escape_xml(&news.publication_date)
    ));
    for (name, value) in &news.options {
        out.push_str(&format!(
            "      <news:{name}>{}</news:{name}>\n",
            escape_xml(value)
        ));
    }
    out.push_str("    </news:news>\n");
    Ok(out)
}

/// Is `s` a `YYYY-MM-DD` date or a W3C datetime
/// (`YYYY-MM-DDTHH:MM:SS` with an optional timezone)?
fn is_valid_lastmod(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 10 {
        return false;
    }
    let date_ok = bytes[0..4].iter().all(|b| b.is_ascii_digit())
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(|b| b.is_ascii_digit())
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(|b| b.is_ascii_digit());
    if !date_ok {
        return false;
    }
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return false;
    }
    if bytes.len() == 10 {
        return true;
    }
    if bytes.len() < 19 || bytes[10] != b'T' {
        return false;
    }
    let time_ok = bytes[11..13].iter().all(|b| b.is_ascii_digit())
        && bytes[13] == b':'
        && bytes[14..16].iter().all(|b| b.is_ascii_digit())
        && bytes[16] == b':'
        && bytes[17..19].iter().all(|b| b.is_ascii_digit());
    if !time_ok {
        return false;
    }
    let hour: u32 = s[11..13].parse().unwrap_or(99);
    let minute: u32 = s[14..16].parse().unwrap_or(99);
    let second: u32 = s[17..19].parse().unwrap_or(99);
    hour <= 23 && minute <= 59 && second <= 59
}

/// Whether `url` starts with `http://` or `https://`. Schemes are
/// case-insensitive (RFC 3986), so `HTTP://EXAMPLE.COM/x` counts.
fn is_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Loc for validation messages, credentials stripped.
fn redacted_loc(loc: &str) -> String {
    if let Some((scheme, rest)) = loc.split_once("://") {
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if let Some((_, host)) = rest[..authority_end].rsplit_once('@') {
            return format!("{scheme}://{host}{}", &rest[authority_end..]);
        }
    }
    loc.to_string()
}

fn validate_url(url: &Url, issues: &mut Vec<ValidationIssue>) {
    let loc_owned = redacted_loc(&url.loc);
    let loc = &loc_owned;
    if loc.is_empty() {
        issues.push(ValidationIssue::error("URL with an empty loc"));
        return;
    }
    if !is_http_url(loc) {
        issues.push(ValidationIssue::error(format!(
            "loc {loc:?} is not an absolute http(s) URL"
        )));
    } else if crate::crawler::host_of(loc).is_none() {
        issues.push(ValidationIssue::error(format!(
            "loc {loc:?} has no valid host"
        )));
    }
    if loc.len() > 2048 {
        issues.push(ValidationIssue::warning(format!(
            "loc {loc:?} is over 2048 characters and may be ignored"
        )));
    }
    if let Some(c) = first_invalid_xml_char(loc) {
        issues.push(ValidationIssue::error(format!(
            "loc {loc:?} contains character U+{:04X}, illegal in XML 1.0",
            c as u32
        )));
    }
    if let Some(lastmod) = &url.lastmod {
        if !is_valid_lastmod(lastmod) {
            issues.push(ValidationIssue::error(format!(
                "lastmod {lastmod:?} for {loc:?} is not a YYYY-MM-DD date or W3C datetime"
            )));
        }
        if let Some(c) = first_invalid_xml_char(lastmod) {
            issues.push(ValidationIssue::error(format!(
                "lastmod for {loc:?} contains character U+{:04X}, illegal in XML 1.0",
                c as u32
            )));
        }
    }
    for alternate in &url.alternates {
        if alternate.url.is_empty() || alternate.locale.is_empty() {
            issues.push(ValidationIssue::error(format!(
                "alternate for {loc:?} needs both a URL and a locale"
            )));
        }
    }
    for image in &url.images {
        if image.loc.is_empty() {
            issues.push(ValidationIssue::error(format!(
                "image for {loc:?} has an empty loc"
            )));
        }
    }
    for video in &url.videos {
        if video.content_loc.is_none() && video.player_loc.is_none() {
            issues.push(ValidationIssue::error(format!(
                "video for {loc:?} needs a content location or a player location"
            )));
        }
        if video.thumbnail_loc.is_empty() || video.title.is_empty() || video.description.is_empty()
        {
            issues.push(ValidationIssue::error(format!(
                "video for {loc:?} needs a thumbnail, a title, and a description"
            )));
        }
        for (name, _) in video
            .options
            .iter()
            .chain(video.allow.iter())
            .chain(video.deny.iter())
        {
            if !is_safe_xml_name(name) {
                issues.push(ValidationIssue::error(format!(
                    "video option name {name:?} for {loc:?} is not a valid XML element name"
                )));
            }
        }
    }
    for news in &url.news {
        if news.name.is_empty()
            || news.language.is_empty()
            || news.title.is_empty()
            || news.publication_date.is_empty()
        {
            issues.push(ValidationIssue::error(format!(
                "news entry for {loc:?} needs a publication name, language, title, and publication date"
            )));
        }
        for (name, _) in &news.options {
            if !is_safe_xml_name(name) {
                issues.push(ValidationIssue::error(format!(
                    "news option name {name:?} for {loc:?} is not a valid XML element name"
                )));
            }
        }
    }
    for (name, _) in &url.custom_tags {
        if !is_safe_xml_name(name) {
            issues.push(ValidationIssue::error(format!(
                "custom tag name {name:?} for {loc:?} is not a valid XML element name"
            )));
        }
    }
}

/// The chunk file name for chunk `index` of `path`: a trailing `.xml`
/// (or `.xml.gz`) becomes `_{index}.xml` (or `_{index}.xml.gz`); a
/// path with no `.xml` suffix gets `_{index}` before its extension.
fn chunk_path(path: &str, index: usize) -> String {
    if let Some(stem) = path.strip_suffix(".xml.gz") {
        return format!("{stem}_{index}.xml.gz");
    }
    if let Some(stem) = path.strip_suffix(".xml") {
        return format!("{stem}_{index}.xml");
    }
    let p = Path::new(path);
    match p.file_name().and_then(|n| n.to_str()) {
        Some(name) => match name.rfind('.') {
            Some(pos) if pos > 0 => {
                let parent = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                parent
                    .join(format!("{}_{index}{}", &name[..pos], &name[pos..]))
                    .to_string_lossy()
                    .into_owned()
            }
            _ => format!("{path}_{index}"),
        },
        None => format!("{path}_{index}"),
    }
}

/// Write XML to `path`, gzip-compressing it when the path ends in `.gz`.
fn write_text_or_gzip(path: &Path, xml: &str) -> Result<(), SitemapError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    if path.extension().is_some_and(|e| e == "gz") {
        std::fs::write(path, gzip_bytes(xml)?)?;
    } else {
        std::fs::write(path, xml)?;
    }
    Ok(())
}

fn gzip_bytes(xml: &str) -> Result<Vec<u8>, SitemapError> {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(xml.as_bytes())?;
    Ok(encoder.finish()?)
}

async fn put_to_disk(
    disk: &laravel::storage::Disk,
    path: &str,
    xml: &str,
) -> Result<(), SitemapError> {
    if path.ends_with(".gz") {
        disk.put(path, gzip_bytes(xml)?)
            .await
            .map_err(|e| SitemapError::Storage(e.to_string()))
    } else {
        disk.put(path, xml.to_string())
            .await
            .map_err(|e| SitemapError::Storage(e.to_string()))
    }
}

/// A sitemap index (`<sitemapindex>`): a list of sitemaps, for sites
/// with more than one sitemap file (or more than 50,000 URLs).
///
/// Cloneable and cheap to share: clones point at the same entry list,
/// like [`Sitemap`].
#[derive(Clone, Debug, Default)]
pub struct SitemapIndex {
    inner: Arc<RwLock<IndexInner>>,
}

#[derive(Debug, Default)]
struct IndexInner {
    entries: Vec<(String, Option<String>)>,
    stylesheet: Option<String>,
}

impl SitemapIndex {
    /// An empty index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a sitemap location, with an optional last-mod date. Returns
    /// `self` for chaining.
    pub fn add(self, loc: impl Into<String>, lastmod: Option<String>) -> Self {
        self.add_mut(loc, lastmod);
        self
    }

    /// Add a sitemap location, with an optional last-mod date, without
    /// chaining. Takes `&self`: the index is a shared service, so the
    /// entry list is behind a lock.
    pub fn add_mut(&self, loc: impl Into<String>, lastmod: Option<String>) {
        self.inner
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .push((loc.into(), lastmod));
    }

    /// XSL stylesheet for human-readable indexes in browsers. Returns
    /// `self` for chaining.
    pub fn set_stylesheet(self, url: impl Into<String>) -> Self {
        self.set_stylesheet_mut(url);
        self
    }

    /// XSL stylesheet for human-readable indexes in browsers, without
    /// chaining.
    pub fn set_stylesheet_mut(&self, url: impl Into<String>) {
        self.inner
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .stylesheet = Some(url.into());
    }

    /// XSL stylesheet URL, if one is set.
    pub fn stylesheet(&self) -> Option<String> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .stylesheet
            .clone()
    }

    /// All entries, as `(loc, lastmod)` pairs, in insertion order.
    pub fn entries(&self) -> Vec<(String, Option<String>)> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .clone()
    }

    /// Number of sitemaps listed.
    pub fn len(&self) -> usize {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// `true` when the index lists no sitemaps.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The entry for `loc`, if the index lists it.
    pub fn get_sitemap(&self, loc: &str) -> Option<(String, Option<String>)> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .find(|(l, _)| l == loc)
            .cloned()
    }

    /// `true` when the index lists a sitemap at `loc`.
    pub fn has_sitemap(&self, loc: &str) -> bool {
        self.get_sitemap(loc).is_some()
    }

    /// Render the index as XML.
    pub fn to_xml(&self) -> Result<String, SitemapError> {
        let inner = self.inner.read().unwrap_or_else(|e| e.into_inner());
        if inner.entries.len() > MAX_URLS_PER_SITEMAP {
            return Err(SitemapError::InvalidXml {
                field: "sitemapindex".to_string(),
                message: format!(
                    "{} entries exceeds the limit of {} per sitemap index",
                    inner.entries.len(),
                    MAX_URLS_PER_SITEMAP
                ),
            });
        }
        let mut out = String::new();
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        if let Some(stylesheet) = &inner.stylesheet {
            check_stylesheet_url(stylesheet)?;
            out.push_str(&format!(
                "<?xml-stylesheet type=\"text/xsl\" href=\"{}\"?>\n",
                escape_xml(stylesheet)
            ));
        }
        out.push_str("<sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
        for (loc, lastmod) in &inner.entries {
            check_publishable_url("loc", loc)?;
            if loc.is_empty() {
                return Err(SitemapError::InvalidXml {
                    field: "loc".to_string(),
                    message: "index loc must not be empty".to_string(),
                });
            }
            out.push_str("  <sitemap>\n");
            out.push_str(&format!("    <loc>{}</loc>\n", escape_xml(loc)));
            if let Some(lastmod) = lastmod {
                out.push_str(&format!("    <lastmod>{}</lastmod>\n", escape_xml(lastmod)));
            }
            out.push_str("  </sitemap>\n");
        }
        if out.len() > MAX_SITEMAP_BYTES {
            return Err(SitemapError::InvalidXml {
                field: "sitemapindex".to_string(),
                message: format!("rendered sitemap index exceeds {MAX_SITEMAP_BYTES} bytes"),
            });
        }
        out.push_str("</sitemapindex>\n");
        Ok(out)
    }

    /// Check the index against the protocol: absolute `loc`s, no
    /// illegal XML characters, at most 50,000 entries.
    pub fn validate(&self) -> Vec<ValidationIssue> {
        let entries = self.entries();
        let mut issues = Vec::new();
        if entries.len() > MAX_URLS_PER_SITEMAP {
            issues.push(ValidationIssue::error(format!(
                "{} entries exceeds the limit of {} per sitemap index",
                entries.len(),
                MAX_URLS_PER_SITEMAP
            )));
        }
        for (loc, _) in &entries {
            if loc.is_empty() {
                issues.push(ValidationIssue::error("index entry with an empty loc"));
                continue;
            }
            if !is_http_url(loc) {
                issues.push(ValidationIssue::error(format!(
                    "index loc {loc:?} is not an absolute http(s) URL"
                )));
            } else if crate::crawler::host_of(loc).is_none() {
                issues.push(ValidationIssue::error(format!(
                    "index loc {loc:?} has no valid host"
                )));
            }
            if let Some(c) = first_invalid_xml_char(loc) {
                issues.push(ValidationIssue::error(format!(
                    "index loc {loc:?} contains character U+{:04X}, illegal in XML 1.0",
                    c as u32
                )));
            }
        }
        issues
    }

    /// Render and write the index to `path`. A path ending in `.gz`
    /// is written gzip-compressed. Returns the path written.
    pub fn save(&self, path: &str) -> Result<PathBuf, SitemapError> {
        write_text_or_gzip(Path::new(path), &self.to_xml()?)?;
        Ok(PathBuf::from(path))
    }

    /// Write the index to a named filesystem disk (see
    /// `laravel::storage`).
    pub async fn write_to_disk(&self, disk: &str, path: &str) -> Result<(), SitemapError> {
        let disk =
            laravel::storage::disk(disk).map_err(|e| SitemapError::Storage(e.to_string()))?;
        put_to_disk(&disk, path.trim_start_matches('/'), &self.to_xml()?).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::{Image, News, Video};

    #[test]
    fn renders_a_urlset() {
        let sitemap = Sitemap::new("https://example.com").add_url("/").add(
            Url::new("https://example.com/about")
                .lastmod("2026-12-01")
                .changefreq(Changefreq::Monthly)
                .priority(0.8),
        );
        let xml = sitemap.to_xml().unwrap();
        assert!(xml.contains("<loc>https://example.com/</loc>"));
        assert!(xml.contains("<lastmod>2026-12-01</lastmod>"));
        assert!(xml.contains("<changefreq>monthly</changefreq>"));
        assert!(xml.contains("<priority>0.8</priority>"));
        assert!(xml.contains("<urlset"));
    }

    #[test]
    fn escapes_ampersands_in_urls() {
        let sitemap = Sitemap::new("https://example.com").add_url("/search?q=a&lang=en");
        assert!(sitemap
            .to_xml()
            .unwrap()
            .contains("<loc>https://example.com/search?q=a&amp;lang=en</loc>"));
    }

    #[test]
    fn control_characters_are_dropped_not_emitted() {
        let sitemap = Sitemap::new("https://example.com").add_url("/a\x01b");
        let xml = sitemap.to_xml().unwrap();
        assert!(!xml.contains('\u{1}'));
        assert!(xml.contains("<loc>https://example.com/ab</loc>"));
        let issues = sitemap.validate();
        assert!(issues
            .iter()
            .any(|i| i.severity == IssueSeverity::Error && i.message.contains("illegal in XML")));
    }

    #[test]
    fn priority_is_clamped() {
        let url = Url::new("https://example.com").priority(2.5);
        assert_eq!(url.priority, Some(1.0));
        let url = Url::new("https://example.com").priority(-1.0);
        assert_eq!(url.priority, Some(0.0));
    }

    #[test]
    fn duplicate_urls_are_ignored() {
        let sitemap = Sitemap::new("https://example.com")
            .add_url("/about")
            .add_url("/about");
        assert_eq!(sitemap.len(), 1);
    }

    #[test]
    fn changefreq_parses() {
        assert_eq!(Changefreq::parse("daily"), Some(Changefreq::Daily));
        assert_eq!(Changefreq::parse("WEEKLY"), Some(Changefreq::Weekly));
        assert_eq!(Changefreq::parse("nope"), None);
    }

    #[test]
    fn renders_a_sitemap_index() {
        let xml = SitemapIndex::new()
            .add(
                "https://example.com/sitemap-posts.xml",
                Some("2026-12-01".into()),
            )
            .add("https://example.com/sitemap-pages.xml", None)
            .to_xml()
            .unwrap();
        assert!(xml.contains("<sitemapindex"));
        assert!(xml.contains("<loc>https://example.com/sitemap-posts.xml</loc>"));
        assert!(xml.contains("<lastmod>2026-12-01</lastmod>"));
    }

    #[test]
    fn renders_images_videos_news_and_alternates() {
        let sitemap = Sitemap::new("https://example.com").add(
            Url::new("https://example.com/gallery")
                .add_alternate("https://example.com/nl/galerij", "nl")
                .add_image(
                    Image::new("https://example.com/img.jpg")
                        .caption("A photo")
                        .title("Photo"),
                )
                .add_video(
                    Video::new("https://example.com/t.jpg", "Clip", "A clip")
                        .content_loc("https://example.com/v.mp4")
                        .option("family_friendly", "yes")
                        .allow("platform", "mobile")
                        .deny("restriction", "CA")
                        .tag("cooking"),
                )
                .add_news(
                    News::new("Daily", "en", "Big news", "2026-12-01T10:00:00+00:00")
                        .option("access", "Subscription"),
                ),
        );
        let xml = sitemap.to_xml().unwrap();
        assert!(xml.contains("xmlns:xhtml="));
        assert!(xml.contains("xmlns:image="));
        assert!(xml.contains("xmlns:video="));
        assert!(xml.contains("xmlns:news="));
        assert!(xml.contains(
            "<xhtml:link rel=\"alternate\" hreflang=\"nl\" href=\"https://example.com/nl/galerij\" />"
        ));
        assert!(xml.contains("<image:loc>https://example.com/img.jpg</image:loc>"));
        assert!(xml.contains("<image:caption>A photo</image:caption>"));
        assert!(xml.contains("<video:content_loc>https://example.com/v.mp4</video:content_loc>"));
        assert!(xml.contains("<video:family_friendly>yes</video:family_friendly>"));
        assert!(xml.contains("<video:platform relationship=\"allow\">mobile</video:platform>"));
        assert!(xml.contains("<video:restriction relationship=\"deny\">CA</video:restriction>"));
        assert!(xml.contains("<video:tag>cooking</video:tag>"));
        assert!(xml.contains("<news:name>Daily</news:name>"));
        assert!(xml.contains("<news:access>Subscription</news:access>"));
    }

    #[test]
    fn namespaces_are_declared_only_when_used() {
        let xml = Sitemap::new("https://example.com")
            .add_url("/plain")
            .to_xml()
            .unwrap();
        assert!(!xml.contains("xmlns:image"));
        assert!(!xml.contains("xmlns:video"));
        assert!(!xml.contains("xmlns:news"));
        assert!(!xml.contains("xmlns:xhtml"));
    }

    #[test]
    fn video_without_content_or_player_loc_fails_rendering() {
        let sitemap = Sitemap::new("https://example.com").add(
            Url::new("https://example.com/v").add_video(Video::new(
                "https://example.com/t.jpg",
                "T",
                "D",
            )),
        );
        let err = sitemap.to_xml().unwrap_err();
        assert!(matches!(err, SitemapError::InvalidVideo { .. }));
        assert!(!sitemap.is_valid());
    }

    #[test]
    fn unsafe_option_name_fails_rendering() {
        let sitemap = Sitemap::new("https://example.com").add(
            Url::new("https://example.com/v").add_video(
                Video::new("https://example.com/t.jpg", "T", "D")
                    .content_loc("https://example.com/v.mp4")
                    .option("bad name", "x"),
            ),
        );
        assert!(matches!(
            sitemap.to_xml().unwrap_err(),
            SitemapError::InvalidOptionName(_)
        ));
    }

    #[test]
    fn sort_is_case_sensitive_alphabetical() {
        let sitemap = Sitemap::new("https://example.com")
            .add_url("/Zebra")
            .add_url("/apple")
            .add_url("/BANANA")
            .sort();
        let locs: Vec<String> = sitemap.urls().into_iter().map(|u| u.loc).collect();
        assert_eq!(
            locs,
            vec![
                "https://example.com/BANANA",
                "https://example.com/Zebra",
                "https://example.com/apple",
            ]
        );
    }

    #[test]
    fn has_and_get_url() {
        let sitemap = Sitemap::new("https://example.com").add_url("/about");
        assert!(sitemap.has_url("https://example.com/about"));
        assert!(!sitemap.has_url("https://example.com/nope"));
        assert_eq!(
            sitemap.get_url("https://example.com/about").unwrap().loc,
            "https://example.com/about"
        );
        assert!(sitemap.get_url("https://example.com/nope").is_none());
    }

    #[test]
    fn url_path_and_segments() {
        let url = Url::new("https://example.com/blog/post?x=1#frag");
        assert_eq!(url.path(), "/blog/post");
        assert_eq!(url.segments(), vec!["blog", "post"]);
        assert_eq!(url.segment(1).as_deref(), Some("blog"));
        assert_eq!(url.segment(2).as_deref(), Some("post"));
        assert_eq!(url.segment(3), None);
        assert_eq!(url.segment(0), None);
    }

    #[test]
    fn sitemapable_models_add_themselves() {
        struct Post {
            slug: &'static str,
        }
        impl Sitemapable for Post {
            fn to_sitemap_tag(&self) -> SitemapTag {
                SitemapTag::Loc(format!("/blog/{}", self.slug))
            }
        }
        struct Multi;
        impl Sitemapable for Multi {
            fn to_sitemap_tag(&self) -> SitemapTag {
                SitemapTag::Many(vec![
                    SitemapTag::Loc("/one".to_string()),
                    SitemapTag::Url(Url::new("https://example.com/two").priority(0.9)),
                ])
            }
        }
        let sitemap = Sitemap::new("https://example.com");
        let post = Post { slug: "hello" };
        sitemap.add_sitemapable(&post);
        let multi = Multi;
        sitemap.add_sitemapable(&multi);
        assert_eq!(sitemap.len(), 3);
        assert!(sitemap.has_url("https://example.com/blog/hello"));
        assert!(sitemap.has_url("https://example.com/one"));
        assert!(sitemap.has_url("https://example.com/two"));
    }

    #[test]
    fn stylesheet_is_rendered_and_propagated() {
        let sitemap = Sitemap::new("https://example.com")
            .set_stylesheet("/sitemap.xsl")
            .add_url("/a");
        let xml = sitemap.to_xml().unwrap();
        assert!(xml.contains("<?xml-stylesheet type=\"text/xsl\" href=\"/sitemap.xsl\"?>"));
        let index = SitemapIndex::new().set_stylesheet("/index.xsl");
        assert!(index
            .to_xml()
            .unwrap()
            .contains("<?xml-stylesheet type=\"text/xsl\" href=\"/index.xsl\"?>"));
    }

    #[test]
    fn chunk_path_naming() {
        assert_eq!(chunk_path("public/sitemap.xml", 0), "public/sitemap_0.xml");
        assert_eq!(chunk_path("sitemap.xml.gz", 2), "sitemap_2.xml.gz");
        assert_eq!(chunk_path("public/sitemap", 1), "public/sitemap_1");
        assert_eq!(chunk_path("public/data.json", 3), "public/data_3.json");
    }

    #[test]
    fn save_splits_over_the_limit() {
        let dir =
            std::env::temp_dir().join(format!("rupirate-sitemap-split-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sitemap.xml");
        let sitemap = Sitemap::new("https://example.com").max_tags_per_sitemap(2);
        for i in 0..5 {
            sitemap.add_url_mut(format!("/page{i}"));
        }
        let written = sitemap.save(Some(path.to_str().unwrap())).unwrap();
        assert_eq!(written, path);
        let index = std::fs::read_to_string(&path).unwrap();
        assert!(index.contains("<sitemapindex"));
        assert!(index.contains("<loc>https://example.com/sitemap_0.xml</loc>"));
        assert!(index.contains("<loc>https://example.com/sitemap_2.xml</loc>"));
        for i in 0..3 {
            let chunk = dir.join(format!("sitemap_{i}.xml"));
            let xml = std::fs::read_to_string(&chunk).unwrap();
            assert!(xml.contains("<urlset"));
        }
        let chunk0 = std::fs::read_to_string(dir.join("sitemap_0.xml")).unwrap();
        assert!(chunk0.contains("/page0") && chunk0.contains("/page1"));
        assert!(!chunk0.contains("/page2"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_gzips_when_the_path_ends_in_gz() {
        use flate2::read::GzDecoder;
        use std::io::Read as _;
        let dir = std::env::temp_dir().join(format!("rupirate-sitemap-gz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sitemap.xml.gz");
        Sitemap::new("https://example.com")
            .add_url("/a")
            .save(Some(path.to_str().unwrap()))
            .unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert_eq!(&raw[..2], &[0x1f, 0x8b], "gzip magic bytes");
        let mut decoder = GzDecoder::new(&raw[..]);
        let mut xml = String::new();
        decoder.read_to_string(&mut xml).unwrap();
        assert!(xml.contains("<loc>https://example.com/a</loc>"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn grouped_writing_splits_groups_and_writes_an_index() {
        let dir =
            std::env::temp_dir().join(format!("rupirate-sitemap-group-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sitemap = Sitemap::new("https://example.com")
            .max_tags_per_sitemap(2)
            .add_url("/blog/a")
            .add_url("/blog/b")
            .add_url("/blog/c")
            .add_url("/pages/x")
            .add_url("/skip-me");
        let blog = dir.join("sitemap-blog.xml").to_string_lossy().into_owned();
        let pages = dir.join("sitemap-pages.xml").to_string_lossy().into_owned();
        let index = dir.join("sitemap.xml").to_string_lossy().into_owned();
        let report = sitemap
            .write_grouped_to_file(
                |url| {
                    if url.path().starts_with("/blog") {
                        Some(blog.clone())
                    } else if url.path().starts_with("/pages") {
                        Some(pages.clone())
                    } else {
                        None
                    }
                },
                Some(&index),
            )
            .unwrap();
        assert_eq!(report.files.len(), 3); // blog_0, blog_1, pages
        assert_eq!(report.index.as_deref(), Some(Path::new(&index)));
        let index_xml = std::fs::read_to_string(&index).unwrap();
        assert!(index_xml.contains("<loc>https://example.com/sitemap-blog_0.xml</loc>"));
        assert!(index_xml.contains("<loc>https://example.com/sitemap-blog_1.xml</loc>"));
        assert!(index_xml.contains("<loc>https://example.com/sitemap-pages.xml</loc>"));
        assert!(!index_xml.contains("skip-me"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn grouped_writing_rejects_colliding_paths_before_writing() {
        let dir =
            std::env::temp_dir().join(format!("rupirate-sitemap-collide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sitemap = Sitemap::new("https://example.com")
            .add_url("/a")
            .add_url("/b");
        let same = dir.join("same.xml").to_string_lossy().into_owned();
        let err = sitemap
            .write_grouped_to_file(|_| Some(same.clone()), Some(&same))
            .unwrap_err();
        assert!(matches!(err, SitemapError::PathConflict(_)));
        assert!(!dir.join("same.xml").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn validate_flags_relative_locs_bad_lastmod_and_size() {
        let sitemap = Sitemap::new("https://example.com")
            .add(Url::new("/relative").lastmod("not-a-date"))
            .add(Url::new("https://example.com/ok").lastmod("2026-13-45"));
        let issues = sitemap.validate();
        assert!(issues.iter().any(|i| i.message.contains("not an absolute")));
        assert!(issues.iter().any(|i| i.message.contains("not-a-date")));
        assert!(issues.iter().any(|i| i.message.contains("2026-13-45")));
        assert!(!sitemap.is_valid());
        let clean = Sitemap::new("https://example.com")
            .add_url("/ok")
            .add(Url::new("https://example.com/dated").lastmod("2026-12-01T10:00:00+00:00"));
        assert!(clean.validate().is_empty());
        assert!(clean.is_valid());
    }

    #[test]
    fn index_validate_and_lookups() {
        let index = SitemapIndex::new()
            .add("https://example.com/a.xml", None)
            .add("/relative.xml", None);
        assert!(index.has_sitemap("https://example.com/a.xml"));
        assert!(!index.has_sitemap("https://example.com/b.xml"));
        assert_eq!(index.len(), 2);
        assert!(!index.is_empty());
        assert_eq!(
            index.get_sitemap("https://example.com/a.xml").unwrap().0,
            "https://example.com/a.xml"
        );
        assert!(index
            .validate()
            .iter()
            .any(|i| i.message.contains("not an absolute")));
    }

    #[test]
    fn empty_loc_fails_rendering() {
        let sitemap = Sitemap::new("https://example.com").add(Url::new(""));
        assert!(matches!(
            sitemap.to_xml().unwrap_err(),
            SitemapError::InvalidXml { .. }
        ));
        let index = SitemapIndex::new().add("", None);
        assert!(matches!(
            index.to_xml().unwrap_err(),
            SitemapError::InvalidXml { .. }
        ));
    }

    #[test]
    fn uppercase_scheme_is_a_valid_http_url() {
        let sitemap = Sitemap::new("https://example.com").add(Url::new("HTTP://EXAMPLE.COM/x"));
        assert!(sitemap.validate().is_empty());
        assert!(sitemap.to_xml().is_ok());
        let sitemap = Sitemap::new("https://example.com").add_url("HTTP://EXAMPLE.COM/y");
        assert!(sitemap.has_url("HTTP://EXAMPLE.COM/y"));
        let index = SitemapIndex::new().add("HTTPS://EXAMPLE.COM/a.xml", None);
        assert!(index.validate().is_empty());
    }

    #[test]
    fn custom_tags_render_and_validate() {
        let sitemap = Sitemap::new("https://example.com")
            .add(Url::new("https://example.com/x").add_custom_tag("changefreq_note", "often"));
        assert!(sitemap
            .to_xml()
            .unwrap()
            .contains("<changefreq_note>often</changefreq_note>"));
        let bad = Sitemap::new("https://example.com")
            .add(Url::new("https://example.com/x").add_custom_tag("bad name", "v"));
        assert!(matches!(
            bad.to_xml().unwrap_err(),
            SitemapError::InvalidOptionName(_)
        ));
    }
}
