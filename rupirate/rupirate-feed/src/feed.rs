//! Feed building and rendering: RSS 2.0, Atom 1.0, and JSON Feed 1.1.
//!
//! A [`Feed`] holds metadata and items and renders in any format. Item
//! links and ids that are relative resolve against the feed's home page
//! URL, following the upstream rules: an id resolves against the origin
//! (`42` on `https://example.com/feed` becomes `https://example.com/42`),
//! a link follows standard URL joining, and an absolute id such as
//! `urn:post:42` stays unchanged.

use std::sync::Arc;

use chrono::{DateTime, Datelike, Utc};
use laravel::http::Response;
use serde_json::json;
use url::Url;

use crate::error::FeedError;

/// Most items one render will emit. A loader that returns more fails
/// with [`FeedError::TooManyItems`] instead of building an unbounded
/// document on every request; limit items in the loader.
pub const MAX_FEED_ITEMS: usize = 10_000;

/// Most text bytes (titles, summaries, content, categories, URLs) one
/// render will emit. Bounds the document a hostile or buggy loader
/// can make every request build; split or trim the feed instead.
pub const MAX_FEED_BYTES: usize = 64 * 1024 * 1024;

/// A downloadable attachment on a feed item (a podcast episode, a file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enclosure {
    /// The attachment URL (absolute, or relative to the feed's home page).
    pub url: String,
    /// The attachment media type, e.g. `audio/mpeg`.
    pub mime_type: String,
    /// The attachment size in bytes.
    pub length: u64,
}

impl Enclosure {
    pub fn new(url: impl Into<String>, mime_type: impl Into<String>, length: u64) -> Self {
        Self {
            url: url.into(),
            mime_type: mime_type.into(),
            length,
        }
    }
}

/// One feed item.
#[derive(Debug, Clone)]
pub struct FeedItem {
    /// A stable id for the item. Relative ids resolve against the feed's
    /// origin when rendered; absolute ids stay unchanged.
    pub id: String,
    pub title: String,
    /// The canonical URL of the item (absolute, or relative to the feed's
    /// home page URL).
    pub link: String,
    /// A short summary. Rendered as the RSS description, the Atom summary,
    /// and the JSON Feed summary.
    pub summary: Option<String>,
    /// The full content, usually HTML. Rendered as the Atom content and
    /// the JSON Feed `content_html`; in RSS it is the description when
    /// there is no summary.
    pub content: Option<String>,
    /// The author name.
    pub author: Option<String>,
    /// The author email address.
    pub author_email: Option<String>,
    /// Categories (RSS `<category>`, Atom `<category term>`, JSON `tags`).
    pub categories: Vec<String>,
    /// A downloadable attachment.
    pub enclosure: Option<Enclosure>,
    /// An image for the item (JSON Feed `image`).
    pub image: Option<String>,
    /// When the item last changed.
    pub updated: DateTime<Utc>,
    /// When the item was first published, when different from `updated`.
    pub published: Option<DateTime<Utc>>,
}

impl FeedItem {
    pub fn new(id: impl Into<String>, title: impl Into<String>, link: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            link: link.into(),
            summary: None,
            content: None,
            author: None,
            author_email: None,
            categories: Vec::new(),
            enclosure: None,
            image: None,
            updated: Utc::now(),
            published: None,
        }
    }

    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    pub fn content(mut self, content: impl Into<String>) -> Self {
        self.content = Some(content.into());
        self
    }

    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    pub fn author_email(mut self, author_email: impl Into<String>) -> Self {
        self.author_email = Some(author_email.into());
        self
    }

    /// Add one category.
    pub fn category(mut self, category: impl Into<String>) -> Self {
        self.categories.push(category.into());
        self
    }

    /// Set all categories, replacing any already set.
    pub fn categories(mut self, categories: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.categories = categories.into_iter().map(Into::into).collect();
        self
    }

    pub fn enclosure(mut self, enclosure: Enclosure) -> Self {
        self.enclosure = Some(enclosure);
        self
    }

    pub fn image(mut self, image: impl Into<String>) -> Self {
        self.image = Some(image.into());
        self
    }

    pub fn updated(mut self, updated: DateTime<Utc>) -> Self {
        self.updated = updated;
        self
    }

    pub fn published(mut self, published: DateTime<Utc>) -> Self {
        self.published = Some(published);
        self
    }
}

/// Convert an application-owned model into a feed item, without
/// constraining how the model is stored. Implement this on a model, or
/// on a reference to one when the model must stay available after the
/// conversion.
pub trait Feedable {
    fn into_feed_item(self) -> FeedItem;
}

impl Feedable for FeedItem {
    fn into_feed_item(self) -> FeedItem {
        self
    }
}

/// A custom feed renderer: a function that renders a feed to a string,
/// used instead of the built-in serializers when set on a [`Feed`].
pub type FeedRenderer = Arc<dyn Fn(&Feed) -> Result<String, FeedError> + Send + Sync>;

/// A feed: metadata plus items, renderable as RSS, Atom, or JSON Feed.
///
/// Items keep their order, count, and duplicates: rendering never sorts,
/// truncates, or deduplicates them. The feed's update timestamp is the
/// latest item's `updated`, unless the feed has no items, in which case
/// the explicit [`Feed::updated`] timestamp is used.
#[derive(Clone)]
pub struct Feed {
    pub title: String,
    pub description: String,
    /// The home page URL. Item links and ids resolve against it, and it
    /// is the JSON Feed `home_page_url` and the RSS/Atom alternate link.
    pub link: String,
    /// The feed's own URL, used as the Atom feed id and self link, the
    /// RSS self link, and the JSON Feed `feed_url`. Defaults to `link`.
    pub feed_url: Option<String>,
    /// The feed language, e.g. `en-US`. Defaults to `en-US`.
    pub language: Option<String>,
    /// A feed image: the RSS `<image>` block, the Atom `<logo>`, and the
    /// JSON Feed `icon`.
    pub image: Option<String>,
    /// A favicon URL, rendered as the JSON Feed `favicon`.
    pub favicon: Option<String>,
    /// A copyright notice: the RSS `<copyright>` and the Atom `<rights>`.
    pub copyright: Option<String>,
    /// The generator name, e.g. `rupirate-feed 0.1.0`.
    pub generator: Option<String>,
    /// An XML stylesheet, rendered as an `<?xml-stylesheet?>` processing
    /// instruction in RSS and Atom. JSON ignores it.
    pub stylesheet: Option<String>,
    /// The feed's update timestamp. Used when the feed has no items; a
    /// feed with items always uses its latest item. An empty Atom feed
    /// without this timestamp cannot render.
    pub updated: Option<DateTime<Utc>>,
    /// The format this feed renders in when no format is requested.
    /// Defaults to RSS.
    pub format: Option<FeedFormat>,
    /// Override the media type of the feed's discovery link.
    pub discovery_type: Option<String>,
    /// Override the whole `Content-Type` header of the feed response.
    pub content_type: Option<String>,
    /// A custom renderer. When set, [`Feed::render`] calls it instead of
    /// the built-in serializers, so an application can render any
    /// template it likes.
    pub renderer: Option<FeedRenderer>,
    pub items: Vec<FeedItem>,
}

