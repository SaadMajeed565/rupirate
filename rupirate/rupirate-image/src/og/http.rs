//! The `GET /og-image/{file}` route: serve a cached OG image.
//!
//! The filename is `<sha256>.<ext>` — the same name
//! [`OgImage::cache_file_name`] produces. The handler only ever serves files
//! whose name matches that shape, so a request cannot walk out of the cache
//! directory (`..`, `/`, and any other extension 404). A missing image is
//! regenerated from the `<hash>.json` spec written next to it by
//! [`OgImage::generate_cached`], exactly like upstream generates lazily on
//! the first crawler request; with no spec either, the route 404s.

use laravel::container::Inject;
use laravel::http::Response;
use laravel::routing::Params;

use super::config::OgImageConfig;
use super::{OgImage, OgImageSpec};
use crate::Format;

/// Largest cached file the route will read into memory (64 MiB). A real
/// render is bounded by the 4096px canvas cap, so anything larger was not
/// produced by this package.
const MAX_SERVED_BYTES: u64 = 64 * 1024 * 1024;

/// Serve a cached OG image, regenerating it from its spec when the image
/// file itself is gone. Responses carry a one-year immutable cache header:
/// the filename is a content hash, so new content always gets a new URL.
pub async fn show_og_image(
    Params(file): Params<String>,
    config: Inject<OgImageConfig>,
) -> laravel::Result<Response> {
    let Some((hash, format)) = parse_cache_file_name(&file) else {
        laravel::abort!(404, "OG image not found.");
    };
    let dir = std::path::Path::new(&config.cache_path);
    let path = dir.join(&file);

    // A planted oversized file in the cache dir must not be read into
    // memory: a real render is bounded by the 4096px canvas cap.
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > MAX_SERVED_BYTES {
            laravel::abort!(404, "OG image not found.");
        }
    }

    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(_) => {
            // Regenerate from the spec, if one was cached alongside.
            let spec_path = dir.join(format!("{hash}.json"));
            let Ok(spec_json) = std::fs::read_to_string(&spec_path) else {
                laravel::abort!(404, "OG image not found.");
            };
            let Ok(spec) = serde_json::from_str::<OgImageSpec>(&spec_json) else {
                laravel::abort!(404, "OG image not found.");
            };
            let Ok(image) = OgImage::from_spec(&spec).and_then(|og| og.render()) else {
                laravel::abort!(404, "OG image not found.");
            };
            // Best effort: a later request re-renders from the spec anyway.
            let _ = std::fs::write(&path, &image);
            image
        }
    };

    Ok(Response::new(bytes)
        .with_header("content-type", format.mime_type())
        .with_header("cache-control", "public, max-age=31536000, immutable"))
}

/// Split a request filename into its hash and format. Only the exact shape
/// a cache filename has is accepted: 64 lowercase hex digits and a known
/// image extension.
fn parse_cache_file_name(file: &str) -> Option<(String, Format)> {
    let (hash, ext) = file.rsplit_once('.')?;
    // Lowercase hex only: cache keys are lowercase SHA-256 hex, so an
    // uppercase name can never be a real cache file.
    if hash.len() != 64
        || !hash
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    {
        return None;
    }
    // The preset's allowlist only: a `.gif`/`.bmp`/`.avif` name
    // 404s even though `Format` knows those formats, because the
    // preset never writes them.
    let format = match ext {
        "png" => Format::Png,
        "jpg" | "jpeg" => Format::Jpeg { quality: 90 },
        "webp" => Format::WebP,
        "svg" => Format::Svg,
        _ => return None,
    };
    Some((hash.to_string(), format))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_file_names_parse_and_everything_else_404s() {
        let hash = "a".repeat(64);
        assert_eq!(
            parse_cache_file_name(&format!("{hash}.png")),
            Some((hash.clone(), Format::Png))
        );
        assert_eq!(
            parse_cache_file_name(&format!("{hash}.jpg")),
            Some((hash.clone(), Format::Jpeg { quality: 90 }))
        );
        assert_eq!(
            parse_cache_file_name(&format!("{hash}.svg")),
            Some((hash, Format::Svg))
        );
        // Traversal, wrong length, uppercase hex, unknown extension.
        assert!(parse_cache_file_name("../secret.png").is_none());
        assert!(parse_cache_file_name("a".repeat(63).as_str()).is_none());
        assert!(parse_cache_file_name(&format!("{}.png", "A".repeat(64))).is_none());
        assert!(parse_cache_file_name(&format!("{}.gif", "b".repeat(64))).is_none());
        assert!(parse_cache_file_name(&format!("{}.json", "b".repeat(64))).is_none());
        assert!(parse_cache_file_name("no-dot-at-all").is_none());
        assert!(parse_cache_file_name(&format!("{}.png.exe", "b".repeat(64))).is_none());
    }
}
