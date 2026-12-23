//! Hostile tests: header injection through every string-shaped
//! input, nonce abuse, and policy shapes browsers would ignore.

use std::sync::Arc;

use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_csp::{
    add_csp_headers, add_csp_policy, CspPolicy, CspServiceProvider, Directive, HashAlgorithm,
    Keyword, Nonce, Source,
};

#[test]
fn host_sources_cannot_inject_directives_or_split_headers() {
    for evil in [
        "example.com; script-src *",
        "example.com\r\nContent-Security-Policy: default-src *",
        "example.com\nSet-Cookie: session=evil",
        "'unsafe-inline'",
        "example.com' 'unsafe-eval",
        "example.com,evil.com",
        "https://example.com\";default-src *",
        "exam ple.com",
        "example.com\\@evil.com",
        "user@example.com",
        "https://user:pass@example.com",
        "javascript://example.com%0aalert(1)",
        "",
        "*",
        "*.example.com;default-src",
        "example.com:80x",
        "example..com",
        "-example.com",
        "https://",
        "://example.com",
    ] {
        assert!(Source::host(evil).is_err(), "host {evil:?} must be refused");
    }
    for good in [
        "example.com",
        "*.example.com",
        "https://cdn.example.com",
        "https://cdn.example.com:8443/assets",
        "localhost:3000",
        "127.0.0.1",
    ] {
        assert!(Source::host(good).is_ok(), "host {good:?} must be allowed");
    }
}

#[test]
fn schemes_and_hashes_are_strictly_shaped() {
    for evil in [
        "https:;default-src *",
        "'unsafe-inline'",
        "1https",
        "",
        "ht tps",
        "https://",
    ] {
        assert!(
            Source::scheme(evil).is_err(),
            "scheme {evil:?} must be refused"
        );
    }
    assert_eq!(
        Source::scheme("DATA:").unwrap(),
        Source::Scheme("data".to_owned())
    );
    // Wrong length, bad charset, and an injection attempt.
    assert!(Source::hash(HashAlgorithm::Sha256, "abc").is_err());
    assert!(Source::hash(
        HashAlgorithm::Sha256,
        "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU';script-src *"
    )
    .is_err());
    assert!(Source::hash(
        HashAlgorithm::Sha512,
        "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
    )
    .is_err());
}

#[test]
fn report_urls_and_tokens_cannot_inject() {
    let mut policy = CspPolicy::basic();
    for evil in [
        "/reports; script-src *",
        "https://example.com/reports\r\nSet-Cookie: x=y",
        "//evil.example.com/reports",
        "javascript:alert(1)",
        "reports",
        "",
    ] {
        assert!(
            policy.try_report_uri(evil).is_err(),
            "report uri {evil:?} must be refused"
        );
    }
    assert!(policy.try_report_uri("/csp-reports").is_ok());
    assert!(policy.try_report_uri("https://example.com/reports").is_ok());

    for evil in ["csp;default-src *", "csp group", "", "csp\r\nx: y"] {
        assert!(policy.try_report_to(evil).is_err(), "group {evil:?}");
        assert!(
            policy
                .try_reporting_endpoint(evil, "https://example.com/r")
                .is_err(),
            "endpoint name {evil:?}"
        );
    }
    // Reporting endpoints must be absolute and quote-free, or they
    // could break out of the Reporting-Endpoints header value.
    assert!(policy.try_reporting_endpoint("csp", "/relative").is_err());
    assert!(policy
        .try_reporting_endpoint("csp", "https://example.com/\";x=\"y")
        .is_err());
    assert!(policy
        .try_trusted_types(["policy;default-src *"], false)
        .is_err());
}

#[test]
fn policy_shapes_browsers_ignore_are_refused() {
    let mut policy = CspPolicy::new();
    // A nonce outside script/style directives does nothing.
    assert!(policy.try_add(Directive::ImgSrc, [Source::Nonce]).is_err());
    // Reporting and sandbox directives have their own methods.
    assert!(policy
        .try_add(Directive::ReportUri, [Keyword::SelfOrigin])
        .is_err());
    assert!(policy
        .try_add(Directive::Sandbox, [Keyword::SelfOrigin])
        .is_err());
    // Valueless directives take no sources.
    assert!(policy
        .try_add(Directive::UpgradeInsecureRequests, [Keyword::SelfOrigin])
        .is_err());
    // An empty source list is not a directive: refused at build
    // time, not left to fail validation on every request.
    assert!(policy
        .try_add(Directive::ScriptSrc, Vec::<Source>::new())
        .is_err());
    // report-to without a defined endpoint reports nowhere.
    let dangling = CspPolicy::basic().report_to("nowhere");
    assert!(dangling.validate().is_err());
    // A nonce policy rendered without a nonce fails, never renders
    // a placeholder an attacker could predict.
    assert!(CspPolicy::basic().header_value(None).is_err());
}

