//! The health endpoint: statuses for everyone, details for token
//! holders.
//!
//! The public answer is deliberately thin: overall status, check
//! names, per-check status, and the HTTP status code. No
//! messages, metadata, durations, versions, or paths, so an
//! unauthenticated poller learns only whether the application is
//! up. The detailed view needs the `X-Health-Token` header; with
//! no token configured it is never served. The endpoint takes no
//! input that influences checks: query parameters cannot select
//! checks or URLs, so there is no SSRF or probing surface here.

use laravel::container::Inject;
use laravel::http::{Json, Request, Response, StatusCode};
use laravel::routing::Router;
use subtle::ConstantTimeEq;

use crate::config::HealthConfig;
use crate::health::Health;

/// Whether a request may see the detailed view.
///
/// Authorization is a shared token in the `X-Health-Token`
/// header, compared in constant time. An empty configured token
/// authorizes nobody. Applications that want session
/// authorization mount their own handler over [`Health`] behind
/// their own auth middleware and disable this endpoint.
#[derive(Clone)]
pub struct EndpointAuth {
    config: HealthConfig,
}

impl EndpointAuth {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: HealthConfig) -> Self {
        Self { config }
    }

    /// Whether `presented` is the configured token.
    #[must_use]
    pub fn authorized(&self, presented: Option<&str>) -> bool {
        if self.config.access_token.is_empty() {
            return false;
        }
        let Some(presented) = presented else {
            return false;
        };
        presented.len() == self.config.access_token.len()
            && bool::from(
                presented
                    .as_bytes()
                    .ct_eq(self.config.access_token.as_bytes()),
            )
    }
}

/// Register the endpoint at the configured path. The provider
/// calls this only when the endpoint is enabled.
pub fn routes(routes: &mut Router, path: &str) {
    routes.get(&format!("/{path}"), show);
}

async fn show(health: Inject<Health>, request: Request) -> laravel::Result<Response> {
    let report = health.report().await;
    let detailed = health
        .endpoint_auth()
        .authorized(request.header("x-health-token"));
    let body = if detailed {
        report.detailed_json()
    } else {
        report.public_json()
    };
    let status = match report.http_status(health.config().fail_on_warning) {
        503 => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::OK,
    };
    Ok(Response::new(Json(body))
        .with_status(status)
        .with_header("cache-control", "no-store")
        .with_header("x-content-type-options", "nosniff"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detailed_view_fails_closed() {
        let config = HealthConfig::default();
        assert!(!EndpointAuth::new(config).authorized(Some("anything")));
        let config = HealthConfig {
            access_token: "a-long-enough-token".to_owned(),
            ..HealthConfig::default()
        };
        let auth = EndpointAuth::new(config);
        assert!(!auth.authorized(None));
        assert!(!auth.authorized(Some("wrong-token-value!")));
        assert!(auth.authorized(Some("a-long-enough-token")));
    }
}
