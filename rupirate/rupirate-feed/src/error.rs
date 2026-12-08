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
        }
    }
}

impl std::error::Error for FeedError {}