impl std::fmt::Debug for Feed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Feed")
            .field("title", &self.title)
            .field("description", &self.description)
            .field("link", &self.link)
            .field("feed_url", &self.feed_url)
            .field("language", &self.language)
            .field("image", &self.image)
            .field("favicon", &self.favicon)
            .field("copyright", &self.copyright)
            .field("generator", &self.generator)
            .field("stylesheet", &self.stylesheet)
            .field("updated", &self.updated)
            .field("format", &self.format)
            .field("discovery_type", &self.discovery_type)
            .field("content_type", &self.content_type)
            .field("renderer", &self.renderer.as_ref().map(|_| "…"))
            .field("items", &self.items)
            .finish()
    }
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            title: String::new(),
            description: String::new(),
            link: String::new(),
            feed_url: None,
            language: Some("en-US".to_string()),
            image: None,
            favicon: None,
            copyright: None,
            generator: None,
            stylesheet: None,
            updated: None,
            format: None,
            discovery_type: None,
            content_type: None,
            renderer: None,
            items: Vec::new(),
        }
    }
}

impl Feed {
    pub fn new(
        title: impl Into<String>,
        description: impl Into<String>,
        link: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            link: link.into(),
            ..Default::default()
        }
    }

    pub fn feed_url(mut self, feed_url: impl Into<String>) -> Self {
        self.feed_url = Some(feed_url.into());
        self
    }

    pub fn language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    pub fn image(mut self, image: impl Into<String>) -> Self {
        self.image = Some(image.into());
        self
    }

    pub fn favicon(mut self, favicon: impl Into<String>) -> Self {
        self.favicon = Some(favicon.into());
        self
    }

    pub fn copyright(mut self, copyright: impl Into<String>) -> Self {
        self.copyright = Some(copyright.into());
        self
    }

    pub fn generator(mut self, generator: impl Into<String>) -> Self {
        self.generator = Some(generator.into());
        self
    }

    pub fn stylesheet(mut self, stylesheet: impl Into<String>) -> Self {
        self.stylesheet = Some(stylesheet.into());
        self
    }

    pub fn updated(mut self, updated: DateTime<Utc>) -> Self {
        self.updated = Some(updated);
        self
    }

    pub fn format(mut self, format: FeedFormat) -> Self {
        self.format = Some(format);
        self
    }

    pub fn discovery_type(mut self, discovery_type: impl Into<String>) -> Self {
        self.discovery_type = Some(discovery_type.into());
        self
    }

    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    /// Set a custom renderer, called by [`Feed::render`] instead of the
    /// built-in serializers.
    pub fn renderer(
        mut self,
        renderer: impl Fn(&Feed) -> Result<String, FeedError> + Send + Sync + 'static,
    ) -> Self {
        self.renderer = Some(Arc::new(renderer));
        self
    }

    pub fn item(mut self, item: FeedItem) -> Self {
        self.items.push(item);
        self
    }

    /// Add items, extending any already present (unlike
    /// [`FeedItem::categories`], which replaces).
    pub fn items(mut self, items: impl IntoIterator<Item = FeedItem>) -> Self {
        self.items.extend(items);
        self
    }

    /// Add items converted from application models.
    pub fn items_from<T: Feedable>(mut self, items: impl IntoIterator<Item = T>) -> Self {
        self.items
            .extend(items.into_iter().map(Feedable::into_feed_item));
        self
    }

    /// The feed's latest update: the latest item's `updated`, or the
    /// explicit [`Feed::updated`] timestamp when the feed has no items.
    /// `None` when the feed has no items and no explicit timestamp.
    pub fn updated_at(&self) -> Option<DateTime<Utc>> {
        self.items.iter().map(|i| i.updated).max().or(self.updated)
    }

    /// The feed's own URL: `feed_url` when set, otherwise the home page
    /// URL.
    pub fn self_url(&self) -> &str {
        self.feed_url.as_deref().unwrap_or(&self.link)
    }

    /// The format this feed renders in by default.
    pub fn default_format(&self) -> FeedFormat {
        self.format.unwrap_or(FeedFormat::Rss)
    }

    /// The media type of this feed's discovery link: the
    /// `discovery_type` override, or the default format's media type.
    pub fn discovery_media_type(&self) -> &str {
        self.discovery_type
            .as_deref()
            .unwrap_or_else(|| self.default_format().media_type())
    }

    /// A `<link rel="alternate">` tag for this feed, for a page's
    /// `<head>`. Feed readers use it to discover the feed.
    pub fn discovery_link(&self) -> Result<String, FeedError> {
        if self.title.trim().is_empty() {
            return Err(FeedError::MissingField("title"));
        }
        check_media_type(self.discovery_media_type())?;
        let urls = self.resolved_urls()?;
        Ok(format!(
            "<link rel=\"alternate\" type=\"{}\" title=\"{}\" href=\"{}\">",
            escape(self.discovery_media_type())?,
            escape(&self.title)?,
            escape(urls.feed.as_str())?,
        ))
    }

    /// Render as RSS 2.0.
    pub fn to_rss(&self) -> Result<String, FeedError> {
        // An explicit format renders that format; a custom renderer
        // only replaces render()/render_default().
        self.validate()?;
        let urls = self.resolved_urls()?;
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        if let Some(stylesheet) = &self.stylesheet {
            out.push_str(&format!(
                "<?xml-stylesheet href=\"{}\" type=\"text/xsl\"?>\n",
                escape(&resolve_link(&urls.home, stylesheet)?)?
            ));
        }
        out.push_str(
            "<rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\">\n<channel>\n",
        );
        out.push_str(&format!(
            "<atom:link href=\"{}\" rel=\"self\" type=\"application/rss+xml\"/>\n",
            escape(urls.feed.as_str())?
        ));
        out.push_str(&format!(
            "<title>{}</title>\n<link>{}</link>\n<description>{}</description>\n",
            escape(&self.title)?,
            escape(urls.home.as_str())?,
            escape(&self.description)?,
        ));
        if let Some(language) = &self.language {
            out.push_str(&format!("<language>{}</language>\n", escape(language)?));
        }
        if let Some(updated) = self.updated_at() {
            let date = rfc2822(updated)?;
            out.push_str(&format!(
                "<pubDate>{date}</pubDate>\n<lastBuildDate>{date}</lastBuildDate>\n"
            ));
        }
        if let Some(copyright) = &self.copyright {
            out.push_str(&format!("<copyright>{}</copyright>\n", escape(copyright)?));
        }
        if let Some(generator) = &self.generator {
            out.push_str(&format!("<generator>{}</generator>\n", escape(generator)?));
        }
        if let Some(image) = &self.image {
            out.push_str("<image>\n");
            out.push_str(&format!(
                "<url>{}</url>\n<title>{}</title>\n<link>{}</link>\n",
                escape(&resolve_link(&urls.home, image)?)?,
                escape(&self.title)?,
                escape(urls.home.as_str())?,
            ));
            out.push_str("</image>\n");
        }
        for item in &self.items {
            let id = resolve_id(&urls.home, &item.id)?;
            let link = resolve_link(&urls.home, &item.link)?;
            let is_permalink = Url::parse(&id)
                .map(|u| matches!(u.scheme(), "http" | "https"))
                .unwrap_or(false);
            out.push_str("<item>\n");
            out.push_str(&format!("<title>{}</title>\n", escape(&item.title)?));
            out.push_str(&format!("<link>{}</link>\n", escape(&link)?));
            out.push_str(&format!(
                "<guid isPermaLink=\"{}\">{}</guid>\n",
                is_permalink,
                escape(&id)?
            ));
            if let Some(description) = item.summary.as_ref().or(item.content.as_ref()) {
                out.push_str(&format!(
                    "<description>{}</description>\n",
                    escape(description)?
                ));
            }
            if item.author.is_some() || item.author_email.is_some() {
                out.push_str(&format!(
                    "<author>{}</author>\n",
                    escape(&rss_author(item))?
                ));
            }
            out.push_str(&format!(
                "<pubDate>{}</pubDate>\n",
                rfc2822(item.published.unwrap_or(item.updated))?
            ));
            for category in &item.categories {
                out.push_str(&format!("<category>{}</category>\n", escape(category)?));
            }
            if let Some(enclosure) = &item.enclosure {
                out.push_str(&format!(
                    "<enclosure url=\"{}\" length=\"{}\" type=\"{}\"/>\n",
                    escape(&resolve_link(&urls.home, &enclosure.url)?)?,
                    enclosure.length,
                    escape(&enclosure.mime_type)?,
                ));
            }
            out.push_str("</item>\n");
        }
        out.push_str("</channel>\n</rss>\n");
        check_rendered_size(out)
    }

    /// Render as Atom 1.0.
    pub fn to_atom(&self) -> Result<String, FeedError> {
        // An explicit format renders that format; a custom renderer
        // only replaces render()/render_default().
        self.validate()?;
        let urls = self.resolved_urls()?;
        let Some(updated) = self.updated_at() else {
            return Err(FeedError::MissingUpdated);
        };
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        if let Some(stylesheet) = &self.stylesheet {
            out.push_str(&format!(
                "<?xml-stylesheet href=\"{}\" type=\"text/xsl\"?>\n",
                escape(&resolve_link(&urls.home, stylesheet)?)?
            ));
        }
        out.push_str("<feed xmlns=\"http://www.w3.org/2005/Atom\"");
        if let Some(language) = &self.language {
            out.push_str(&format!(" xml:lang=\"{}\"", escape(language)?));
        }
        out.push_str(">\n");
        out.push_str(&format!("<title>{}</title>\n", escape(&self.title)?));
        if !self.description.is_empty() {
            out.push_str(&format!(
                "<subtitle>{}</subtitle>\n",
                escape(&self.description)?
            ));
        }
        out.push_str(&format!(
            "<link rel=\"self\" href=\"{}\"/>\n",
            escape(urls.feed.as_str())?
        ));
        out.push_str(&format!(
            "<link rel=\"alternate\" href=\"{}\"/>\n",
            escape(urls.home.as_str())?
        ));
        out.push_str(&format!("<id>{}</id>\n", escape(urls.feed.as_str())?));
        out.push_str(&format!("<updated>{}</updated>\n", updated.to_rfc3339()));
        if let Some(copyright) = &self.copyright {
            out.push_str(&format!("<rights>{}</rights>\n", escape(copyright)?));
        }
        if let Some(image) = &self.image {
            out.push_str(&format!(
                "<logo>{}</logo>\n",
                escape(&resolve_link(&urls.home, image)?)?
            ));
        }
        if let Some(generator) = &self.generator {
            out.push_str(&format!("<generator>{}</generator>\n", escape(generator)?));
        }
        for item in &self.items {
            let id = resolve_id(&urls.home, &item.id)?;
            let link = resolve_link(&urls.home, &item.link)?;
            out.push_str("<entry>\n");
            out.push_str(&format!("<title>{}</title>\n", escape(&item.title)?));
            out.push_str(&format!(
                "<link rel=\"alternate\" href=\"{}\"/>\n",
                escape(&link)?
            ));
            out.push_str(&format!("<id>{}</id>\n", escape(&id)?));
            out.push_str(&format!(
                "<updated>{}</updated>\n",
                item.updated.to_rfc3339()
            ));
            if let Some(published) = item.published {
                out.push_str(&format!(
                    "<published>{}</published>\n",
                    published.to_rfc3339()
                ));
            }
            if let Some(summary) = &item.summary {
                out.push_str(&format!(
                    "<summary type=\"html\">{}</summary>\n",
                    escape(summary)?
                ));
            }
            if let Some(content) = &item.content {
                out.push_str(&format!(
                    "<content type=\"html\">{}</content>\n",
                    escape(content)?
                ));
            }
            if item.author.is_some() || item.author_email.is_some() {
                out.push_str("<author>\n");
                // Atom requires <name> inside <author>: an email-only
                // author uses the email as the name.
                let name = item.author.as_deref().or(item.author_email.as_deref());
                if let Some(name) = name {
                    out.push_str(&format!("<name>{}</name>\n", escape(name)?));
                }
                if let Some(email) = &item.author_email {
                    out.push_str(&format!("<email>{}</email>\n", escape(email)?));
                }
                out.push_str("</author>\n");
            }
            for category in &item.categories {
                out.push_str(&format!("<category term=\"{}\"/>\n", escape(category)?));
            }
            if let Some(enclosure) = &item.enclosure {
                out.push_str(&format!(
                    "<link rel=\"enclosure\" href=\"{}\" length=\"{}\" type=\"{}\"/>\n",
                    escape(&resolve_link(&urls.home, &enclosure.url)?)?,
                    enclosure.length,
                    escape(&enclosure.mime_type)?,
                ));
            }
            out.push_str("</entry>\n");
        }
        out.push_str("</feed>\n");
        check_rendered_size(out)
    }

    /// Render as JSON Feed 1.1.
    pub fn to_json(&self) -> Result<String, FeedError> {
        // An explicit format renders that format; a custom renderer
        // only replaces render()/render_default().
        self.validate()?;
        let urls = self.resolved_urls()?;
        let mut items = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let mut object = json!({
                "id": resolve_id(&urls.home, &item.id)?,
                "title": item.title,
                "url": resolve_link(&urls.home, &item.link)?,
                "date_modified": item.updated.to_rfc3339(),
            });
            if let Some(summary) = &item.summary {
                object["summary"] = json!(summary);
            }
            if let Some(content) = item.content.as_ref().or(item.summary.as_ref()) {
                object["content_html"] = json!(content);
            }
            if let Some(published) = item.published {
                object["date_published"] = json!(published.to_rfc3339());
            }
            if let Some(author) = &item.author {
                object["authors"] = json!([{ "name": author }]);
            }
            if let Some(image) = &item.image {
                object["image"] = json!(resolve_link(&urls.home, image)?);
            }
            if let Some(enclosure) = &item.enclosure {
                object["attachments"] = json!([{
                    "url": resolve_link(&urls.home, &enclosure.url)?,
                    "mime_type": enclosure.mime_type,
                    "size_in_bytes": enclosure.length,
                }]);
            }
            if !item.categories.is_empty() {
                object["tags"] = json!(item.categories);
            }
            items.push(object);
        }
        let mut feed = json!({
            "version": "https://jsonfeed.org/version/1.1",
            "title": self.title,
            "home_page_url": urls.home.as_str(),
            "feed_url": urls.feed.as_str(),
            "items": items,
        });
        if !self.description.is_empty() {
            feed["description"] = json!(self.description);
        }
        if let Some(language) = &self.language {
            feed["language"] = json!(language);
        }
        if let Some(image) = &self.image {
            feed["icon"] = json!(resolve_link(&urls.home, image)?);
        }
        if let Some(favicon) = &self.favicon {
            feed["favicon"] = json!(resolve_link(&urls.home, favicon)?);
        }
        let mut authors: Vec<&str> = Vec::new();
        let mut seen_authors = std::collections::HashSet::new();
        for item in &self.items {
            if let Some(author) = &item.author {
                if seen_authors.insert(author.as_str()) {
                    authors.push(author.as_str());
                }
            }
        }
        if !authors.is_empty() {
            feed["authors"] = json!(authors
                .iter()
                .map(|name| json!({ "name": name }))
                .collect::<Vec<_>>());
        }
        let out = serde_json::to_string_pretty(&feed)
            .map_err(|error| FeedError::Serialization(error.to_string()))?;
        check_rendered_size(out)
    }

    /// Render in the requested format, with its media type. When a
    /// custom renderer is set, it renders instead and the format is
    /// ignored.
    pub fn render(&self, format: FeedFormat) -> Result<(String, &'static str), FeedError> {
        let body = if let Some(renderer) = &self.renderer {
            renderer(self)?
        } else {
            match format {
                FeedFormat::Rss => self.to_rss()?,
                FeedFormat::Atom => self.to_atom()?,
                FeedFormat::Json => self.to_json()?,
            }
        };
        // Belt and braces: the rendered document itself never
        // exceeds the byte bound, whatever path produced it.
        if body.len() > MAX_FEED_BYTES {
            return Err(FeedError::TooLarge(body.len()));
        }
        Ok((body, format.media_type()))
    }

    /// Render in the feed's default format.
    pub fn render_default(&self) -> Result<(String, &'static str), FeedError> {
        self.render(self.default_format())
    }

    /// Render as an HTTP response in the requested format, with the
    /// feed's `content_type` override when set.
    pub fn to_response(&self, format: FeedFormat) -> Result<Response, FeedError> {
        if let Some(content_type) = &self.content_type {
            check_media_type(content_type)?;
        }
        let (body, media_type) = self.render(format)?;
        let content_type = self
            .content_type
            .clone()
            .unwrap_or_else(|| format!("{media_type}; charset=utf-8"));
        Ok(Response::new(body).with_header("content-type", content_type))
    }

    /// Required fields must be present: an empty feed title, item id,
    /// item title, or item link is a data bug, not a feed.
    fn validate(&self) -> Result<(), FeedError> {
        if self.items.len() > MAX_FEED_ITEMS {
            return Err(FeedError::TooManyItems(self.items.len()));
        }
        if self.title.trim().is_empty() {
            return Err(FeedError::MissingField("title"));
        }
        if let Some(language) = &self.language {
            if language.is_empty()
                || !language
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                return Err(FeedError::InvalidField("language"));
            }
        }
        for (field, value) in [
            ("image", &self.image),
            ("favicon", &self.favicon),
            ("stylesheet", &self.stylesheet),
        ] {
            if value.as_deref().is_some_and(|v| v.trim().is_empty()) {
                return Err(FeedError::MissingField(field));
            }
        }
        // Count every string that can be rendered, weighted by XML
        // escape expansion (& -> &amp; is 5x): counting only some
        // fields at raw length let author/enclosure/image fields —
        // or a body of '&' — render far past MAX_FEED_BYTES.
        fn weighted(s: &str) -> usize {
            s.chars()
                .map(|c| match c {
                    '&' => 5,
                    '<' | '>' => 4,
                    '"' | '\'' => 6,
                    c => c.len_utf8(),
                })
                .sum()
        }
        fn weighted_opt(s: &Option<String>) -> usize {
            s.as_deref().map_or(0, weighted)
        }
        let mut total_bytes = weighted(&self.title)
            + weighted(&self.description)
            + weighted(&self.link)
            + weighted_opt(&self.feed_url)
            + weighted_opt(&self.language)
            + weighted_opt(&self.image)
            + weighted_opt(&self.favicon)
            + weighted_opt(&self.copyright)
            + weighted_opt(&self.generator)
            + weighted_opt(&self.stylesheet)
            + weighted_opt(&self.discovery_type)
            + weighted_opt(&self.content_type);
        for item in &self.items {
            if item.id.trim().is_empty() {
                return Err(FeedError::MissingField("item id"));
            }
            if item.title.trim().is_empty() {
                return Err(FeedError::MissingField("item title"));
            }
            if item.link.trim().is_empty() {
                return Err(FeedError::MissingField("item link"));
            }
            total_bytes = total_bytes
                .saturating_add(weighted(&item.id))
                .saturating_add(weighted(&item.title))
                .saturating_add(weighted(&item.link))
                .saturating_add(weighted_opt(&item.summary))
                .saturating_add(weighted_opt(&item.content))
                .saturating_add(weighted_opt(&item.author))
                .saturating_add(weighted_opt(&item.author_email))
                .saturating_add(weighted_opt(&item.image))
                .saturating_add(
                    item.enclosure
                        .as_ref()
                        .map_or(0, |e| weighted(&e.url) + weighted(&e.mime_type)),
                )
                .saturating_add(item.categories.iter().map(|c| weighted(c)).sum::<usize>());
            if total_bytes > MAX_FEED_BYTES {
                return Err(FeedError::TooLarge(total_bytes));
            }
            if item.author.as_deref().is_some_and(|a| a.trim().is_empty()) {
                return Err(FeedError::MissingField("item author"));
            }
            if item.categories.iter().any(|c| c.trim().is_empty()) {
                return Err(FeedError::MissingField("item category"));
            }
            if item.image.as_deref().is_some_and(|v| v.trim().is_empty()) {
                return Err(FeedError::MissingField("item image"));
            }
            if let Some(email) = &item.author_email {
                if email.trim().is_empty()
                    || email.chars().any(|c| c.is_whitespace() || c.is_control())
                {
                    return Err(FeedError::InvalidField("item author email"));
                }
            }
            if let Some(enclosure) = &item.enclosure {
                if enclosure.url.trim().is_empty() {
                    return Err(FeedError::MissingField("enclosure url"));
                }
                check_media_type(&enclosure.mime_type)?;
            }
        }
        Ok(())
    }

    /// Parse and validate the home page and feed URLs. Both must be
    /// absolute HTTP or HTTPS URLs; a relative feed URL resolves against
    /// the home page URL.
    fn resolved_urls(&self) -> Result<ResolvedUrls, FeedError> {
        let home =
            Url::parse(&self.link).map_err(|_| FeedError::InvalidUrl(redact_url(&self.link)))?;
        check_web_url(&home, &self.link)?;
        let feed_raw = self.self_url();
        let feed = match Url::parse(feed_raw) {
            Ok(url) => url,
            Err(_) => home
                .join(feed_raw)
                .map_err(|_| FeedError::InvalidUrl(redact_url(feed_raw)))?,
        };
        check_web_url(&feed, feed_raw)?;
        Ok(ResolvedUrls { home, feed })
    }
}