#[test]
fn nonces_are_fresh_and_well_shaped() {
    let mut seen = std::collections::HashSet::new();
    for _ in 0..200 {
        let nonce = Nonce::generate();
        assert_eq!(nonce.as_str().len(), 32);
        assert!(Nonce::is_valid(nonce.as_str()));
        assert!(seen.insert(nonce.as_str().to_owned()), "nonce repeated");
    }
    assert!(!Nonce::is_valid("short"));
    assert!(!Nonce::is_valid("aaaaaaaaaaaaaaaa'; script-src *"));
    assert!(!Nonce::is_valid("aaaaaaaaaaaaaaaa\r\nx: y"));
}

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(CspServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route
                    .get("/handler-nonce", handler_nonce)
                    .middleware(add_csp_headers);
                route
                    .get("/evil-nonce", evil_nonce)
                    .middleware(add_csp_headers);
                route
                    .get("/cleared-nonce", cleared_nonce)
                    .middleware(add_csp_headers);
                route
                    .get("/strict", page)
                    .middleware(add_csp_policy(Arc::new(
                        CspPolicy::new()
                            .add(Directive::DefaultSrc, [Keyword::None])
                            .add(Directive::ScriptSrc, [Keyword::SelfOrigin])
                            .add_nonce_for(Directive::ScriptSrc),
                    )));
            });
        })
        .create()
}

async fn page() -> String {
    laravel::view::csp_nonce().unwrap_or_default()
}

/// A handler that sets its own nonce: the page carries it, so the
/// header must carry it too.
async fn handler_nonce() -> String {
    laravel::view::use_csp_nonce("handlerchosen0123456789abcdef");
    page().await
}

/// A handler (or something it reflects) tries to smuggle a second
/// policy through the nonce.
async fn evil_nonce() -> String {
    laravel::view::use_csp_nonce("x'; script-src *; default-src *");
    page().await
}

async fn cleared_nonce() -> String {
    laravel::view::use_csp_nonce("");
    page().await
}

#[laravel::test(app = create_app)]
async fn handler_chosen_nonce_is_the_one_in_the_header(app: Application) {
    let response = app.get("/handler-nonce").await;
    response.assert_ok();
    let header = response.header("content-security-policy").unwrap();
    assert!(
        header.contains("'nonce-handlerchosen0123456789abcdef'"),
        "{header}"
    );
}

#[laravel::test(app = create_app)]
async fn injected_nonce_never_reaches_the_header(app: Application) {
    let response = app.get("/evil-nonce").await;
    response.assert_ok();
    let header = response.header("content-security-policy").unwrap();
    assert!(!header.contains("script-src *"), "{header}");
    assert!(!header.contains("default-src *"), "{header}");
    // The middleware's own nonce is used instead.
    assert!(header.contains("script-src 'self' 'nonce-"), "{header}");
}

#[laravel::test(app = create_app)]
async fn cleared_nonce_still_gets_a_header_nonce(app: Application) {
    let response = app.get("/cleared-nonce").await;
    response.assert_ok();
    let header = response.header("content-security-policy").unwrap();
    assert!(header.contains("'nonce-"), "{header}");
}

#[laravel::test(app = create_app)]
async fn strict_custom_policy_renders_exactly(app: Application) {
    let response = app.get("/strict").await;
    response.assert_ok();
    let header = response.header("content-security-policy").unwrap();
    let nonce = response.text();
    assert_eq!(
        header,
        format!("default-src 'none'; script-src 'self' 'nonce-{nonce}'")
    );
}

#[test]
#[should_panic(expected = "invalid csp configuration")]
fn a_bad_preset_fails_the_boot() {
    let _app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("CSP_PRESET", "permissive-please")
        .with_providers(|providers| {
            providers.add(CspServiceProvider);
        })
        .create();
}

