//! The token-gated dashboard: JSON cards and one HTML page.
//!
//! The dashboard is off by default and refuses everyone until a
//! token is set: it shows routes, SQL fingerprints, exceptions,
//! queue depths and throughput, failed jobs, and host state.
//! Recorded keys are sanitized at
//! record time and escaped again at render time, so a hostile
//! path or job name cannot become markup.

use laravel::container::Inject;
use laravel::http::{middleware, Json, Next, Request, Response, StatusCode};
use laravel::routing::Router;
use subtle::ConstantTimeEq;

use crate::aggregates::KeyTotals;
use crate::config::PulseConfig;
use crate::error::PulseError;
use crate::pulse::Pulse;

/// Whether a request may see the dashboard.
///
/// Authorization is a shared token in the `X-Pulse-Token` header,
/// compared in constant time, because the dashboard is registered
/// by the provider without an application user type to authorize
/// against. An empty configured token authorizes nobody, and a
/// disabled dashboard authorizes nobody: fail closed both ways.
/// Applications that want session authorization mount their own
/// handlers over the [`Pulse`] concepts behind their own auth
/// middleware instead of enabling these routes.
#[derive(Clone)]
pub struct DashboardAuth {
    config: PulseConfig,
}

impl DashboardAuth {
    /// Build from configuration.
    #[must_use]
    pub fn new(config: PulseConfig) -> Self {
        Self { config }
    }