/// The home page and feed URLs, parsed and validated.
struct ResolvedUrls {
    home: Url,
    feed: Url,
}

/// A URL that will be published in a feed must be HTTP(S) and carry
/// no credentials: `https://user:pass@example.com/` in a feed hands
/// the password to every reader. Errors never echo the credentials.
/// Final rendered-size bound, mirroring `render`: validate counts
/// each field once, but formats repeat fields (summary also as
/// content, authors at feed level, JSON pretty-printing), so only
/// the finished document can be judged exactly.
fn check_rendered_size(body: String) -> Result<String, FeedError> {
    if body.len() > MAX_FEED_BYTES {
        return Err(FeedError::TooLarge(body.len()));
    }
    Ok(body)
}

fn check_web_url(url: &Url, raw: &str) -> Result<(), FeedError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(FeedError::InvalidScheme(redact_url(raw)));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(FeedError::InvalidUrl(format!(
            "{} (URLs with embedded credentials are not published in feeds)",
            redact_url(raw)
        )));
    }
    Ok(())
}

/// Strip any `user:pass@` userinfo from a URL before it reaches an
/// error message or a log line.
fn redact_url(raw: &str) -> String {
    if let Ok(mut url) = Url::parse(raw) {
        if !url.username().is_empty() || url.password().is_some() {
            let _ = url.set_username("");
            let _ = url.set_password(None);
            return url.to_string();
        }
        return raw.to_string();
    }
    // Unparseable: cut anything that looks like userinfo by hand.
    if let Some((scheme, rest)) = raw.split_once("://") {
        if let Some((_, host)) = rest.rsplit_once('@') {
            return format!("{scheme}://{host}");
        }
    }
    // Protocol-relative: `//user:pass@host/path`.
    if let Some(rest) = raw.strip_prefix("//") {
        if let Some((_, host)) = rest.rsplit_once('@') {
            return format!("//{host}");
        }
    }
    raw.to_string()
}

