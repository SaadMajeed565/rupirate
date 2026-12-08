//! Tags attached to a sitemap URL: alternate language versions, Google
//! image / video / news extensions, and custom tags.
//!
//! The shapes mirror Spatie `spatie/laravel-sitemap`'s `Tags\Alternate`,
//! `Tags\Image`, `Tags\Video`, and `Tags\News` classes, including the
//! option-name constants. Rendering lives in [`crate::sitemap`].

/// Is `name` a safe XML element name for a video/news option or a custom
/// tag? Spatie renders option keys verbatim as `<video:{key}>` /
/// `<news:{key}>`, so an unsafe key would produce unparseable XML. A
/// safe name starts with an ASCII letter or `_`, continues with ASCII
/// letters, digits, `_`, `-`, or `.`, and does not start with `xml` in
/// any case (reserved by the XML spec).
pub fn is_safe_xml_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 128 {
        return false;
    }
    if name.to_ascii_lowercase().starts_with("xml") {
        return false;
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap_or('\0');
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// Is `c` allowed in XML 1.0 character data? The valid ranges are
/// `0x9 | 0xA | 0xD | 0x20-0xD7FF | 0xE000-0xFFFD | 0x10000-0x10FFFF`.
/// Everything else (control characters, `0xFFFE`, `0xFFFF`, surrogates)
/// makes a document unparseable.
pub fn is_valid_xml_char(c: char) -> bool {
    matches!(c, '\u{9}' | '\u{A}' | '\u{D}' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// An alternate language version of a page (`<xhtml:link rel="alternate"
///
/// hreflang="..." href="..." />`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alternate {
    /// URL of the alternate version.
    pub url: String,
    /// Locale code, e.g. `nl`, `fr`, `x-default`.
    pub locale: String,
}

impl Alternate {
    /// An alternate version at `url` for `locale`.
    pub fn new(url: impl Into<String>, locale: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            locale: locale.into(),
        }
    }
}

/// Google image extension metadata (`<image:image>`).
///
/// Only `loc` is required; every other field is omitted when empty,
/// matching Spatie's Blade template.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// URL of the image (required).
    pub loc: String,
    /// Caption of the image.
    pub caption: Option<String>,
    /// Geographic location of the image.
    pub geo_location: Option<String>,
    /// Title of the image.
    pub title: Option<String>,
    /// License URL of the image.
    pub license: Option<String>,
}

impl Image {
    /// An image at `loc` with no optional fields set.
    pub fn new(loc: impl Into<String>) -> Self {
        Self {
            loc: loc.into(),
            ..Default::default()
        }
    }

    /// Caption of the image.
    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    /// Geographic location of the image.
    pub fn geo_location(mut self, geo_location: impl Into<String>) -> Self {
        self.geo_location = Some(geo_location.into());
        self
    }

    /// Title of the image.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// License URL of the image.
    pub fn license(mut self, license: impl Into<String>) -> Self {
        self.license = Some(license.into());
        self
    }
}

/// Google video extension metadata (`<video:video>`).
///
/// Spatie requires either a content location or a player location;
/// rendering fails with [`crate::SitemapError::InvalidVideo`] when
/// neither is set. Tags are capped at 32, like Spatie's
/// `array_slice($tags, 0, 32)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Video {
    /// URL of the video thumbnail image (required).
    pub thumbnail_loc: String,
    /// Title of the video (required).
    pub title: String,
    /// Description of the video (required).
    pub description: String,
    /// URL of the video content (e.g. an MP4 file).
    pub content_loc: Option<String>,
    /// URL of the video player page.
    pub player_loc: Option<String>,
    /// Plain options rendered as `<video:{name}>{value}</video:{name}>`,
    /// e.g. `family_friendly`, `live`, `duration`, `rating`.
    pub options: Vec<(String, String)>,
    /// Options rendered with `relationship="allow"`, e.g. `platform`,
    /// `restriction`.
    pub allow: Vec<(String, String)>,
    /// Options rendered with `relationship="deny"`, e.g. `platform`,
    /// `restriction`.
    pub deny: Vec<(String, String)>,
    /// Free-form tags for the video (at most 32 kept).
    pub tags: Vec<String>,
}

/// `yes` value for video options such as `family_friendly` and `live`.
pub const VIDEO_OPTION_YES: &str = "yes";
/// `no` value for video options such as `family_friendly` and `live`.
pub const VIDEO_OPTION_NO: &str = "no";
/// `web` platform for video `platform` allow/deny options.
pub const VIDEO_PLATFORM_WEB: &str = "web";
/// `mobile` platform for video `platform` allow/deny options.
pub const VIDEO_PLATFORM_MOBILE: &str = "mobile";
/// `tv` platform for video `platform` allow/deny options.
pub const VIDEO_PLATFORM_TV: &str = "tv";