    /// Whether `presented` is the configured token.
    #[must_use]
    pub fn authorized(&self, presented: Option<&str>) -> bool {
        if !self.config.dashboard_enabled || self.config.access_token.is_empty() {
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

    /// Whether `presented` authorizes a dashboard mutation
    /// (failed-job retry/delete). Mutations need their own token,
    /// distinct from the read token; with no write token
    /// configured they are disabled, however valid the read
    /// token is.
    #[must_use]
    pub fn authorized_write(&self, presented: Option<&str>) -> bool {
        if !self.config.dashboard_enabled
            || self.config.dashboard_write_token.is_empty()
            || self.config.dashboard_write_token == self.config.access_token
        {
            return false;
        }
        let Some(presented) = presented else {
            return false;
        };
        presented.len() == self.config.dashboard_write_token.len()
            && bool::from(
                presented
                    .as_bytes()
                    .ct_eq(self.config.dashboard_write_token.as_bytes()),
            )
    }
}

/// Refuse dashboard requests without a valid `X-Pulse-Token`.
#[middleware]
pub async fn require_pulse_token(
    pulse: Inject<Pulse>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let presented = request.header("x-pulse-token");
    if !pulse.dashboard_auth().authorized(presented) {
        return Err(PulseError::Unauthorized.into_laravel_error());
    }
    Ok(next.run(request).await)
}

/// Refuse dashboard mutations without the separate write token
/// in `X-Pulse-Write-Token`. The read token does not suffice.
#[middleware]
pub async fn require_pulse_write_token(
    pulse: Inject<Pulse>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let auth = pulse.dashboard_auth();
    if !auth.authorized(request.header("x-pulse-token"))
        || !auth.authorized_write(request.header("x-pulse-write-token"))
    {
        return Err(PulseError::Unauthorized.into_laravel_error());
    }
    Ok(next.run(request).await)
}

/// Register the dashboard routes under the configured prefix. The
/// provider calls this only when the dashboard is enabled; every
/// route still requires the token.
pub fn routes(routes: &mut Router, prefix: &str) {
    routes
        .get(&format!("/{prefix}"), index)
        .middleware(require_pulse_token);
    routes
        .get(&format!("/{prefix}/api/summary"), summary)
        .middleware(require_pulse_token);
    #[cfg(feature = "queues")]
    {
        routes
            .get(&format!("/{prefix}/api/failed"), failed_list)
            .middleware(require_pulse_token);
        routes
            .post(&format!("/{prefix}/api/failed/{{id}}/retry"), failed_retry)
            .middleware(require_pulse_write_token);
        routes
            .delete(&format!("/{prefix}/api/failed/{{id}}"), failed_delete)
            .middleware(require_pulse_write_token);
    }
}

#[cfg(feature = "queues")]
async fn failed_list(pulse: Inject<Pulse>, request: Request) -> laravel::Result<Response> {
    let limit = query_param(&request, "limit")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(50);
    let offset = query_param(&request, "offset")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let jobs = pulse.failed_jobs().list(limit, offset).await?;
    Ok(Response::new(Json(serde_json::json!({ "failed": jobs })))
        .with_header("cache-control", "no-store")
        .with_header("x-content-type-options", "nosniff"))
}

#[cfg(feature = "queues")]
async fn failed_retry(pulse: Inject<Pulse>, request: Request) -> laravel::Result<Response> {
    let id = request.route("id").unwrap_or_default().to_owned();
    pulse.failed_jobs().retry(&id).await?;
    Ok(Response::new(Json(serde_json::json!({ "retried": id })))
        .with_header("cache-control", "no-store")
        .with_header("x-content-type-options", "nosniff"))
}

#[cfg(feature = "queues")]
async fn failed_delete(pulse: Inject<Pulse>, request: Request) -> laravel::Result<Response> {
    let id = request.route("id").unwrap_or_default().to_owned();
    if pulse.failed_jobs().forget(&id).await? {
        Ok(Response::new(Json(serde_json::json!({ "deleted": id })))
            .with_header("cache-control", "no-store")
            .with_header("x-content-type-options", "nosniff"))
    } else {
        Err(PulseError::FailedJobNotFound.into_laravel_error())
    }
}

async fn summary(pulse: Inject<Pulse>, request: Request) -> laravel::Result<Response> {
    let window = query_param(&request, "window")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(3600);
    let summary = pulse.summary(window).await?;
    #[cfg(feature = "queues")]
    let queues = pulse.queues().depths().await;
    #[cfg(not(feature = "queues"))]
    let queues: Vec<serde_json::Value> = Vec::new();
    let server = pulse.servers().snapshot();
    #[cfg_attr(not(feature = "queues"), allow(unused_mut))]
    let mut body = serde_json::json!({
        "summary": summary,
        "queues": queues,
        "server": server,
        "buffered": pulse.buffered(),
        "dropped": pulse.dropped(),
    });
    #[cfg(feature = "queues")]
    {
        body["queue_summary"] = serde_json::to_value(pulse.job_metrics().summary(window).await?)
            .unwrap_or(serde_json::Value::Null);
        body["failed_count"] = serde_json::json!(pulse.failed_jobs().count().await.unwrap_or(0));
    }
    #[cfg(feature = "schedule")]
    {
        body["scheduled_tasks"] = serde_json::to_value(pulse.scheduled_tasks().list().await?)
            .unwrap_or(serde_json::Value::Null);
    }
    Ok(Response::new(Json(body))
        .with_header("cache-control", "no-store")
        .with_header("x-content-type-options", "nosniff"))
}

async fn index(pulse: Inject<Pulse>) -> laravel::Result<Response> {
    let summary = pulse.summary(3600).await?;
    #[cfg(feature = "queues")]
    let queues = pulse.queues().depths().await;
    let server = pulse.servers().snapshot();

    #[cfg_attr(not(feature = "queues"), allow(unused_mut))]
    let mut queue_rows = String::new();
    #[cfg(feature = "queues")]
    for depth in &queues {
        queue_rows.push_str(&format!(
            "<tr><td>{}:{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&depth.connection),
            escape(&depth.queue),
            depth
                .pending
                .map_or("unknown".to_owned(), |n| n.to_string()),
            depth
                .delayed
                .map_or("unknown".to_owned(), |n| n.to_string()),
            depth
                .reserved
                .map_or("unknown".to_owned(), |n| n.to_string()),
        ));
    }
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Pulse</title></head><body>\
         <h1>Pulse</h1>\
         <p>Last hour: {} requests, {} exceptions. Load: {} / {} / {}. Dropped entries: {}.</p>\
         <h2>Slow routes</h2>{}\
         <h2>Slow queries</h2>{}\
         <h2>Slow jobs</h2>{}\
         <h2>Exceptions</h2>{}\
         <h2>Busiest routes</h2>{}\
         <h2>Scheduled tasks</h2>{}\
         <h2>Queues</h2><table><tr><th>Queue</th><th>Pending</th><th>Delayed</th><th>Reserved</th></tr>{queue_rows}</table>{}\
         </body></html>",
        summary.total_requests,
        summary.total_exceptions,
        server.load_1m.map_or("unknown".to_owned(), |v| format!("{v:.2}")),
        server.load_5m.map_or("unknown".to_owned(), |v| format!("{v:.2}")),
        server.load_15m.map_or("unknown".to_owned(), |v| format!("{v:.2}")),
        pulse.dropped(),
        card_table(&summary.slow_routes),
        card_table(&summary.slow_queries),
        card_table(&summary.slow_jobs),
        card_table(&summary.exceptions),
        card_table(&summary.routes),
        schedule_section(&pulse).await,
        queue_section(&pulse).await,
    );
    Ok(Response::new(html)
        .with_header("content-type", "text/html; charset=utf-8")
        .with_header("cache-control", "no-store")
        .with_header("x-content-type-options", "nosniff")
        .with_header("content-security-policy", "default-src 'none'")
        .with_status(StatusCode::OK))
}

/// The queue-operations section of the page: throughput totals
/// and the newest failed jobs, escaped like every recorded key.
/// Empty without the `queues` feature.
#[cfg(feature = "queues")]
async fn queue_section(pulse: &Pulse) -> String {
    let Ok(queue_summary) = pulse.job_metrics().summary(3600).await else {
        return String::new();
    };
    let failed = pulse.failed_jobs().list(25, 0).await.unwrap_or_default();
    let mut failed_rows = String::new();
    for job in &failed {
        failed_rows.push_str(&format!(
            "<tr><td>{}</td><td>{}:{}</td><td>{}</td><td>{}</td></tr>",
            escape(&job.id),
            escape(&job.connection),
            escape(&job.queue),
            escape(job.job_name.as_deref().unwrap_or("unknown")),
            escape(&job.error_preview),
        ));
    }
    format!(
        "<h2>Job throughput</h2><p>Last hour: {} attempts, {} succeeded, {} failed, {:.1}% failure rate, {:.0} ms average.</p>\
         <h2>Failed jobs</h2><table><tr><th>ID</th><th>Queue</th><th>Job</th><th>Error</th></tr>{failed_rows}</table>",
        queue_summary.totals.attempts,
        queue_summary.totals.succeeded,
        queue_summary.totals.failed,
        queue_summary.totals.failure_rate * 100.0,
        queue_summary.totals.average_duration_ms,
    )
}

#[cfg(not(feature = "queues"))]
async fn queue_section(_pulse: &Pulse) -> String {
    String::new()
}

/// The scheduled-task section of the page: every monitored task
/// and how it stands, missed and failed first, escaped like
/// every recorded key. Empty without the `schedule` feature.
#[cfg(feature = "schedule")]
async fn schedule_section(pulse: &Pulse) -> String {
    let Ok(tasks) = pulse.scheduled_tasks().list().await else {
        return String::new();
    };
    let mut rows = String::new();
    for task in &tasks {
        let schedule = match (&task.expression, task.interval_seconds) {
            (Some(expression), _) => escape(expression),
            (None, Some(interval)) => format!("every {interval} seconds"),
            (None, None) => "unknown".to_owned(),
        };
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{schedule}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&task.name),
            escape(&format!("{:?}", task.state).to_ascii_lowercase()),
            escape(&task.last_outcome),
            task.last_duration_ms
                .map_or("unknown".to_owned(), |ms| format!("{ms} ms")),
            task.next_expected_at
                .map_or("unknown".to_owned(), |at| at.to_string()),
        ));
    }
    format!(
        "<table><tr><th>Task</th><th>Schedule</th><th>State</th><th>Last outcome</th><th>Last duration</th><th>Next expected (Unix)</th></tr>{rows}</table>"
    )
}