/// A media type override goes into a response header or a discovery
/// tag; control characters (above all CR/LF) are refused.
fn check_media_type(value: &str) -> Result<(), FeedError> {
    if value.trim().is_empty()
        || value
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '<' | '>' | '\\'))
    {
        return Err(FeedError::InvalidMediaType(value.to_string()));
    }
    Ok(())
}

/// Resolve an item id: absolute ids stay unchanged, relative ids
/// resolve against the feed's origin.
fn resolve_id(home: &Url, id: &str) -> Result<String, FeedError> {
    if let Ok(url) = Url::parse(id) {
        // Absolute ids stay unchanged only for schemes that are safe
        // to publish as an identifier. A `javascript:` or `data:` id
        // is not an identifier, it is a payload.
        if matches!(url.scheme(), "http" | "https") {
            check_web_url(&url, id)?;
            return Ok(id.to_string());
        }
        if matches!(url.scheme(), "urn" | "tag") {
            return Ok(id.to_string());
        }
        return Err(FeedError::InvalidScheme(redact_url(id)));
    }
    let origin = home.origin().ascii_serialization();
    let joined = format!("{}/{}", origin, id.trim_start_matches('/'));
    Url::parse(&joined)
        .map(|url| url.to_string())
        .map_err(|_| FeedError::InvalidUrl(redact_url(id)))
}

