//! The extra-provider drivers, moved here from
//! `rupirate-socialite-providers`: registration through the one
//! service provider and the mapped callback, for whichever driver
//! features this build enabled. The package routes are turned off
//! so the test's own two routes own the URLs in every feature
//! combination, including `--all-features`.
#![cfg(any(
    feature = "discord",
    feature = "gitlab",
    feature = "linkedin",
    feature = "spotify",
    feature = "twitch",
    feature = "bitbucket"
))]

use laravel::auth::social::{self, Provider, User};
use laravel::http::Redirect;
use laravel::routing::{Params, Router};
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_socialite::{Socialite, SocialiteServiceProvider};

/// The extra-provider names this build enabled, in registration
/// order: `Socialite::drivers()` minus the framework built-ins and
/// Facebook.
fn enabled_providers() -> Vec<&'static str> {
    Socialite::drivers()
        .iter()
        .copied()
        .filter(|name| !matches!(*name, "google" | "github" | "microsoft" | "facebook"))
        .collect()
}

async fn redirect(Params(provider): Params<Provider>) -> laravel::Result<Redirect> {
    social::redirect(provider)
}

async fn callback(Params(provider): Params<Provider>) -> laravel::Result<String> {
    let user = social::user(provider).await?;
    Ok(format!(
        "{}:{}:{}",
        user.provider,
        user.id,
        user.verified_email().unwrap_or("unverified")
    ))
}

/// Minimal test application: the package provider and the two
/// social-login routes in the `web` group, which starts the session
/// the framework keeps the login state in.
fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("SOCIALITE_ROUTES", "false")
        .with_providers(|providers| {
            providers.add(SocialiteServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|route: &mut Router| {
                route.get("/auth/{provider}", redirect);
                route.get("/auth/{provider}/callback", callback);
            });
        })
        .create()
}

#[laravel::test(app = create_app)]
async fn enabled_providers_are_registered(app: Application) {
    // The fake replaces only registered providers, so a redirect
    // through it proves the driver was registered under that name.
    let fake = social::fake();
    for name in enabled_providers() {
        let response = app.get(format!("/auth/{name}")).await;
        response.assert_redirect();
        fake.assert_redirected(name);
    }
}

#[laravel::test(app = create_app)]
async fn callback_returns_the_mapped_user(app: Application) {
    let provider = enabled_providers()[0];
    let _fake = social::fake().with(
        provider,
        User::fake("1020304050")
            .name("Ada Lovelace")
            .verified_email("ada@example.com"),
    );
    let response = app.get(format!("/auth/{provider}/callback")).await;
    response.assert_ok();
    assert_eq!(
        response.text(),
        format!("{provider}:1020304050:ada@example.com")
    );
}

#[laravel::test(app = create_app)]
async fn unknown_provider_is_a_404(app: Application) {
    let _fake = social::fake();
    let response = app.get("/auth/not-a-provider").await;
    response.assert_not_found();
    let response = app.get("/auth/not-a-provider/callback").await;
    response.assert_not_found();
}

#[laravel::test(app = create_app)]
async fn denied_login_is_a_403(app: Application) {
    let provider = enabled_providers()[0];
    let _fake = social::fake().denied(provider);
    let response = app.get(format!("/auth/{provider}/callback")).await;
    response.assert_status(403);
}
