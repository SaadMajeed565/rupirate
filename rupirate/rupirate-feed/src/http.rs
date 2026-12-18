//! The `GET /feed/{name}` handler.

use laravel::container::Inject;
use laravel::http::{Query, Response};
use laravel::routing::Params;

use crate::config::FeedConfig;
use crate::feed::FeedFormat;
use crate::registry::FeedRegistry;

/// `?format=rss|atom|json` on the feed URL.
#[laravel::query]
#[derive(Debug)]
pub struct FeedQuery {
    pub format: Option<String>,
}

/// Render a registered feed, or 404 when the name isn't registered.
///
/// The format comes from `?format=` first, then the feed's own
/// [`FeedFormat`], then the `FEED_DEFAULT_FORMAT` config value. A
/// builder error keeps its status; a rendering error becomes a 500.
pub async fn show_feed(
    Params(name): Params<String>,
    Query(query): Query<FeedQuery>,
    registry: Inject<FeedRegistry>,
    config: Inject<FeedConfig>,
) -> laravel::Result<Response> {
    // An unknown ?format= is a client error, not a silent RSS feed
    // the reader then mis-parses. Checked before building, so a bad
    // request never runs the loader. The config default keeps its
    // documented RSS fallback.
    let requested = match query.format.as_deref() {
        Some(name) => match FeedFormat::try_from_name(name) {
            Some(format) => Some(format),
            None => laravel::abort!(400, "Unknown feed format. Use rss, atom, or json."),
        },
        None => None,
    };
    let Some(built) = registry.build(&name).await else {
        laravel::abort!(404, "Feed not found.");
    };
    let feed = built?;
    let format = requested
        .or(feed.format)
        .unwrap_or_else(|| FeedFormat::from_name(&config.default_format));
    feed.to_response(format)
        .map_err(|error| laravel::Error::new(500, error))
}
