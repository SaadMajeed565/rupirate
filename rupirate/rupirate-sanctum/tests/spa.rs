//! SPA (cookie) authentication tests: the csrf-cookie endpoint,
//! session auth for first-party requests, the CSRF check on
//! state-changing requests, and the transient token.

use laravel::auth::{Auth, Authenticatable, Authenticate, Authenticated, RememberToken};
use laravel::container::Inject;
use laravel::cookie::EncryptCookies;
use laravel::hash::PasswordHash;
use laravel::http::{Json, Query};
use laravel::model::{create, model};
use laravel::testing::MakesHttpRequests;
use laravel::time::Timestamp;
use laravel::Application;
use rupirate_sanctum::{
    CheckAbilities, EnsureFrontendRequestsAreStateful, Sanctum, SanctumGuard,
    SanctumServiceProvider,
};

/// A model user, for the guard tests.
#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: i64,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Test application: the sanctum provider, a session guard, a
/// test-only login route (web), the provider's csrf-cookie route,
/// and API routes behind the stateful middleware + the guard.
fn create() -> Application {
    build(&[])
}

/// The same app with a wildcard stateful domain, the shape a
/// production SPA on a subdomain uses.
fn create_wildcard() -> Application {
    build(&[("SANCTUM_STATEFUL_DOMAINS", "*.example.com,localhost:3000")])
}

fn build(extra_env: &[(&str, &str)]) -> Application {
    let mut builder = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:");
    for (key, value) in extra_env {
        builder = builder.with_env(*key, *value);
    }
    builder
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SanctumServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<laravel::model::Users<User>>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(SanctumGuard::<User>::new()) });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/test-login", test_login);
            });
            routing.api(|route| {
                route
                    // EncryptCookies first: the session cookie is
                    // encrypted, and StartSession cannot read it
                    // otherwise.
                    .middleware(EncryptCookies::default())
                    .middleware(EnsureFrontendRequestsAreStateful)
                    .middleware(Authenticate::via::<SanctumGuard<User>>())
                    .group(|route| {
                        route.get("/me", me);
                        route.post("/me", update_me);
                        route.get("/token-info", token_info);
                        route
                            .middleware(CheckAbilities::new(["admin"]))
                            .group(|route| {
                                route.get("/admin", admin);
                            });
                    });
            });
        })
        .create()
}

async fn me(user: Authenticated<User>) -> String {
    user.0.email.clone()
}

async fn update_me() -> &'static str {
    "updated"
}

async fn admin() -> &'static str {
    "admin ok"
}

/// The current token, as the request sees it — for asserting the
/// transient token directly.
async fn token_info(sanctum: Inject<Sanctum>) -> Json<serde_json::Value> {
    let token = sanctum.current_token().await.ok().flatten();
    Json(serde_json::json!({
        "id": token.as_ref().map(|token| token.id),
        "is_transient": token.as_ref().map(|token| token.is_transient()),
        "abilities": token.as_ref().map(|token| token.abilities_list()),
        "tokenable_type": token.as_ref().map(|token| token.tokenable_type.clone()),
    }))
}

#[laravel::query]
struct LoginQuery {
    user_id: i64,
}

/// Test-only login: logs in a user by id, over GET so no CSRF
/// token is needed. This is test scaffolding, not a feature — it
/// uses the framework's real `Auth::login`, so the session is
/// genuinely established.
async fn test_login(auth: Auth<User>, Query(query): Query<LoginQuery>) -> laravel::Result<String> {
    let user = User::find(query.user_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("no such user"))?;
    auth.login(&user).await?;
    Ok("logged in".to_string())
}

/// The `users` table belongs to the application, not the package, so
/// the tests create it themselves.
async fn ensure_users_table() {
    let connection = laravel::db::default_connection().unwrap();
    if !connection.schema().has_table("users").await.unwrap() {
        connection
            .schema()
            .create("users", |table| {
                table.id();
                table.string("email").unique();
                table.string("password");
                table.string("remember_token").nullable();
                table.timestamps();
            })
            .await
            .unwrap();
    }
}

async fn make_user(email: &str) -> User {
    ensure_users_table().await;
    create!(User {
        email: email.to_owned(),
        password: laravel::hash::make("secret").await.unwrap(),
        remember_token: None,
    })
    .await
    .unwrap()
}

