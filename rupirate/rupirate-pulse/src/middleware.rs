//! The request middleware: timing, usage, slow routes, 5xx.

use std::time::Instant;

use laravel::container::Inject;
use laravel::http::{middleware, Next, Request, Response};

use crate::pulse::Pulse;

/// Record each request this middleware wraps: usage, slow
/// routes, and 5xx exceptions.
///
/// Attach it to the routes you want measured, usually the `web`
/// and `api` groups:
///
/// ```ignore
/// route.get("/", home).middleware(record_pulse);
/// ```
///
/// The framework gives packages no global-middleware registration,
/// so attachment is explicit; a route without the middleware is
/// not measured. Recording is fail-open: it buffers sanitized
/// entries after the response is built and never changes the
/// response or fails the request. A background loop the provider
/// starts flushes the buffer, so recording never writes to the
/// database on the request path. The query string, headers, and
/// body are never read.
#[middleware]
pub async fn record_pulse(
    pulse: Inject<Pulse>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if !pulse.config().enabled {
        return Ok(next.run(request).await);
    }
    let method = request.method().to_string();
    let path = request.path().to_owned();
    let started = Instant::now();
    let response = next.run(request).await;
    // Round up: a sub-millisecond request still took time, and
    // truncating to zero would hide it from a 1 ms threshold.
    let duration_ms =
        i64::try_from(started.elapsed().as_micros().div_ceil(1000)).unwrap_or(i64::MAX);
    let status = response.status().as_u16();
    pulse.usage().record(&method, &path, duration_ms);
    pulse.slow_routes().record(&method, &path, duration_ms);
    pulse.exceptions().record_response(&method, &path, status);
    Ok(response)
}
