//! These tests exercise the package routes and the Facebook driver,
//! so they compile only in a build that enables both (the default).
#![cfg(all(feature = "routes", feature = "facebook"))]

//! Red-team tests: attacks against the login flow. Each test is an
//! attack that must fail, run against the real state/PKCE path (dummy
//! credentials + the HTTP fake), not the social fake.
//!
//! The audit's proofs live here as regression tests: a forged callback
//! with no login is a 403, and a provider error never reaches the
//! response body.

use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_socialite::SocialiteServiceProvider;

/// Test application with dummy provider credentials, so the login runs
/// through the real state/PKCE/token-exchange path instead of the
/// social fake. The HTTP fake stands in for the provider's endpoints.
fn create_with_credentials() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(SocialiteServiceProvider);
        })
        .with_env("GOOGLE_CLIENT_ID", "test-google-client")
        .with_env("GOOGLE_CLIENT_SECRET", "test-google-secret")
        .with_env(
            "GOOGLE_REDIRECT_URI",
            "http://localhost/auth/google/callback",
        )
        .with_env("FACEBOOK_CLIENT_ID", "test-facebook-client")
        .with_env("FACEBOOK_CLIENT_SECRET", "test-facebook-secret")
        .with_env(
            "FACEBOOK_REDIRECT_URI",
            "http://localhost/auth/facebook/callback",
        )
        .create()
}

/// One `key=value` pair out of a query string.
fn query_value(url: &str, key: &str) -> Option<String> {
    url.split(['?', '&']).find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            Some(v.to_string())
        } else {
            None
        }
    })
}

#[laravel::test(app = create_with_credentials)]
async fn forged_callback_without_a_login_is_rejected(app: Application) {
    // No login was ever started: no state, no code, no session.
    app.get("/auth/google/callback").await.assert_status(403);
}

#[laravel::test(app = create_with_credentials)]
async fn callback_with_a_state_that_was_never_issued_is_rejected(app: Application) {
    app.get("/auth/google/callback?state=never-issued-state&code=attacker-code")
        .await
        .assert_status(403);
}

#[laravel::test(app = create_with_credentials)]
async fn state_cannot_be_reused(app: Application) {
    let _fake = laravel::http::client::fake().with(
        "oauth2.googleapis.com/token",
        serde_json::json!({
            "access_token": "google-access-token",
            "token_type": "Bearer",
            "expires_in": 3600,
            "id_token": "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJodHRwczovL2FjY291bnRzLmdvb2dsZS5jb20iLCJhdWQiOiJ0ZXN0LWdvb2dsZS1jbGllbnQiLCJzdWIiOiIxMjM0IiwibmFtZSI6IlRheWxvciBPdHdlbGwiLCJlbWFpbCI6InRheWxvckBleGFtcGxlLmNvbSIsImVtYWlsX3ZlcmlmaWVkIjp0cnVlLCJwaWN0dXJlIjoiaHR0cHM6Ly9leGFtcGxlLmNvbS9waWMuanBnIn0.fake-signature",
        }),
    );
    let redirect = app.get("/auth/google").await;
    redirect.assert_redirect();
    let location = redirect.header("location").expect("a redirect location");
    let state = query_value(location, "state").expect("state in the authorize url");
    let url = format!("/auth/google/callback?state={state}&code=test-code");
    // The first callback completes the login.
    app.get(&url).with_cookies_from(&redirect).await.assert_ok();
    // Replaying the same callback, same state, same code, must fail:
    // the state is single-use.
    app.get(&url)
        .with_cookies_from(&redirect)
        .await
        .assert_status(403);
}

#[laravel::test(app = create_with_credentials)]
async fn callback_for_the_wrong_provider_is_rejected(app: Application) {
    let redirect = app.get("/auth/google").await;
    redirect.assert_redirect();
    let location = redirect.header("location").expect("a redirect location");
    let state = query_value(location, "state").expect("state in the authorize url");
    // Google's state, presented to Facebook's callback.
    app.get(format!(
        "/auth/facebook/callback?state={state}&code=test-code"
    ))
    .with_cookies_from(&redirect)
    .await
    .assert_status(403);
}

#[laravel::test(app = create_with_credentials)]
async fn callback_without_the_nonce_cookie_is_rejected(app: Application) {
    let redirect = app.get("/auth/google").await;
    redirect.assert_redirect();
    let location = redirect.header("location").expect("a redirect location");
    let state = query_value(location, "state").expect("state in the authorize url");
    let session = redirect
        .cookie("laravel_session")
        .expect("a session cookie");
    // The session (and its state) is carried, but the nonce cookie is
    // not: a browser that did not start this login.
    app.get(format!(
        "/auth/google/callback?state={state}&code=test-code"
    ))
    .cookie("laravel_session", session)
    .await
    .assert_status(403);
}

#[laravel::test(app = create_with_credentials)]
async fn callback_with_a_wrong_nonce_cookie_is_rejected(app: Application) {
    let redirect = app.get("/auth/google").await;
    redirect.assert_redirect();
    let location = redirect.header("location").expect("a redirect location");
    let state = query_value(location, "state").expect("state in the authorize url");
    let session = redirect
        .cookie("laravel_session")
        .expect("a session cookie");
    app.get(format!(
        "/auth/google/callback?state={state}&code=test-code"
    ))
    .cookie("laravel_session", session)
    .cookie("socialite_nonce_google", "attacker-guessed-nonce")
    .await
    .assert_status(403);
}

/// The same app with debug off, so the error page is the production
/// one: the debug page echoes the request URL, which would carry the
/// marker for an unrelated reason.
fn create_without_debug() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(SocialiteServiceProvider);
        })
        .with_env("APP_DEBUG", "false")
        .with_env("GOOGLE_CLIENT_ID", "test-google-client")
        .with_env("GOOGLE_CLIENT_SECRET", "test-google-secret")
        .with_env(
            "GOOGLE_REDIRECT_URI",
            "http://localhost/auth/google/callback",
        )
        .create()
}

#[laravel::test(app = create_without_debug)]
async fn provider_error_description_is_not_reflected(app: Application) {
    // The provider reports an error and puts attacker-controlled text
    // in `error_description`. The response must stay generic: the
    // description is logged server-side, never sent back.
    let response = app
        .get("/auth/google/callback?error=server_error&error_description=INJECTED-MARKER-12345")
        .await;
    response.assert_status(502);
    response.assert_dont_see("INJECTED-MARKER-12345");
}

#[laravel::test(app = create_with_credentials)]
async fn login_routes_are_throttled(app: Application) {
    for _ in 0..60 {
        app.get("/auth/google").await.assert_redirect();
    }
    // The 61st login in a minute is too many.
    app.get("/auth/google").await.assert_status(429);
}