/// Log a user in and return the login response, so the test can
/// carry its session cookie to later requests.
async fn login(app: &Application, user: &User) -> laravel::testing::TestResponse {
    app.get(format!("/test-login?user_id={}", user.id)).await
}

/// The session's CSRF token, read back from the csrf-cookie
/// endpoint (the XSRF-TOKEN cookie, decrypted). The login
/// regenerates the token, so the test cannot know it in advance.
async fn csrf_token(app: &Application, login_response: &laravel::testing::TestResponse) -> String {
    app.get("/sanctum/csrf-cookie")
        .with_cookies_from(login_response)
        .await
        .assert_no_content()
        .cookie("XSRF-TOKEN")
        .expect("the csrf-cookie response sets the XSRF-TOKEN cookie")
}

#[laravel::test(app = create)]
async fn csrf_cookie_endpoint_returns_204_and_sets_xsrf_cookie(app: Application) {
    // A request that does not want JSON gets an empty 204.
    let response = app
        .get("/sanctum/csrf-cookie")
        .header("accept", "text/html")
        .await;
    response.assert_no_content();
    assert!(
        response.cookie("XSRF-TOKEN").is_some(),
        "the XSRF-TOKEN cookie is set"
    );

    // A request that wants JSON gets a JSON 204.
    app.get("/sanctum/csrf-cookie")
        .header("accept", "application/json")
        .await
        .assert_status(204)
        .assert_json(serde_json::json!([]));
}

