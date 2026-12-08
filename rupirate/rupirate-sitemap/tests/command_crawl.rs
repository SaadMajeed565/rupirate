//! The `sitemap:generate --crawl` command and the optional
//! `/sitemap-index.xml` route, against a real local HTTP server.
//!
//! This file is its own test binary on purpose: the tests set
//! `SITEMAP_BASE_URL` / `SITEMAP_SERVE_INDEX` in the process
//! environment before creating the app, and env vars are
//! process-global, so they must not share a binary with tests that
//! assert the default config.

use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use rupirate_sitemap::{SitemapIndex, SitemapServiceProvider};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(SitemapServiceProvider);
        })
        .create()
}

fn html(body: &str) -> Route {
    (
        200,
        vec![("Content-Type".to_string(), "text/html".to_string())],
        body.to_string(),
    )
}

type Route = (u16, Vec<(String, String)>, String);

fn serve(routes: HashMap<String, Route>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut stream in listener.incoming().take(20).flatten() {
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = request
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .split('?')
                .next()
                .unwrap_or("/")
                .to_string();
            let (status, headers, body) = routes.get(&path).cloned().unwrap_or_else(|| {
                (
                    404,
                    vec![("Content-Type".to_string(), "text/html".to_string())],
                    String::new(),
                )
            });
            let reason = if status == 200 { "OK" } else { "Not Found" };
            let mut response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n",
                body.len()
            );
            for (name, value) in headers {
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            response.push_str("Connection: close\r\n\r\n");
            response.push_str(&body);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    port
}

#[laravel::test(app = create)]
async fn generate_crawl_command_and_index_route(_app: Application) {
    let mut routes = HashMap::new();
    routes.insert(
        "/".to_string(),
        html("<a href=\"/about\">About</a><a href=\"/blog\">Blog</a>"),
    );
    routes.insert("/about".to_string(), html("<p>about</p>"));
    routes.insert("/blog".to_string(), html("<p>blog</p>"));
    let port = serve(routes);
    let base = format!("http://127.0.0.1:{port}");

    // The command crawls the configured base URL, so point the app
    // at the test server before creating it. (Env vars are read when
    // the config section resolves.)
    std::env::set_var("SITEMAP_BASE_URL", &base);
    std::env::set_var("SITEMAP_SERVE_INDEX", "true");
    let app = create();

    let dir = std::env::temp_dir().join(format!("rupirate-sitemap-cmd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("sitemap.xml");
    app.command(&format!(
        "sitemap:generate --crawl --output {}",
        output.display()
    ))
    .await
    .assert_successful()
    .assert_output_contains("Crawled 3 page(s), found 3 URL(s)")
    .assert_error_output_contains("Sitemap written");

    let xml = std::fs::read_to_string(&output).unwrap();
    assert!(xml.contains(&format!("{base}/about")));
    assert!(xml.contains(&format!("{base}/blog")));

    // The index route is served because SITEMAP_SERVE_INDEX is true.
    let index = app.resolve::<SitemapIndex>().await;
    index.add_mut(format!("{base}/sitemap-posts.xml"), None);
    app.get("/sitemap-index.xml")
        .await
        .assert_ok()
        .assert_header("content-type", "application/xml")
        .assert_see(&format!("{base}/sitemap-posts.xml"));

    std::fs::remove_dir_all(&dir).unwrap();
    std::env::remove_var("SITEMAP_BASE_URL");
    std::env::remove_var("SITEMAP_SERVE_INDEX");
}