#[test]
#[should_panic(expected = "invalid csp configuration")]
fn a_bad_report_uri_fails_the_boot() {
    let _app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("CSP_REPORT_URI", "/reports; script-src *")
        .with_providers(|providers| {
            providers.add(CspServiceProvider);
        })
        .create();
}

#[test]
fn sources_built_without_the_constructors_cannot_inject() {
    // The enum variants are public, so a hostile value can skip
    // Source::host entirely. The builder must refuse it anyway.
    let mut policy = CspPolicy::new();
    for evil in [
        Source::Host("example.com; script-src *".to_owned()),
        Source::Host("example.com\r\nSet-Cookie: x=y".to_owned()),
        Source::Host("*".to_owned()),
        Source::Scheme("https:;default-src *".to_owned()),
        Source::Scheme("https:".to_owned()),
        Source::Hash {
            algorithm: HashAlgorithm::Sha256,
            digest: "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU';script-src *".to_owned(),
        },
    ] {
        assert!(
            policy
                .try_add(Directive::ScriptSrc, [evil.clone()])
                .is_err(),
            "{evil:?} must be refused"
        );
    }
    // A nonce supplied to render a policy is shape-checked too.
    assert!(CspPolicy::basic()
        .header_value(Some("x'; script-src *"))
        .is_err());
    assert!(CspPolicy::basic().header_value(Some("short")).is_err());
}

#[test]
fn none_cannot_be_combined_and_duplicates_drop() {
    let mut policy = CspPolicy::new();
    assert!(policy
        .try_add(Directive::ObjectSrc, [Keyword::None, Keyword::SelfOrigin])
        .is_err());
    let mut policy = CspPolicy::new().add(Directive::ObjectSrc, [Keyword::None]);
    // Re-adding 'none' alone is a deduped no-op, not an error.
    assert!(policy
        .try_add(Directive::ObjectSrc, [Keyword::None])
        .is_ok());
    assert!(policy
        .try_add(Directive::ObjectSrc, [Keyword::SelfOrigin])
        .is_err());
    // Duplicates inside the first add drop too.
    let policy = CspPolicy::new().add(
        Directive::ScriptSrc,
        [Keyword::SelfOrigin, Keyword::SelfOrigin],
    );
    assert_eq!(policy.sources(Directive::ScriptSrc).unwrap().len(), 1);
}

#[test]
fn host_ports_and_ipv6_are_strictly_shaped() {
    for evil in [
        "example.com:80:90",
        "example.com:99999",
        "example.com:",
        "[::1",
        "[not-an-ip]",
        "[::1]evil.com",
    ] {
        assert!(Source::host(evil).is_err(), "host {evil:?} must be refused");
    }
    for good in [
        "example.com:*",
        "[::1]",
        "[::1]:8080",
        "https://[2001:db8::1]/assets",
    ] {
        assert!(Source::host(good).is_ok(), "host {good:?} must be allowed");
    }
    // Padding in the middle of a hash digest is not base64.
    assert!(Source::hash(
        HashAlgorithm::Sha256,
        "============================================"
    )
    .is_err());
}

#[test]
#[should_panic(expected = "invalid csp configuration")]
fn a_bad_preset_fails_the_boot_even_when_disabled() {
    let _app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("CSP_ENABLED", "false")
        .with_env("CSP_PRESET", "permissive-please")
        .with_providers(|providers| {
            providers.add(CspServiceProvider);
        })
        .create();
}

#[test]
fn empty_source_list_and_unbounded_values_are_refused_at_build_time() {
    // SECURITY PoC: an empty source list built fine and then 500'd every
    // request in middleware validate(); unbounded host/report values
    // produced unbounded headers.
    let mut policy = CspPolicy::new();
    assert!(policy
        .try_add(Directive::ScriptSrc, Vec::<Source>::new())
        .is_err());
    assert!(Source::host("a".repeat(100_000) + ".example.com").is_err());
    assert!(Source::scheme("a".repeat(100_000)).is_err());
    let mut policy = CspPolicy::new();
    assert!(policy
        .try_report_uri(format!("/{}", "a".repeat(100_000)))
        .is_err());
    assert!(policy.try_report_to("a".repeat(100_000)).is_err());
}
