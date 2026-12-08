use laravel::container::Inject;
use laravel::http::Response;

use crate::sitemap::{Sitemap, SitemapIndex};

/// Serve the sitemap as XML. A sitemap that cannot be rendered (an
/// empty `loc`, a video without content or player location, an invalid
/// option name) answers 500.
pub async fn index(sitemap: Inject<Sitemap>) -> Response {
    match sitemap.to_xml() {
        Ok(xml) => Response::new(xml).with_header("content-type", "application/xml"),
        Err(error) => Response::new(format!("sitemap could not be rendered: {error}"))
            .with_status(500)
            .with_header("content-type", "text/plain"),
    }
}

/// Serve the sitemap index as XML (only routed when
/// `SITEMAP_SERVE_INDEX` is true).
pub async fn index_of_indexes(sitemap_index: Inject<SitemapIndex>) -> Response {
    match sitemap_index.to_xml() {
        Ok(xml) => Response::new(xml).with_header("content-type", "application/xml"),
        Err(error) => Response::new(format!("sitemap index could not be rendered: {error}"))
            .with_status(500)
            .with_header("content-type", "text/plain"),
    }
}
