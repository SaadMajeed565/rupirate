//! Feed — RSS, Atom, and JSON feeds.
//!
//! Build a `Feed` from items and render it as RSS 2.0, Atom 1.0, or
//! JSON Feed 1.1, in the shape of Spatie Feed. Named feeds registered
//! on the `FeedRegistry` are served at `GET /feed/{name}`.

pub mod config;
pub mod error;
pub mod feed;
pub mod http;
pub mod provider;
pub mod registry;

pub use config::FeedConfig;
pub use error::FeedError;
pub use feed::{
    discovery_links, Enclosure, Feed, FeedFormat, FeedItem, FeedRenderer, Feedable, MAX_FEED_BYTES,
    MAX_FEED_ITEMS,
};
pub use provider::FeedServiceProvider;
pub use registry::FeedRegistry;
