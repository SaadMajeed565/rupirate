//! Rendering or feed URL errors.
//!
//! Rendering never silently drops bad data: an invalid URL, a forbidden
//! XML character, or a missing timestamp for an empty Atom feed is an
//! error the caller sees, not an empty feed.

use std::fmt;

use chrono::{DateTime, Utc};

/// An error from building or rendering a feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedError {
    /// A URL could not be parsed (`https://example.com/feed` is expected).
    InvalidUrl(String),
    /// A feed or home page URL uses a scheme other than HTTP or HTTPS.
    InvalidScheme(String),
    /// An Atom feed has no items and no explicit `updated` timestamp.
    /// Atom requires `<updated>` on every feed.
    MissingUpdated,
    /// A character that XML 1.0 forbids (a control character other than
    /// tab, newline, or carriage return, or U+FFFE / U+FFFF).
    InvalidXmlCharacter(char),
    /// A date outside the range RSS can express (a four-digit year).
    TimestampOutOfRange(DateTime<Utc>),
    /// Serializing the JSON feed failed.
    Serialization(String),
    /// A required field (feed title, item id, item title, item link)
    /// is empty.
    MissingField(&'static str),
    /// A `content_type` or `discovery_type` override contains control
    /// characters, which would break the response header or the
    /// discovery tag.
    InvalidMediaType(String),
    /// More items than [`crate::feed::MAX_FEED_ITEMS`]: rendering is
    /// refused instead of building an unbounded document.
    TooManyItems(usize),
    /// More text than [`crate::feed::MAX_FEED_BYTES`]: rendering is
    /// refused instead of building an unbounded document.
    TooLarge(usize),
    /// A field holds a value that cannot be published as-is (an
    /// author email with whitespace or control characters).
    InvalidField(&'static str),
}

impl fmt::Display for FeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FeedError::InvalidUrl(url) => write!(f, "invalid feed URL: {url}"),
            FeedError::InvalidScheme(url) => {
                write!(f, "feed URL must use http or https: {url}")
            }
            FeedError::MissingUpdated => write!(
                f,
                "an Atom feed with no items needs an explicit updated timestamp"
            ),
            FeedError::InvalidXmlCharacter(c) => {
                write!(f, "character U+{:04X} is not allowed in XML 1.0", *c as u32)
            }
            FeedError::TimestampOutOfRange(when) => {
                write!(f, "date {when} is outside the range RSS can express")
            }
            FeedError::Serialization(message) => {
                write!(f, "could not serialize the JSON feed: {message}")
            }
            FeedError::MissingField(field) => write!(f, "feed {field} must not be empty"),
            FeedError::InvalidMediaType(value) => {
                write!(f, "invalid media type override: {value:?}")
            }
            FeedError::TooManyItems(count) => write!(
                f,
                "feed has {count} items, over the {} item rendering limit; limit items in your loader",
                crate::feed::MAX_FEED_ITEMS
            ),
            FeedError::TooLarge(bytes) => write!(
                f,
                "feed holds {bytes} bytes of text, over the {} byte rendering limit; trim items in your loader",
                crate::feed::MAX_FEED_BYTES
            ),
            FeedError::InvalidField(field) => {
                write!(f, "feed {field} holds an invalid value")
            }
        }
    }
}

impl std::error::Error for FeedError {}