impl Video {
    /// A video with the three required fields. Set a content location
    /// or a player location before rendering.
    pub fn new(
        thumbnail_loc: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            thumbnail_loc: thumbnail_loc.into(),
            title: title.into(),
            description: description.into(),
            ..Default::default()
        }
    }

    /// URL of the video content (e.g. an MP4 file).
    pub fn content_loc(mut self, content_loc: impl Into<String>) -> Self {
        self.content_loc = Some(content_loc.into());
        self
    }

    /// URL of the video player page.
    pub fn player_loc(mut self, player_loc: impl Into<String>) -> Self {
        self.player_loc = Some(player_loc.into());
        self
    }

    /// A plain option, e.g. `.option("family_friendly",
    /// VIDEO_OPTION_YES)` or `.option("duration", "120")`.
    pub fn option(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.options.push((name.into(), value.into()));
        self
    }

    /// An allow option, rendered with `relationship="allow"`, e.g.
    /// `.allow("platform", VIDEO_PLATFORM_MOBILE)`.
    pub fn allow(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.allow.push((name.into(), value.into()));
        self
    }

    /// A deny option, rendered with `relationship="deny"`, e.g.
    /// `.deny("restriction", "CA")`.
    pub fn deny(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.deny.push((name.into(), value.into()));
        self
    }

    /// A free-form tag. Only the first 32 tags are kept.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        if self.tags.len() < 32 {
            self.tags.push(tag.into());
        }
        self
    }
}

/// Google News extension metadata (`<news:news>`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    /// Name of the news publication (required).
    pub name: String,
    /// Language of the publication, e.g. `en` (required).
    pub language: String,
    /// Title of the article (required).
    pub title: String,
    /// Publication date, W3C datetime (`2026-12-01T10:00:00+00:00`) or
    /// plain date (`2026-12-01`).
    pub publication_date: String,
    /// Plain options rendered as `<news:{name}>{value}</news:{name}>`,
    /// e.g. `access`, `genres`, `keywords`, `stock_tickers`.
    pub options: Vec<(String, String)>,
}

/// `Subscription` value for the news `access` option.
pub const NEWS_ACCESS_SUBSCRIPTION: &str = "Subscription";
/// `Registration` value for the news `access` option.
pub const NEWS_ACCESS_REGISTRATION: &str = "Registration";
/// `PressRelease` value for the news `genres` option.
pub const NEWS_GENRE_PRESS_RELEASE: &str = "PressRelease";
/// `Satire` value for the news `genres` option.
pub const NEWS_GENRE_SATIRE: &str = "Satire";
/// `Blog` value for the news `genres` option.
pub const NEWS_GENRE_BLOG: &str = "Blog";
/// `OpEd` value for the news `genres` option.
pub const NEWS_GENRE_OP_ED: &str = "OpEd";
/// `Opinion` value for the news `genres` option.
pub const NEWS_GENRE_OPINION: &str = "Opinion";
/// `UserGenerated` value for the news `genres` option.
pub const NEWS_GENRE_USER_GENERATED: &str = "UserGenerated";

impl News {
    /// A news entry with the four required fields.
    pub fn new(
        name: impl Into<String>,
        language: impl Into<String>,
        title: impl Into<String>,
        publication_date: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            language: language.into(),
            title: title.into(),
            publication_date: publication_date.into(),
            ..Default::default()
        }
    }

    /// A plain option, e.g. `.option("access",
    /// NEWS_ACCESS_SUBSCRIPTION)` or `.option("genres",
    /// NEWS_GENRE_BLOG)`.
    pub fn option(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.options.push((name.into(), value.into()));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_name_validation() {
        assert!(is_safe_xml_name("family_friendly"));
        assert!(is_safe_xml_name("tag-name"));
        assert!(is_safe_xml_name("a.b"));
        assert!(!is_safe_xml_name(""));
        assert!(!is_safe_xml_name("1abc"));
        assert!(!is_safe_xml_name("a b"));
        assert!(!is_safe_xml_name("a<b"));
        assert!(!is_safe_xml_name("xmlfoo"));
        assert!(!is_safe_xml_name("XMLNS"));
        assert!(!is_safe_xml_name("a:b"));
    }

    #[test]
    fn xml_char_validation() {
        assert!(is_valid_xml_char('a'));
        assert!(is_valid_xml_char('\u{9}'));
        assert!(is_valid_xml_char('\u{1F600}'));
        assert!(!is_valid_xml_char('\u{0}'));
        assert!(!is_valid_xml_char('\u{1}'));
        assert!(!is_valid_xml_char('\u{8}'));
        assert!(!is_valid_xml_char('\u{B}'));
        assert!(!is_valid_xml_char('\u{FFFE}'));
        assert!(!is_valid_xml_char('\u{FFFF}'));
    }

    #[test]
    fn video_tags_are_capped_at_32() {
        let mut video = Video::new("https://example.com/t.jpg", "T", "D")
            .content_loc("https://example.com/v.mp4");
        for i in 0..40 {
            video = video.tag(format!("tag{i}"));
        }
        assert_eq!(video.tags.len(), 32);
    }
}
