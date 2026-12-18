use std::sync::Arc;

use laravel::http::Response;
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_csp::{
    add_csp_headers, add_csp_policy, CspPolicy, CspServiceProvider, Directive, HashAlgorithm,
    Keyword, SandboxToken, Source,
};

/// The custom policy one route uses: the basic preset plus a CDN,
/// a hash, reporting, and sandboxing.
fn custom_policy() -> Arc<CspPolicy> {
    Arc::new(
        CspPolicy::basic()
            .add(
                Directive::ImgSrc,
                [Source::host("https://images.example.com").unwrap()],
            )
            .add(
                Directive::ScriptSrc,
                [Source::hash(
                    HashAlgorithm::Sha256,
                    "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=",
                )
                .unwrap()],
            )
            .report_uri("/csp-reports")
            .report_to("csp")
            .reporting_endpoint("csp", "https://example.com/csp-reports"),
    )
}

fn report_only_policy() -> Arc<CspPolicy> {
    Arc::new(CspPolicy::basic().report_only())
}

fn sandbox_policy() -> Arc<CspPolicy> {
    Arc::new(
        CspPolicy::new()
            .add(Directive::DefaultSrc, [Keyword::None])
            .sandbox([SandboxToken::AllowScripts, SandboxToken::AllowForms])
            .add(Directive::UpgradeInsecureRequests, Vec::<Source>::new()),
    )
}

/// Minimal test application: testing env, the csp provider, and one
/// route per policy shape. Handlers answer with the nonce the
/// framework holds for the request, so tests can prove the header
/// and the page carry the same value.
fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(CspServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/", page).middleware(add_csp_headers);
                route
                    .get("/custom", page)
                    .middleware(add_csp_policy(custom_policy()));
                route
                    .get("/report-only", page)
                    .middleware(add_csp_policy(report_only_policy()));
                route
                    .get("/sandbox", page)
                    .middleware(add_csp_policy(sandbox_policy()));
                route
                    .get("/own-policy", own_policy)
                    .middleware(add_csp_headers);
                route.get("/plain", page);
            });
        })
        .create()
}

async fn page() -> String {
    laravel::view::csp_nonce().unwrap_or_default()
}

async fn own_policy() -> Response {
    Response::new("mine").with_header("content-security-policy", "default-src 'none'")
}

/// The nonce inside a rendered policy header.
fn header_nonce(header: &str) -> String {
    let start = header.find("'nonce-").expect("header carries a nonce") + "'nonce-".len();
    let end = header[start..].find('\'').expect("nonce is quoted") + start;
    header[start..end].to_owned()
}

#[laravel::test(app = create_app)]
async fn configured_policy_is_sent_with_a_matching_nonce(app: Application) {
    let response = app.get("/").await;
    response.assert_ok();
    let header = response
        .header("content-security-policy")
        .expect("policy header is sent")
        .to_owned();
    assert!(header.contains("default-src 'self'"), "{header}");
    assert!(header.contains("object-src 'none'"), "{header}");
    assert!(header.contains("script-src 'self' 'nonce-"), "{header}");
    assert!(header.contains("style-src 'self' 'nonce-"), "{header}");
    // The page saw the same nonce the header carries.
    assert_eq!(response.text(), header_nonce(&header));
    assert_eq!(header_nonce(&header).len(), 32);
    response.assert_header_missing("content-security-policy-report-only");
}

#[laravel::test(app = create_app)]
async fn every_request_gets_a_fresh_nonce(app: Application) {
    let first = app.get("/").await;
    let second = app.get("/").await;
    let first_nonce = header_nonce(first.header("content-security-policy").unwrap());
    let second_nonce = header_nonce(second.header("content-security-policy").unwrap());
    assert_ne!(first_nonce, second_nonce, "nonces must never repeat");
}