#[cfg(not(feature = "schedule"))]
async fn schedule_section(_pulse: &Pulse) -> String {
    String::new()
}

fn card_table(card: &[KeyTotals]) -> String {
    let mut rows = String::new();
    for totals in card {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{:.0} ms</td><td>{} ms</td></tr>",
            escape(&totals.key),
            totals.count,
            totals.average_duration_ms,
            totals.max_duration_ms,
        ));
    }
    format!("<table><tr><th>Key</th><th>Count</th><th>Average</th><th>Max</th></tr>{rows}</table>")
}

/// Escape text for HTML. Recorded keys derive from live traffic,
/// so nothing reaches the page unescaped.
#[must_use]
pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn query_param(request: &Request, name: &str) -> Option<String> {
    let query = request.uri().query()?;
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| value.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_auth_fails_closed() {
        let config = PulseConfig::default();
        assert!(!DashboardAuth::new(config).authorized(Some("anything")));
        let config = PulseConfig {
            dashboard_enabled: true,
            access_token: "a-long-enough-token".to_owned(),
            ..PulseConfig::default()
        };
        let auth = DashboardAuth::new(config);
        assert!(!auth.authorized(None));
        assert!(!auth.authorized(Some("wrong-token-value!")));
        assert!(auth.authorized(Some("a-long-enough-token")));
        // The read token never authorizes a mutation, and with no
        // write token configured mutations are disabled.
        assert!(!auth.authorized_write(Some("a-long-enough-token")));
        let config = PulseConfig {
            dashboard_enabled: true,
            access_token: "a-long-enough-token".to_owned(),
            dashboard_write_token: "a-different-write-token".to_owned(),
            ..PulseConfig::default()
        };
        let auth = DashboardAuth::new(config);
        assert!(!auth.authorized_write(Some("a-long-enough-token")));
        assert!(auth.authorized_write(Some("a-different-write-token")));
    }

    #[test]
    fn escape_neutralizes_markup() {
        assert_eq!(
            escape("<script>alert('x')</script>"),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;"
        );
    }
}