#[laravel::test(app = create)]
async fn spa_session_authenticates_first_party_request(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;
    login_response.assert_ok().assert_see("logged in");

    // A first-party Origin (localhost:3000 is a default stateful
    // domain) authenticates from the session, with no bearer token.
    app.get("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .await
        .assert_ok()
        .assert_see("taylor@example.com");

    // The Referer header works too.
    app.get("/api/me")
        .with_cookies_from(&login_response)
        .header("referer", "http://localhost:3000/dashboard")
        .await
        .assert_ok()
        .assert_see("taylor@example.com");
}

#[laravel::test(app = create)]
async fn spa_session_does_not_authenticate_third_party_origin(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;

    // A third-party Origin must not ride the session.
    app.get("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://evil.example")
        .await
        .assert_unauthorized();

    // No Origin or Referer at all: not a frontend request, so the
    // session is never consulted.
    app.get("/api/me")
        .with_cookies_from(&login_response)
        .await
        .assert_unauthorized();
}

#[laravel::test(app = create)]
async fn spa_state_changing_request_needs_a_csrf_token(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;
    let token = csrf_token(&app, &login_response).await;

    // Test requests send `Sec-Fetch-Site: same-origin` by default,
    // which vouches for the request, so the token check is only
    // exercised when the request is cross-site.
    let cross_site = "cross-site";

    // A cross-site POST with a valid CSRF token works.
    app.post("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .header("sec-fetch-site", cross_site)
        .header("x-csrf-token", &token)
        .await
        .assert_ok()
        .assert_see("updated");

    // Without a token it is a 403, like the framework's own CSRF
    // check, and the X-CSRF-Error header tells it apart from an
    // authorization 403.
    app.post("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .header("sec-fetch-site", cross_site)
        .await
        .assert_status(403)
        .assert_header("x-csrf-error", "token-mismatch");

    // With a wrong token it is the same 403.
    app.post("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .header("sec-fetch-site", cross_site)
        .header("x-csrf-token", "not-the-token")
        .await
        .assert_status(403)
        .assert_header("x-csrf-error", "token-mismatch");

    // A GET (safe method) needs no token, even cross-site.
    app.get("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .header("sec-fetch-site", cross_site)
        .await
        .assert_ok();

    // `Sec-Fetch-Site: same-origin` vouches for the request, so no
    // token is needed.
    app.post("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .header("sec-fetch-site", "same-origin")
        .await
        .assert_ok()
        .assert_see("updated");
}

/// Percent-decode a cookie value from a Set-Cookie header (the
/// encrypted XSRF-TOKEN is base64, whose `+`, `/`, and `=` are
/// percent-encoded there).
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&value[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[laravel::test(app = create)]
async fn spa_state_changing_request_accepts_the_xsrf_header(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;
    // The raw (encrypted) XSRF-TOKEN cookie value, from the
    // Set-Cookie header. The value is percent-encoded there
    // (`%3D` for `=`), so it is decoded before use.
    let csrf_response = app
        .get("/sanctum/csrf-cookie")
        .with_cookies_from(&login_response)
        .await;
    let encrypted = csrf_response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with("XSRF-TOKEN="))
        .expect("the XSRF-TOKEN cookie is set")
        .trim_start_matches("XSRF-TOKEN=")
        .split(';')
        .next()
        .expect("the cookie has a value")
        .to_owned();
    let encrypted = percent_decode(&encrypted);

    app.post("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .header("sec-fetch-site", "cross-site")
        .header("x-xsrf-token", &encrypted)
        .await
        .assert_ok()
        .assert_see("updated");

    // An empty X-CSRF-TOKEN header counts as no token, like the
    // framework's own check, so the X-XSRF-TOKEN fallback applies.
    app.post("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .header("sec-fetch-site", "cross-site")
        .header("x-csrf-token", "")
        .header("x-xsrf-token", &encrypted)
        .await
        .assert_ok()
        .assert_see("updated");
}

#[laravel::test(app = create)]
async fn spa_transient_token_grants_every_ability(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;

    // The transient token carries `["*"]`, so a session request
    // passes an ability check no bearer token with `["read"]`
    // would pass.
    app.get("/api/admin")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .await
        .assert_ok()
        .assert_see("admin ok");
}

#[laravel::test(app = create)]
async fn spa_current_token_is_the_transient_token(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;

    // Inside a session-authenticated request, current_token is the
    // transient token: id 0, never stored, abilities `["*"]`.
    app.get("/api/token-info")
        .with_cookies_from(&login_response)
        .header("origin", "http://localhost:3000")
        .await
        .assert_ok()
        .assert_json_path("id", 0)
        .assert_json_path("is_transient", true)
        .assert_json_path("abilities", serde_json::json!(["*"]));
}

#[laravel::test(app = create)]
async fn bearer_token_still_works_without_an_origin(app: Application) {
    let sanctum = app.resolve::<Sanctum>().await;
    let user = make_user("taylor@example.com").await;
    let created = sanctum
        .create_token(&user, "api", &["read"], None)
        .await
        .unwrap();

    // Bearer auth does not need an Origin, and a first-party
    // Origin does not change it.
    app.get("/api/me")
        .header(
            "authorization",
            format!("Bearer {}", created.plain_text_token),
        )
        .await
        .assert_ok()
        .assert_see("taylor@example.com");
    app.get("/api/me")
        .header(
            "authorization",
            format!("Bearer {}", created.plain_text_token),
        )
        .header("origin", "http://localhost:3000")
        .await
        .assert_ok()
        .assert_see("taylor@example.com");
}

/// Security audit 2026-12-23: a wildcard stateful domain must match
/// the request's host, never text an attacker controls in the
/// Referer path, fragment, or userinfo. The attacker's page is on
/// evil.com; only its URL path mentions the stateful domain.
#[laravel::test(app = create_wildcard)]
async fn spa_wildcard_domain_cannot_be_spoofed_by_referer_text(app: Application) {
    let user = make_user("taylor@example.com").await;
    let login_response = login(&app, &user).await;

    // A genuine first-party subdomain still authenticates.
    app.get("/api/me")
        .with_cookies_from(&login_response)
        .header("referer", "https://app.example.com/dashboard")
        .await
        .assert_ok()
        .assert_see("taylor@example.com");

    for referer in [
        // The stateful domain appears only in the path.
        "https://evil.com/.example.com/",
        "https://evil.com/x.example.com/y",
        // Only in the fragment.
        "https://evil.com#@app.example.com/",
        // Only as userinfo; the host is evil.com.
        "https://app.example.com@evil.com/",
        "https://app.example.com:443@evil.com/",
        // A look-alike host that merely ends with the domain text.
        "https://fakeexample.com/",
        "https://app.example.com.evil.com/",
    ] {
        app.get("/api/me")
            .with_cookies_from(&login_response)
            .header("referer", referer)
            .await
            .assert_unauthorized();
    }

    // A third-party Origin is authoritative even when the Referer
    // claims to be first-party: the browser sends both, and the
    // session must not ride on the weaker claim.
    app.get("/api/me")
        .with_cookies_from(&login_response)
        .header("origin", "https://evil.com")
        .header("referer", "https://app.example.com/dashboard")
        .await
        .assert_unauthorized();
}