/// Resolve an item link, enclosure, or image URL: absolute HTTP(S)
/// URLs stay unchanged, relative URLs join against the home page URL.
/// Any other scheme (such as `javascript:` or `ftp:`) is rejected:
/// a feed link a reader turns into a hyperlink must be a web URL.
fn resolve_link(home: &Url, link: &str) -> Result<String, FeedError> {
    if let Ok(url) = Url::parse(link) {
        check_web_url(&url, link)?;
        return Ok(url.to_string());
    }
    let joined = home
        .join(link)
        .map_err(|_| FeedError::InvalidUrl(redact_url(link)))?;
    // A protocol-relative link can smuggle credentials past the
    // absolute-URL check above.
    check_web_url(&joined, link)?;
    Ok(joined.to_string())
}

/// The RSS `<author>` value: `Name <email>`, the name alone, or the
/// email alone, matching the upstream rendering.
fn rss_author(item: &FeedItem) -> String {
    match (&item.author, &item.author_email) {
        (Some(name), Some(email)) => format!("{name} <{email}>"),
        (Some(name), None) => name.clone(),
        (None, Some(email)) => email.clone(),
        (None, None) => String::new(),
    }
}

/// Format a date as RFC 2822 (`Wed, 02 Dec 2026 11:05:38 GMT`) for RSS.
/// RSS needs a four-digit year.
fn rfc2822(when: DateTime<Utc>) -> Result<String, FeedError> {
    if !(1000..=9999).contains(&when.year()) {
        return Err(FeedError::TimestampOutOfRange(when));
    }
    Ok(when.format("%a, %d %b %Y %H:%M:%S GMT").to_string())
}

/// Render discovery links for several feeds, in the order given,
/// without loading entries.
pub fn discovery_links(feeds: &[&Feed]) -> Result<String, FeedError> {
    let mut links = Vec::with_capacity(feeds.len());
    for feed in feeds {
        links.push(feed.discovery_link()?);
    }
    Ok(links.join("\n"))
}

/// A feed output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedFormat {
    Rss,
    Atom,
    Json,
}

impl FeedFormat {
    /// Parse `rss` / `atom` / `json` (case-insensitive); anything else is
    /// RSS, the default.
    pub fn from_name(name: &str) -> Self {
        Self::try_from_name(name).unwrap_or(FeedFormat::Rss)
    }

    /// Parse `rss` / `atom` / `json` (case-insensitive), or `None`
    /// for anything else. Use this where an unknown format is an
    /// error instead of a silent RSS fallback.
    pub fn try_from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "rss" => Some(FeedFormat::Rss),
            "atom" => Some(FeedFormat::Atom),
            "json" => Some(FeedFormat::Json),
            _ => None,
        }
    }

    /// The media type of a response in this format.
    pub fn media_type(&self) -> &'static str {
        match self {
            FeedFormat::Rss => "application/rss+xml",
            FeedFormat::Atom => "application/atom+xml",
            FeedFormat::Json => "application/feed+json",
        }
    }
}

