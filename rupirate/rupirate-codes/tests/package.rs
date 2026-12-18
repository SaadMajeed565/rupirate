use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_codes::{
    Barcode, CodeRequest, CodeSigner, CodesConfig, CodesServiceProvider, QrCode, Symbology,
};

const KEY: &str = "test-signing-key-0123456789";

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(CodesServiceProvider);
        })
        .with_config(|config, _env| {
            config.set(CodesConfig {
                route_enabled: true,
                signing_key: KEY.to_owned(),
                ..CodesConfig::default()
            });
        })
        .create()
}

#[laravel::test(app = create_app)]
async fn signed_qr_url_serves_an_svg(app: Application) {
    let signer = CodeSigner::new(KEY).unwrap();
    let url = signer.url(
        "/codes/image",
        &CodeRequest::qr("https://example.com", "svg", 256),
    );
    let response = app.get(&url).await;
    response.assert_ok();
    response.assert_header("content-type", "image/svg+xml");
    response.assert_header("x-content-type-options", "nosniff");
    assert!(response.text().starts_with("<svg"));
}

#[laravel::test(app = create_app)]
async fn signed_barcode_url_serves_a_png(app: Application) {
    let signer = CodeSigner::new(KEY).unwrap();
    let url = signer.url(
        "/codes/image",
        &CodeRequest::barcode(Symbology::Ean13, "590123412345", "png", 300),
    );
    let response = app.get(&url).await;
    response.assert_ok();
    response.assert_header("content-type", "image/png");
}

#[laravel::test(app = create_app)]
async fn unsigned_and_tampered_urls_are_refused(app: Application) {
    // No signature at all: the endpoint is not an open generator.
    let response = app
        .get("/codes/image?kind=qr&data=https://evil.example&format=svg&size=256")
        .await;
    response.assert_status(403);

    // A signature for one payload does not cover another.
    let signer = CodeSigner::new(KEY).unwrap();
    let url = signer.url(
        "/codes/image",
        &CodeRequest::qr("https://example.com", "svg", 256),
    );
    let tampered = url.replace("example.com", "evil.example");
    let response = app.get(&tampered).await;
    response.assert_status(403);

    // Nor a bigger size than the one signed, even under the cap.
    let tampered = url.replace("size=256", "size=1024");
    let response = app.get(&tampered).await;
    response.assert_status(403);
}

#[test]
fn builders_work_without_an_application() {
    let svg = QrCode::wifi("HomeNet", "correct horse", true)
        .size(200)
        .to_svg()
        .unwrap();
    assert!(svg.contains("width=\"200\""));
    let svg = Barcode::ean13("590123412345").to_svg().unwrap();
    assert!(svg.contains("5901234123457"), "check digit in text: {svg}");
}
