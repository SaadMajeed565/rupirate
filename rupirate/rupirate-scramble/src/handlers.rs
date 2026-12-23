//! The live documentation routes the provider registers
//! (`GET /docs/api.json` and `GET /docs/api`, or the configured paths).
//!
//! Both serve the document snapshot the application takes with
//! [`Scramble::snapshot`] before serving. Until the first snapshot they
//! answer 503, so a forgotten snapshot fails loudly instead of serving an
//! empty document. Register these handlers on custom paths instead of the
//! provider's defaults by adding them to your own route file:
//!
//! ```ignore
//! routing.routes(|route| {
//!     route.get("/api/openapi.json", rupirate_scramble::handlers::api_json);
//!     route.get("/api/docs", rupirate_scramble::handlers::api_docs);
//! });
//! ```

use laravel::container::Inject;
use laravel::http::{header, HeaderMap, HeaderValue, Json, Response, StatusCode};

use crate::Scramble;

/// Serve the snapshotted OpenAPI document as JSON.
pub async fn api_json(scramble: Inject<Scramble>) -> Response {
    match scramble.snapshot_document() {
        Some(document) => {
            let mut headers = HeaderMap::new();
            // The document maps the whole API surface: keep shared
            // caches and MIME sniffers away from it.
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            Response::new((headers, Json(document)))
        }
        None => not_ready(),
    }
}

/// Serve the Scalar docs page with the snapshotted document embedded in
/// it, so the page needs no separate JSON file.
pub async fn api_docs(scramble: Inject<Scramble>) -> Response {
    match scramble.snapshot_document() {
        Some(document) => match document.to_json() {
            Ok(json) => {
                let mut headers = HeaderMap::new();
                headers.insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/html; charset=utf-8"),
                );
                headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                headers.insert(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                );
                headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
                // The Scalar script is the only third-party code this
                // page may load; everything else stays same-origin or
                // inline styles the UI injects. No SRI hash is pinned
                // for the CDN build, so the CSP is the containment.
                headers.insert(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(
                        "default-src 'none'; script-src https://cdn.jsdelivr.net; \
                     style-src 'unsafe-inline' https://cdn.jsdelivr.net; \
                     img-src data: https:; font-src https://cdn.jsdelivr.net data:; \
                     connect-src 'self'; worker-src blob:; base-uri 'none'; \
                     form-action 'none'; frame-ancestors 'none'",
                    ),
                );
                headers.insert(
                    header::REFERRER_POLICY,
                    HeaderValue::from_static("no-referrer"),
                );
                Response::new((
                    headers,
                    crate::ui::docs_page_inline(&json, scramble.config().ui_title.as_str()),
                ))
            }
            Err(_) => Response::new("The OpenAPI document failed to serialize.")
                .with_status(StatusCode::INTERNAL_SERVER_ERROR),
        },
        None => not_ready(),
    }
}

/// The 503 both live routes answer before the first snapshot.
fn not_ready() -> Response {
    Response::new(
        "Scramble has no document snapshot yet. Call `Scramble::snapshot(&app)` in `main` \
         after `Application::create()`, or serve the file `scramble:export` writes.",
    )
    .with_status(StatusCode::SERVICE_UNAVAILABLE)
}