#[laravel::test(app = create_app)]
async fn custom_policy_merges_sources_and_reports(app: Application) {
    let response = app.get("/custom").await;
    response.assert_ok();
    let header = response.header("content-security-policy").unwrap();
    assert!(
        header.contains("img-src 'self' data: https://images.example.com"),
        "{header}"
    );
    assert!(
        header.contains("'sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU='"),
        "{header}"
    );
    assert!(header.contains("report-uri /csp-reports"), "{header}");
    assert!(header.contains("report-to csp"), "{header}");
    response.assert_header(
        "reporting-endpoints",
        "csp=\"https://example.com/csp-reports\"",
    );
}

#[laravel::test(app = create_app)]
async fn report_only_uses_the_report_only_header(app: Application) {
    let response = app.get("/report-only").await;
    response.assert_ok();
    response.assert_header_missing("content-security-policy");
    let header = response
        .header("content-security-policy-report-only")
        .expect("report-only header is sent");
    assert!(header.contains("default-src 'self'"), "{header}");
    assert_eq!(response.text(), header_nonce(header));
}

#[laravel::test(app = create_app)]
async fn sandbox_and_valueless_directives_render(app: Application) {
    let response = app.get("/sandbox").await;
    response.assert_ok();
    response.assert_header(
        "content-security-policy",
        "default-src 'none'; sandbox allow-scripts allow-forms; \
         upgrade-insecure-requests",
    );
    // No nonce in this policy, so the framework holds none either.
    assert_eq!(response.text(), "");
}

#[laravel::test(app = create_app)]
async fn a_policy_the_handler_set_itself_wins(app: Application) {
    let response = app.get("/own-policy").await;
    response.assert_ok();
    response.assert_header("content-security-policy", "default-src 'none'");
}

#[laravel::test(app = create_app)]
async fn routes_without_the_middleware_get_no_policy(app: Application) {
    let response = app.get("/plain").await;
    response.assert_ok();
    response.assert_header_missing("content-security-policy");
}

fn create_report_only_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("CSP_REPORT_ONLY", "true")
        .with_env("CSP_REPORT_URI", "https://example.com/reports")
        .with_providers(|providers| {
            providers.add(CspServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/", page).middleware(add_csp_headers);
            });
        })
        .create()
}

#[laravel::test(app = create_report_only_app)]
async fn environment_shapes_the_configured_policy(app: Application) {
    let response = app.get("/").await;
    response.assert_ok();
    response.assert_header_missing("content-security-policy");
    let header = response
        .header("content-security-policy-report-only")
        .expect("report-only header is sent");
    assert!(
        header.contains("report-uri https://example.com/reports"),
        "{header}"
    );
}

fn create_disabled_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("CSP_ENABLED", "false")
        .with_providers(|providers| {
            providers.add(CspServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/", page).middleware(add_csp_headers);
            });
        })
        .create()
}

#[laravel::test(app = create_disabled_app)]
async fn disabled_configuration_sends_no_header(app: Application) {
    let response = app.get("/").await;
    response.assert_ok();
    response.assert_header_missing("content-security-policy");
    assert_eq!(response.text(), "");
}

#[test]
fn policy_builder_merges_dedupes_and_orders() {
    let policy = CspPolicy::new()
        .add(Directive::ScriptSrc, [Keyword::SelfOrigin])
        .add(Directive::ImgSrc, [Keyword::SelfOrigin])
        .add(
            Directive::ScriptSrc,
            [
                Source::from(Keyword::SelfOrigin),
                Source::host("cdn.example.com").unwrap(),
            ],
        );
    assert_eq!(
        policy.header_value(None).unwrap(),
        "script-src 'self' cdn.example.com; img-src 'self'"
    );
    assert_eq!(policy.sources(Directive::ScriptSrc).unwrap().len(), 2);
    assert!(!policy.uses_nonce());
    assert_eq!(policy.header_name(), "content-security-policy");
    assert!(policy.report_only().is_report_only());
}

#[test]
fn removing_a_directive_and_empty_policies() {
    let policy = CspPolicy::basic().remove(Directive::ObjectSrc);
    assert!(!policy
        .header_value(Some("0123456789abcdef0123456789abcdef"))
        .unwrap()
        .contains("object-src"));
    assert!(CspPolicy::new().is_empty());
    assert_eq!(CspPolicy::new().header_value(None).unwrap(), "");
}
