//! Real-HTTP proof: the client talks to an actual socket, not the
//! framework fake. A tiny HTTP/1.1 server runs on an ephemeral
//! localhost port in a background thread and answers `runReport` like
//! the testbed's mock GA4 server does. Local only, no live Google API.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use laravel::Application;
use rupirate_analytics::{Analytics, AnalyticsPeriod, AnalyticsServiceProvider};

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("ANALYTICS_PROPERTY_ID", "123456789")
        .with_env("ANALYTICS_ACCESS_TOKEN", "test-token")
        .with_providers(|providers| {
            providers.add(AnalyticsServiceProvider);
        })
        .create()
}

/// Start a minimal GA4-shaped mock on an ephemeral port. Returns the
/// port and the Authorization headers it saw, in order.
fn start_mock() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen_auth: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let auth = seen_auth.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            let auth = auth.clone();
            thread::spawn(move || {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                // Read headers, then the body per Content-Length.
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            raw.extend_from_slice(&buf[..n]);
                            if let Some(end) = find_subslice(&raw, b"\r\n\r\n") {
                                let head = String::from_utf8_lossy(&raw[..end]).to_string();
                                let len = head
                                    .lines()
                                    .find(|l| l.to_lowercase().starts_with("content-length:"))
                                    .and_then(|l| l.split(':').nth(1))
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                                    .unwrap_or(0);
                                if raw.len() >= end + 4 + len {
                                    break;
                                }
                            }
                        }
                    }
                }
                let text = String::from_utf8_lossy(&raw).to_string();
                let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                if let Some(line) = head
                    .lines()
                    .find(|l| l.to_lowercase().starts_with("authorization:"))
                {
                    auth.lock().unwrap().push(line.to_string());
                }
                let resp_body = if body.contains("pagePath") {
                    r#"{"dimensionHeaders": [{"name": "pagePath"}, {"name": "pageTitle"}], "metricHeaders": [{"name": "screenPageViews", "type": "TYPE_INTEGER"}], "rows": [{"dimensionValues": [{"value": "/blog"}, {"value": "Blog"}], "metricValues": [{"value": "123"}]}]}"#
                } else {
                    r#"{"dimensionHeaders": [{"name": "date"}], "metricHeaders": [{"name": "activeUsers", "type": "TYPE_INTEGER"}, {"name": "screenPageViews", "type": "TYPE_INTEGER"}], "rows": [{"dimensionValues": [{"value": "20261201"}], "metricValues": [{"value": "10"}, {"value": "25"}]}]}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                let _ = stream.write_all(resp.as_bytes());
            });
        }
    });
    (port, seen_auth)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[laravel::test(app = create)]
async fn live_http_against_a_real_socket_mock(_app: Application) {
    let (port, auth) = start_mock();
    let analytics = Analytics::new(
        "123456789",
        "test-token",
        format!("http://127.0.0.1:{port}/v1beta"),
    )
    .with_cache_ttl_secs(0);
    let period = AnalyticsPeriod::days(7);

    let daily = analytics
        .fetch_visitors_and_page_views(&period)
        .await
        .unwrap();
    assert_eq!(daily.len(), 1);
    assert_eq!(daily[0].date, "2026-12-01");
    assert_eq!(daily[0].visitors, 10);
    assert_eq!(daily[0].page_views, 25);

    let pages = analytics
        .fetch_most_visited_pages(&period, 10)
        .await
        .unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].path, "/blog");
    assert_eq!(pages[0].title, "Blog");
    assert_eq!(pages[0].views, 123);

    // Both requests carried the bearer token, and nothing else did.
    let auths = auth.lock().unwrap();
    assert_eq!(auths.len(), 2);
    assert!(auths
        .iter()
        .all(|a| a.to_lowercase() == "authorization: bearer test-token"));
}