/// Escape text for XML element content and attribute values, rejecting
/// characters XML 1.0 forbids instead of emitting invalid XML.
pub(crate) fn escape(text: &str) -> Result<String, FeedError> {
    for c in text.chars() {
        if is_forbidden_xml_char(c) {
            return Err(FeedError::InvalidXmlCharacter(c));
        }
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    Ok(out)
}

/// XML 1.0 allows tab, newline, and carriage return, U+0020–U+D7FF,
/// U+E000–U+FFFD, and U+10000–U+10FFFF. Everything else is forbidden.
fn is_forbidden_xml_char(c: char) -> bool {
    let n = c as u32;
    !(n == 0x9
        || n == 0xA
        || n == 0xD
        || (0x20..=0xD7FF).contains(&n)
        || (0xE000..=0xFFFD).contains(&n)
        || (0x10000..=0x10FFFF).contains(&n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn sample() -> Feed {
        let at = Utc.with_ymd_and_hms(2026, 12, 2, 11, 5, 38).unwrap();
        Feed::new("My Blog", "Posts & news", "https://example.com")
            .feed_url("https://example.com/feed")
            .language("en-US")
            .copyright("© 2026 Example")
            .generator("rupirate-feed 0.1.0")
            .image("https://example.com/logo.png")
            .item(
                FeedItem::new("1", "Hello <World>", "https://example.com/hello")
                    .summary("First & best")
                    .content("<p>Hello</p>")
                    .author("Taylor")
                    .author_email("taylor@example.com")
                    .category("Rust")
                    .category("News")
                    .enclosure(Enclosure::new(
                        "https://example.com/hello.mp3",
                        "audio/mpeg",
                        1234,
                    ))
                    .image("https://example.com/hello.png")
                    .updated(at)
                    .published(at),
            )
    }

    #[test]
    fn rss_renders_full_feed() {
        let rss = sample().to_rss().unwrap();
        assert!(rss.contains("<title>My Blog</title>"));
        assert!(rss.contains("<description>Posts &amp; news</description>"));
        assert!(rss.contains("<language>en-US</language>"));
        assert!(rss.contains("<pubDate>Wed, 02 Dec 2026 11:05:38 GMT</pubDate>"));
        assert!(rss.contains("<lastBuildDate>Wed, 02 Dec 2026 11:05:38 GMT</lastBuildDate>"));
        assert!(rss.contains("<copyright>© 2026 Example</copyright>"));
        assert!(rss.contains("<generator>rupirate-feed 0.1.0</generator>"));
        assert!(rss.contains("<atom:link href=\"https://example.com/feed\" rel=\"self\" type=\"application/rss+xml\"/>"));
        assert!(rss.contains("<url>https://example.com/logo.png</url>"));
        assert!(rss.contains("<title>Hello &lt;World&gt;</title>"));
        assert!(rss.contains("<description>First &amp; best</description>"));
        assert!(rss.contains("<author>Taylor &lt;taylor@example.com&gt;</author>"));
        assert!(rss.contains("<guid isPermaLink=\"true\">https://example.com/1</guid>"));
        assert!(rss.contains("<category>Rust</category>"));
        assert!(rss.contains("<category>News</category>"));
        assert!(rss.contains("<enclosure url=\"https://example.com/hello.mp3\" length=\"1234\" type=\"audio/mpeg\"/>"));
    }

    #[test]
    fn rss_description_falls_back_to_content() {
        let feed = Feed::new("Blog", "d", "https://example.com")
            .item(FeedItem::new("1", "Hi", "https://example.com/hi").content("<p>Body</p>"));
        assert!(feed
            .to_rss()
            .unwrap()
            .contains("<description>&lt;p&gt;Body&lt;/p&gt;</description>"));
    }

    #[test]
    fn atom_renders_entries() {
        let atom = sample().to_atom().unwrap();
        assert!(atom.contains("<feed xmlns=\"http://www.w3.org/2005/Atom\" xml:lang=\"en-US\">"));
        assert!(atom.contains("<subtitle>Posts &amp; news</subtitle>"));
        assert!(atom.contains("<link rel=\"self\" href=\"https://example.com/feed\"/>"));
        assert!(atom.contains("<link rel=\"alternate\" href=\"https://example.com/\"/>"));
        assert!(atom.contains("<id>https://example.com/feed</id>"));
        assert!(atom.contains("<updated>2026-12-02T11:05:38+00:00</updated>"));
        assert!(atom.contains("<rights>© 2026 Example</rights>"));
        assert!(atom.contains("<logo>https://example.com/logo.png</logo>"));
        assert!(atom.contains("<content type=\"html\">&lt;p&gt;Hello&lt;/p&gt;</content>"));
        assert!(atom.contains("<summary type=\"html\">First &amp; best</summary>"));
        assert!(atom.contains("<name>Taylor</name>"));
        assert!(atom.contains("<email>taylor@example.com</email>"));
        assert!(atom.contains("<category term=\"Rust\"/>"));
        assert!(atom.contains("<link rel=\"enclosure\" href=\"https://example.com/hello.mp3\" length=\"1234\" type=\"audio/mpeg\"/>"));
        assert!(atom.contains("<id>https://example.com/1</id>"));
    }

    #[test]
    fn atom_empty_feed_needs_explicit_updated() {
        let feed = Feed::new("Blog", "d", "https://example.com");
        assert_eq!(feed.to_atom().unwrap_err(), FeedError::MissingUpdated);
        let at = Utc.with_ymd_and_hms(2026, 12, 2, 11, 5, 38).unwrap();
        let feed = Feed::new("Blog", "d", "https://example.com").updated(at);
        let atom = feed.to_atom().unwrap();
        assert!(atom.contains("<updated>2026-12-02T11:05:38+00:00</updated>"));
    }

    #[test]
    fn atom_uses_latest_item_even_with_explicit_updated() {
        let at = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        let later = Utc.with_ymd_and_hms(2026, 12, 2, 11, 5, 38).unwrap();
        let feed = Feed::new("Blog", "d", "https://example.com")
            .updated(at)
            .item(FeedItem::new("1", "Hi", "https://example.com/hi").updated(later));
        assert!(feed
            .to_atom()
            .unwrap()
            .contains("<updated>2026-12-02T11:05:38+00:00</updated>"));
    }

    #[test]
    fn json_feed_parses_back() {
        let parsed: serde_json::Value = serde_json::from_str(&sample().to_json().unwrap()).unwrap();
        assert_eq!(parsed["version"], "https://jsonfeed.org/version/1.1");
        assert_eq!(parsed["home_page_url"], "https://example.com/");
        assert_eq!(parsed["feed_url"], "https://example.com/feed");
        assert_eq!(parsed["language"], "en-US");
        assert_eq!(parsed["icon"], "https://example.com/logo.png");
        assert_eq!(parsed["authors"][0]["name"], "Taylor");
        assert_eq!(parsed["items"][0]["id"], "https://example.com/1");
        assert_eq!(parsed["items"][0]["title"], "Hello <World>");
        assert_eq!(parsed["items"][0]["content_html"], "<p>Hello</p>");
        assert_eq!(parsed["items"][0]["summary"], "First & best");
        assert_eq!(parsed["items"][0]["authors"][0]["name"], "Taylor");
        assert_eq!(parsed["items"][0]["image"], "https://example.com/hello.png");
        assert_eq!(
            parsed["items"][0]["attachments"][0]["mime_type"],
            "audio/mpeg"
        );
        assert_eq!(parsed["items"][0]["attachments"][0]["size_in_bytes"], 1234);
        assert_eq!(
            parsed["items"][0]["tags"],
            serde_json::json!(["Rust", "News"])
        );
    }

    #[test]
    fn relative_ids_and_links_resolve() {
        let feed = Feed::new("Blog", "d", "https://example.com/blog/").item(
            FeedItem::new("42", "Hi", "post/42")
                .updated(Utc.with_ymd_and_hms(2026, 12, 2, 11, 5, 38).unwrap()),
        );
        let atom = feed.to_atom().unwrap();
        assert!(atom.contains("<id>https://example.com/42</id>"));
        assert!(
            atom.contains("<link rel=\"alternate\" href=\"https://example.com/blog/post/42\"/>")
        );
        let rss = feed.to_rss().unwrap();
        assert!(rss.contains("<guid isPermaLink=\"true\">https://example.com/42</guid>"));
    }

    #[test]
    fn absolute_and_urn_ids_stay_unchanged() {
        let feed = Feed::new("Blog", "d", "https://example.com").item(
            FeedItem::new("urn:post:42", "Hi", "https://example.com/hi")
                .updated(Utc.with_ymd_and_hms(2026, 12, 2, 11, 5, 38).unwrap()),
        );
        let atom = feed.to_atom().unwrap();
        assert!(atom.contains("<id>urn:post:42</id>"));
        let rss = feed.to_rss().unwrap();
        assert!(rss.contains("<guid isPermaLink=\"false\">urn:post:42</guid>"));
    }

    #[test]
    fn ids_with_spaces_are_percent_encoded() {
        let feed = Feed::new("Blog", "d", "https://example.com").item(FeedItem::new(
            "my post",
            "Hi",
            "https://example.com/hi",
        ));
        assert!(feed
            .to_atom()
            .unwrap()
            .contains("<id>https://example.com/my%20post</id>"));
    }

    #[test]
    fn non_web_item_links_are_rejected() {
        for bad in [
            "javascript:alert(1)",
            "ftp://example.com/x.mp3",
            "data:text/html,<b>x</b>",
        ] {
            let feed =
                Feed::new("Blog", "d", "https://example.com").item(FeedItem::new("1", "Hi", bad));
            assert!(
                matches!(feed.to_rss().unwrap_err(), FeedError::InvalidScheme(_)),
                "{bad} should be rejected"
            );
        }
    }

    #[test]
    fn empty_rss_and_json_feeds_render() {
        let feed = Feed::new("Blog", "d", "https://example.com");
        let rss = feed.to_rss().unwrap();
        assert!(rss.contains("<channel>"));
        assert!(!rss.contains("<pubDate>"));
        let parsed: serde_json::Value = serde_json::from_str(&feed.to_json().unwrap()).unwrap();
        assert_eq!(parsed["items"], serde_json::json!([]));
    }

    #[test]
    fn invalid_urls_are_errors_not_silent_garbage() {
        let feed = Feed::new("Blog", "d", "not a url");
        assert_eq!(
            feed.to_rss().unwrap_err(),
            FeedError::InvalidUrl("not a url".to_string())
        );
        let feed = Feed::new("Blog", "d", "ftp://example.com");
        assert_eq!(
            feed.to_rss().unwrap_err(),
            FeedError::InvalidScheme("ftp://example.com".to_string())
        );
        let feed = Feed::new("Blog", "d", "javascript:alert(1)");
        assert!(matches!(
            feed.to_rss().unwrap_err(),
            FeedError::InvalidScheme(_)
        ));
    }

    #[test]
    fn forbidden_xml_characters_are_rejected() {
        let feed = Feed::new("T\x01tle", "d", "https://example.com");
        assert_eq!(
            feed.to_rss().unwrap_err(),
            FeedError::InvalidXmlCharacter('\u{1}')
        );
        let feed = Feed::new("Blog", "d", "https://example.com").item(FeedItem::new(
            "1",
            "Hi\u{0}",
            "https://example.com/hi",
        ));
        assert_eq!(
            feed.to_atom().unwrap_err(),
            FeedError::InvalidXmlCharacter('\u{0}')
        );
        // Tab, newline, and carriage return are allowed in XML 1.0.
        let feed = Feed::new("A\tB\nC", "d", "https://example.com");
        assert!(feed.to_rss().is_ok());
    }

    #[test]
    fn rss_rejects_dates_without_a_four_digit_year() {
        let at = Utc.with_ymd_and_hms(999, 1, 1, 0, 0, 0).unwrap();
        let feed = Feed::new("Blog", "d", "https://example.com")
            .item(FeedItem::new("1", "Hi", "https://example.com/hi").updated(at));
        assert_eq!(
            feed.to_rss().unwrap_err(),
            FeedError::TimestampOutOfRange(at)
        );
        // Atom and JSON use RFC 3339, so the same date renders fine.
        assert!(feed.to_atom().is_ok());
        assert!(feed.to_json().is_ok());
    }

    #[test]
    fn discovery_links_render_in_order() {
        let rss = Feed::new("Blog", "d", "https://example.com")
            .feed_url("https://example.com/feed")
            .format(FeedFormat::Rss);
        let json = Feed::new("Blog JSON", "d", "https://example.com")
            .feed_url("https://example.com/feed.json")
            .format(FeedFormat::Json);
        let links = discovery_links(&[&rss, &json]).unwrap();
        assert!(links.contains("<link rel=\"alternate\" type=\"application/rss+xml\" title=\"Blog\" href=\"https://example.com/feed\">"));
        assert!(links.contains("<link rel=\"alternate\" type=\"application/feed+json\" title=\"Blog JSON\" href=\"https://example.com/feed.json\">"));
        assert!(links.find("rss+xml").unwrap() < links.find("feed+json").unwrap());
    }

    #[test]
    fn discovery_type_override_is_used() {
        let feed =
            Feed::new("Blog", "d", "https://example.com").discovery_type("application/rss+xml");
        assert_eq!(feed.discovery_media_type(), "application/rss+xml");
    }

    #[test]
    fn custom_renderer_replaces_built_in_serializers() {
        let feed = Feed::new("Blog", "d", "https://example.com")
            .renderer(|feed| Ok(format!("<custom>{}</custom>", feed.title)));
        let (body, media_type) = feed.render(FeedFormat::Atom).unwrap();
        assert_eq!(body, "<custom>Blog</custom>");
        assert_eq!(media_type, "application/atom+xml");
    }

    #[test]
    fn feedable_models_convert_to_items() {
        struct Post {
            slug: String,
            title: String,
        }
        impl Feedable for Post {
            fn into_feed_item(self) -> FeedItem {
                FeedItem::new(
                    self.slug.clone(),
                    self.title,
                    format!("/posts/{}", self.slug),
                )
            }
        }
        let feed = Feed::new("Blog", "d", "https://example.com").items_from(vec![Post {
            slug: "hello".to_string(),
            title: "Hello".to_string(),
        }]);
        assert_eq!(feed.items.len(), 1);
        assert_eq!(feed.items[0].id, "hello");
    }

    #[test]
    fn stylesheet_instruction_is_rendered_for_xml_only() {
        let feed = Feed::new("Blog", "d", "https://example.com")
            .stylesheet("/feed.xsl")
            .item(FeedItem::new("1", "Hi", "https://example.com/hi"));
        let rss = feed.to_rss().unwrap();
        assert!(rss.contains(
            "<?xml-stylesheet href=\"https://example.com/feed.xsl\" type=\"text/xsl\"?>"
        ));
        let atom = feed.to_atom().unwrap();
        assert!(atom.contains(
            "<?xml-stylesheet href=\"https://example.com/feed.xsl\" type=\"text/xsl\"?>"
        ));
        let json = feed.to_json().unwrap();
        assert!(!json.contains("xml-stylesheet"));
    }

    #[test]
    fn format_names_and_media_types() {
        assert_eq!(FeedFormat::from_name("atom"), FeedFormat::Atom);
        assert_eq!(FeedFormat::from_name("JSON"), FeedFormat::Json);
        assert_eq!(FeedFormat::from_name("rss"), FeedFormat::Rss);
        assert_eq!(FeedFormat::from_name("other"), FeedFormat::Rss);
        assert_eq!(FeedFormat::Rss.media_type(), "application/rss+xml");
        assert_eq!(FeedFormat::Atom.media_type(), "application/atom+xml");
        assert_eq!(FeedFormat::Json.media_type(), "application/feed+json");
    }

    #[test]
    fn render_default_uses_the_feed_format() {
        let feed = Feed::new("Blog", "d", "https://example.com")
            .format(FeedFormat::Json)
            .item(FeedItem::new("1", "Hi", "https://example.com/hi"));
        let (body, media_type) = feed.render_default().unwrap();
        assert_eq!(media_type, "application/feed+json");
        assert!(body.contains("\"version\": \"https://jsonfeed.org/version/1.1\""));
    }

    #[test]
    fn credential_urls_are_refused_and_never_echoed() {
        let feed = Feed::new("Blog", "Posts", "https://user:s3cret@example.com");
        let err = feed.to_rss().unwrap_err();
        assert!(!err.to_string().contains("s3cret"), "got: {err}");
        let item_link = Feed::new("Blog", "Posts", "https://example.com").item(FeedItem::new(
            "1",
            "Hi",
            "https://user:s3cret@example.com/hi",
        ));
        let err = item_link.to_json().unwrap_err();
        assert!(!err.to_string().contains("s3cret"), "got: {err}");
    }

    #[test]
    fn dangerous_id_schemes_are_refused_but_urn_ids_pass() {
        let bad = Feed::new("Blog", "Posts", "https://example.com").item(FeedItem::new(
            "javascript:alert(1)",
            "Hi",
            "https://example.com/hi",
        ));
        assert!(matches!(
            bad.to_rss().unwrap_err(),
            FeedError::InvalidScheme(_)
        ));
        let urn = Feed::new("Blog", "Posts", "https://example.com").item(FeedItem::new(
            "urn:post:42",
            "Hi",
            "https://example.com/hi",
        ));
        assert!(urn.to_rss().unwrap().contains("urn:post:42"));
    }

    #[test]
    fn empty_required_fields_fail_rendering() {
        assert!(matches!(
            Feed::new("", "Posts", "https://example.com")
                .to_rss()
                .unwrap_err(),
            FeedError::MissingField("title")
        ));
        let no_id = Feed::new("Blog", "Posts", "https://example.com").item(FeedItem::new(
            "",
            "Hi",
            "https://example.com/hi",
        ));
        assert!(matches!(
            no_id.to_atom().unwrap_err(),
            FeedError::MissingField("item id")
        ));
    }

    #[test]
    fn explicit_format_methods_ignore_the_custom_renderer() {
        let feed = Feed::new("Blog", "Posts", "https://example.com")
            .renderer(|_| Ok("custom".to_string()));
        assert!(feed.to_rss().unwrap().contains("<rss"));
        assert_eq!(feed.render(FeedFormat::Rss).unwrap().0, "custom");
    }

    #[test]
    fn media_type_override_with_crlf_is_refused() {
        let feed = Feed::new("Blog", "Posts", "https://example.com")
            .content_type("text/html\r\nX-Injected: 1");
        assert!(matches!(
            feed.to_response(FeedFormat::Rss).unwrap_err(),
            FeedError::InvalidMediaType(_)
        ));
    }

    #[test]
    fn try_from_name_rejects_unknown_formats() {
        assert_eq!(FeedFormat::try_from_name(" Atom "), Some(FeedFormat::Atom));
        assert_eq!(FeedFormat::try_from_name("xml"), None);
        assert_eq!(FeedFormat::from_name("xml"), FeedFormat::Rss);
    }
    #[test]
    fn too_many_items_fail_rendering() {
        let mut feed = Feed::new("Blog", "Posts", "https://example.com");
        for i in 0..=MAX_FEED_ITEMS {
            feed.items
                .push(FeedItem::new(i.to_string(), "Hi", "https://example.com/hi"));
        }
        assert_eq!(
            feed.to_rss().unwrap_err(),
            FeedError::TooManyItems(MAX_FEED_ITEMS + 1)
        );
    }

    #[test]
    fn atom_email_only_author_still_has_a_name() {
        let feed = Feed::new("Blog", "Posts", "https://example.com").item(
            FeedItem::new("1", "Hi", "https://example.com/hi").author_email("taylor@example.com"),
        );
        let atom = feed.to_atom().unwrap();
        assert!(atom.contains("<name>taylor@example.com</name>"), "{atom}");
    }

    #[test]
    fn author_email_and_enclosure_mime_are_validated() {
        let bad_email = Feed::new("Blog", "Posts", "https://example.com").item(
            FeedItem::new("1", "Hi", "https://example.com/hi")
                .author_email("a@example.com\r\nBcc: x@example.com"),
        );
        assert!(matches!(
            bad_email.to_rss().unwrap_err(),
            FeedError::InvalidField("item author email")
        ));
        let bad_mime = Feed::new("Blog", "Posts", "https://example.com").item(
            FeedItem::new("1", "Hi", "https://example.com/hi").enclosure(Enclosure::new(
                "https://example.com/a.mp3",
                "audio/mpeg\" onload=\"x",
                1,
            )),
        );
        assert!(matches!(
            bad_mime.to_atom().unwrap_err(),
            FeedError::InvalidMediaType(_)
        ));
    }
    #[test]
    fn protocol_relative_links_cannot_smuggle_credentials() {
        let feed = Feed::new("Blog", "Posts", "https://example.com").item(FeedItem::new(
            "1",
            "Hi",
            "//user:secret@evil.example/hi",
        ));
        let err = feed.to_rss().unwrap_err();
        assert!(!err.to_string().contains("secret"), "got: {err}");
    }

    #[test]
    fn empty_optional_fields_are_refused_not_resolved_to_home() {
        let feed = Feed::new("Blog", "Posts", "https://example.com").image("");
        assert_eq!(feed.to_rss().unwrap_err(), FeedError::MissingField("image"));
        let feed = Feed::new("Blog", "Posts", "https://example.com").item(
            FeedItem::new("1", "Hi", "https://example.com/hi").enclosure(Enclosure::new(
                "",
                "audio/mpeg",
                1,
            )),
        );
        assert_eq!(
            feed.to_rss().unwrap_err(),
            FeedError::MissingField("enclosure url")
        );
        let feed = Feed::new("Blog", "Posts", "https://example.com").language("en US");
        assert_eq!(
            feed.to_atom().unwrap_err(),
            FeedError::InvalidField("language")
        );
    }
}
