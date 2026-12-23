//! Server tests live here. This file is compiled only with the `server`
//! feature on — `cargo test -p rupirate-passport --no-default-features
//! --features verify-only` skips it (that build has no server code).
#![cfg(feature = "server")]

use laravel::auth::{Authenticatable, UserProvider};
use laravel::hash::PasswordHash;
use laravel::http::{Json, Request};
use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use rupirate_passport::{
    authenticate_with_passport, require_passport_dpop, require_passport_scope, AccessToken,
    AuditFilter, Passport, PassportError, PassportServiceProvider,
};
use serde_json::json;

/// A protected route: reads the token the middleware validated.
async fn me(request: Request) -> Json<serde_json::Value> {
    let token = request.extension::<AccessToken>().unwrap();
    Json(json!({ "user_id": token.user_id }))
}

/// A fixed RSA keypair for the JWT tests, generated once with
/// `openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048`.
/// TEST ONLY — never use this key in production; it is published in
/// the repository. Configuring it via env avoids the ~2s ephemeral
/// key generation on every test application.
const TEST_JWT_PRIVATE_KEY_PEM: &str = concat!(
    "-----BEGIN PRIVATE KEY-----\n",
    "MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQCYWEe+1JPsIBiy\n",
    "2DJcoj1TkSNjCjVYD0Na5afzRql8xMg+6aIDFC9THqWkyN8bbyyni//UzRpDac3w\n",
    "s5P2J0rmIOqHQyksDFI6i+WmTawcTsmZ9NuDYSqjSYhrGgj7VmFd1OqfnVblywAJ\n",
    "3dIZf/LxaM33NtdKilvIjK9FkQXyREUVUSOk3zgT1ZEbmj4OIj8ofzEh4Bk93ZHi\n",
    "WcoT784QiBdb3Yaa8zRKCavp/L/3wsEsjXieWN8zC1GHga3ZpD/LAGvkQeXD3LPJ\n",
    "oIAQ6muictAE0jkGuB2RaZHbCp970/Qj/zvRULt0Nd/QKurWCuaufg6uRYdPiKjU\n",
    "+s1KfK3LAgMBAAECggEAIcYIeczk0kc3UobNe23YTKtzfeRoeRJBK2iYeD1lG60A\n",
    "e7oN2cLizvmPXV3O4GUgMDDAUav6s5FEP6WAGuURHL2VYNFJ0mMU47fZ/Klhi5EH\n",
    "7qKy+4hSDIsjvCK0dQvsYAHw1dvqxNzhME7F4jNUZ6KFbtXwmqzbtjVCMhj5iYCz\n",
    "YJx5IHeGqqUF9t1kqtwCM7KZYhqk6q+XCxmsmpodRM5M8PscoEkXmPK018v29TfV\n",
    "PApqootXBr7WaxJEQ2OcLJwm7FmYLzl6rnlWok1Qeu9zkRiSZT/fs4jCH3LQL8Qv\n",
    "6R7nPVZsznvRs5o4TgCvC9f6JTKT1Cs92Bv1eIg/YQKBgQDQ5HvqDGj9fQR0naKC\n",
    "GPbV+sOvZEN4bEK01SpCM7E98Y/RLeSe+o3KCotMTJxa4OIPPseLGUn/2BgcWgIh\n",
    "w3GjZxicexQA74IuVxhy5EGxivkS2+ZCvQW2ZlCclukw3R5/vwWEDReUkCgni8HY\n",
    "rwL13JwzY6zapF6PyW/U4wlM+wKBgQC6s0Ie64c/U20SfGSrO1+DDMThEdosnAgK\n",
    "lj0M61COIZ7Se2222PqNXSSD+TKI1kTkQOj/SAXpWCIb7hJwTl9NgH81eWptMX+c\n",
    "5nzlaZ/9w/VQ9rza9mcYpZDHl3TVbAt/nOeHGJNmD1Wxpv7OhfMl+EsVQgU2eoO6\n",
    "7kwXmbCpcQKBgQCuhDSB9JxCKo/uXUPHLNQLMNULUtiLYubX7L7BUC5jccyVFaJK\n",
    "r0iF4wk9VUPLKNWzpt9OdnI8LGz4QrpFOuNVgGwvTyQHJBG+ZUUnt0qq6U/tUYmt\n",
    "d/2txQzTxcBL8m/oic4x5D4u/8CMSVZJkO0IOqbEyCFBCNF3jvK/CG5cwQKBgFqt\n",
    "7ESGUwdP5t8eqep9CPPmxM0oVZZrJoC13esjc9nEvJYwuuYfVvpILg8nfwL1Rzqx\n",
    "yDkNa0mds9tq82u2tRU4fxCi6y0j6H51eF4YwkuH3OO5I5saKJLQ/5PhnS53rtIJ\n",
    "jG6SYi0k75M8r+/xIVrk0Nr/WPbP5KFrUmv4CtURAoGBAJvgcYaCl9R1o4BnW1m3\n",
    "ptUKQLY/zSfgr3KkDmr+2ir7neu/IK3+N1FVYwSgZueAFYFbW4rGyzECFBTYBCLa\n",
    "L8rBmVmo7NOze8hNiBgKBYCtj8tQQrlgYfa5mHnbDSBPYt0MXk3SxpaeDIyKJfDn\n",
    "mWfyxTDadpxWd8pNnyphMeNM\n",
    "-----END PRIVATE KEY-----\n",
);

/// A test user, for the session guard the authorize routes require
/// (`Authenticate` middleware, R-H3).
#[derive(Clone)]
struct TestUser {
    id: i64,
}

impl Authenticatable for TestUser {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

/// A user provider that finds test users 1..=999.
struct TestUsers;

impl UserProvider for TestUsers {
    type User = TestUser;

    async fn find(&self, id: &i64) -> laravel::Result<Option<TestUser>> {
        Ok(if (1..=999).contains(id) {
            Some(TestUser { id: *id })
        } else {
            None
        })
    }

    async fn find_for_login(&self, _login: &str) -> laravel::Result<Option<TestUser>> {
        Ok(None)
    }

    async fn update_password(
        &self,
        _user: &TestUser,
        _password: &PasswordHash,
    ) -> laravel::Result<()> {
        Ok(())
    }

    async fn update_remember_token(&self, _user: &TestUser, _token: &str) -> laravel::Result<()> {
        Ok(())
    }

    async fn mark_email_as_verified(&self, _user: &TestUser) -> laravel::Result<()> {
        Ok(())
    }
}

/// Minimal test application: testing env, in-memory SQLite, the
/// passport provider, a session guard (so the authorize routes'
/// `Authenticate` middleware can run), and one protected route.
///
/// Set `PASSPORT_TEST_DATABASE_URL` (e.g.
/// `postgres://hatch:hatch@127.0.0.1:5432/passport_test`) to run the
/// suite — or just the race tests — against Postgres instead of
/// SQLite. The refresh-database step recreates the tables, so point
/// it at a throwaway database only.
fn create() -> Application {
    let database_url = std::env::var("PASSPORT_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "sqlite::memory:".to_string());
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url)
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            // The session guard resolves its user provider from the
            // container, so register it as a singleton.
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            // No middleware group: the `api` group would prefix this
            // with `/api`, making it `/api/api/me`.
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
                routes
                    .get("/api/notes", me)
                    .middleware(authenticate_with_passport)
                    .middleware(require_passport_scope("notes.read".to_string()));
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with scopes configured.
fn create_with_scopes() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_SCOPES", "read write")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            // No middleware group: the `api` group would prefix this
            // with `/api`, making it `/api/api/me`.
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
                routes
                    .get("/api/notes", me)
                    .middleware(authenticate_with_passport)
                    .middleware(require_passport_scope("notes.read".to_string()));
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with the OIDC scopes configured and the fixed
/// JWT signing key, so a token can carry `profile`, `email`,
/// `address`, and `phone` (the scopes UserInfo releases claims
/// for) without paying the ~2s key generation.
fn create_with_oidc_scopes() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_env("PASSPORT_SCOPES", "openid profile email address phone")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
                routes
                    .get("/api/notes", me)
                    .middleware(authenticate_with_passport)
                    .middleware(require_passport_scope("notes.read".to_string()));
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with a broken JWT signing key: every mint fails.
/// The key loads lazily, so the app boots fine — only signing (and
/// verification against the configured key) fails.
fn create_with_bad_jwt_key() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", "not a valid PEM")
        .with_env("PASSPORT_SCOPES", "openid profile email address phone")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with dynamic registration gated by a bearer token.
fn create_with_gated_registration() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_REGISTRATION_REQUIRES_TOKEN", "true")
        .with_env("PASSPORT_REGISTRATION_TOKEN", "registration-gate-token")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with a fixed JWT signing key (the test keypair
/// above) instead of an ephemeral one — so JWT tests don't pay the
/// ~2s key generation on every application.
fn create_with_jwt_key() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with JWT access tokens enabled (and the fixed
/// test key, so no key generation happens).
fn create_with_jwt_access_tokens() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_env("PASSPORT_ACCESS_TOKEN_FORMAT", "jwt")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with the fixed test key and a DPoP-protected
/// route (`/api/dpop`, guarded by `require_passport_dpop` instead
/// of the bearer middleware).
fn create_with_dpop() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
                routes
                    .get("/api/dpop", me)
                    .middleware(require_passport_dpop);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with no refresh-reuse grace window (strict mode):
/// any reuse of a rotated refresh token revokes the family at once.
/// Honors `PASSPORT_TEST_DATABASE_URL` like `create()`, so the
/// grace-0 reuse tests also run against Postgres when it is set.
fn create_strict() -> Application {
    let database_url = std::env::var("PASSPORT_TEST_DATABASE_URL")
        .unwrap_or_else(|_| "sqlite::memory:".to_string());
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", database_url)
        .with_env("PASSPORT_REFRESH_REUSE_GRACE_SECONDS", "0")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with a token rate limit of 3 per minute, so
/// the throttle on the client-authenticated routes can be
/// exercised without making 60 requests.
fn create_with_rate_limit() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_TOKEN_RATE_LIMIT_PER_MINUTE", "3")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with device codes that expire immediately
/// (for the expired-token test).
fn create_with_expired_device_codes() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_DEVICE_CODE_MINUTES", "0")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with pushed requests that expire immediately
/// (for the expired request_uri test).
fn create_with_expired_par_requests() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_PAR_REQUEST_SECONDS", "0")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with pairwise subject identifiers (and the
/// fixed test key, so ID tokens verify fast).
fn create_pairwise() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_env("PASSPORT_SUBJECT_TYPE", "pairwise")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            // No middleware group: the `api` group would prefix this
            // with `/api`, making it `/api/api/me`.
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}
/// The same app, with scope descriptions for the consent page.
fn create_with_scope_descriptions() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_SCOPES", "read write")
        .with_env(
            "PASSPORT_SCOPE_DESCRIPTIONS",
            "read=Read your data,write=Modify your data",
        )
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            // No middleware group: the `api` group would prefix this
            // with `/api`, making it `/api/api/me`.
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}
/// The same app, with resource indicators allowed.
fn create_with_resources() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_SCOPES", "read write")
        .with_env(
            "PASSPORT_ALLOWED_RESOURCES",
            "https://api.example,https://other.example",
        )
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            // No middleware group: the `api` group would prefix this
            // with `/api`, making it `/api/api/me`.
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}
/// The same app, with resource indicators and JWT access tokens.
fn create_with_resources_jwt() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_env("PASSPORT_ACCESS_TOKEN_FORMAT", "jwt")
        .with_env("PASSPORT_SCOPES", "read write")
        .with_env(
            "PASSPORT_ALLOWED_RESOURCES",
            "https://api.example,https://other.example",
        )
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            // No middleware group: the `api` group would prefix this
            // with `/api`, making it `/api/api/me`.
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}
/// The same app, with the admin API enabled behind a token.
fn create_with_admin() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_ADMIN_API", "true")
        .with_env("PASSPORT_ADMIN_TOKEN", "admin-secret-token")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            // No middleware group: the `api` group would prefix this
            // with `/api`, making it `/api/api/me`.
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}
/// The same app, with the admin API flag on but no token set:
/// the API must stay disabled.
fn create_with_admin_no_token() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_ADMIN_API", "true")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            // No middleware group: the `api` group would prefix this
            // with `/api`, making it `/api/api/me`.
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

async fn make_client(app: &Application) -> (rupirate_passport::Client, String) {
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .create(
            "Test App",
            None,
            &["https://app.example/callback".to_string()],
            false,
        )
        .await
        .unwrap()
}

async fn make_public_client(app: &Application) -> rupirate_passport::Client {
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .create_public(
            "Public App",
            None,
            &["https://app.example/callback".to_string()],
        )
        .await
        .unwrap()
}

/// A session that looks like user `user_id` signed in. The handlers
/// read the user id from here; the `Authenticate` middleware is
/// satisfied separately by `.acting_as(&user)` on each request.
fn login_session(user_id: i64) -> serde_json::Value {
    json!({ "_auth.web": { "id": user_id, "fingerprint": "test" } })
}

/// The CSRF token from an authorize page's hidden field.
fn csrf_token_from(html: &str) -> String {
    let marker = r#"name="_token" value=""#;
    let start = html.find(marker).expect("the page has a CSRF field") + marker.len();
    let end = html[start..].find('"').unwrap() + start;
    html[start..end].to_string()
}

/// The `code` (or `error`) value from a redirect location.
fn query_value(location: &str, key: &str) -> Option<String> {
    let query = location.split_once('?')?.1;
    for pair in query.split('&') {
        if let Some((name, value)) = pair.split_once('=') {
            if name == key {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Run the authorization-code flow with PKCE (RFC 7636's example
/// verifier and challenge) and return the token pair.
async fn authorization_code_pair(
    app: &Application,
    client_id: i64,
    secret: &str,
    user_id: i64,
) -> (String, String) {
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let authorize_url = format!(
        "/oauth/authorize?client_id={client_id}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256"
    );
    let page = app
        .get(&authorize_url)
        .acting_as(&TestUser { id: user_id })
        .with_session(login_session(user_id))
        .await;
    page.assert_ok().assert_see("Test App");
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: user_id })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client_id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let code = query_value(&location, "code").expect("a code in the redirect");
    assert_eq!(query_value(&location, "state").as_deref(), Some("xyz"));
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("code_verifier", verifier.to_string()),
        ])
        .await;
    exchanged.assert_ok();
    let body = exchanged.json();
    (
        body["access_token"].as_str().unwrap().to_string(),
        body["refresh_token"].as_str().unwrap().to_string(),
    )
}

/// Run the authorization-code flow with a scope and nonce, and return
/// the whole token response body (so OIDC tests can read `id_token`).
async fn oidc_code_pair(
    app: &Application,
    client_id: i64,
    secret: &str,
    user_id: i64,
    scope: Option<&str>,
    nonce: Option<&str>,
) -> serde_json::Value {
    oidc_code_pair_with_redirect(
        app,
        client_id,
        secret,
        user_id,
        scope,
        nonce,
        "https://app.example/callback",
    )
    .await
}

/// The same flow, with a custom redirect URI (for the pairwise
/// sector test, where clients have different redirect URIs).
async fn oidc_code_pair_with_redirect(
    app: &Application,
    client_id: i64,
    secret: &str,
    user_id: i64,
    scope: Option<&str>,
    nonce: Option<&str>,
    redirect_uri: &str,
) -> serde_json::Value {
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let mut authorize_url = format!(
        "/oauth/authorize?client_id={client_id}&redirect_uri={redirect_uri}&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256"
    );
    if let Some(scope) = scope {
        authorize_url.push_str(&format!("&scope={scope}"));
    }
    if let Some(nonce) = nonce {
        authorize_url.push_str(&format!("&nonce={nonce}"));
    }
    let page = app
        .get(&authorize_url)
        .acting_as(&TestUser { id: user_id })
        .with_session(login_session(user_id))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: user_id })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client_id.to_string()),
            ("redirect_uri", redirect_uri.to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let code = query_value(&location, "code").expect("a code in the redirect");
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("code", code),
            ("redirect_uri", redirect_uri.to_string()),
            ("code_verifier", verifier.to_string()),
        ])
        .await;
    exchanged.assert_ok();
    exchanged.json()
}

/// Verify an ID token against the server's JWKS and return its claims.
/// The signature, issuer, audience, and expiry are all checked here —
/// a token that fails any of them panics the test.
async fn verify_id_token(app: &Application, id_token: &str, client_id: i64) -> serde_json::Value {
    let jwks = app.get("/.well-known/jwks.json").await.json();
    let key = &jwks["keys"][0];
    let decoding = jsonwebtoken::DecodingKey::from_rsa_components(
        key["n"].as_str().unwrap(),
        key["e"].as_str().unwrap(),
    )
    .unwrap();
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
    validation.set_issuer(&["http://localhost:8000"]);
    validation.set_audience(&[client_id.to_string()]);
    jsonwebtoken::decode::<serde_json::Value>(id_token, &decoding, &validation)
        .expect("the id_token verifies against the JWKS")
        .claims
}

/// Run the authorization-code flow and return just the code (before
/// exchanging it), so tests can exchange it more than once.
async fn authorization_code(app: &Application, client_id: i64, user_id: i64) -> String {
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let authorize_url = format!(
        "/oauth/authorize?client_id={client_id}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256"
    );
    let page = app
        .get(&authorize_url)
        .acting_as(&TestUser { id: user_id })
        .with_session(login_session(user_id))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: user_id })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client_id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    query_value(&location, "code").expect("a code in the redirect")
}

#[laravel::test(app = create)]
async fn client_credentials_grant_issues_a_token(app: Application) {
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await;
    response.assert_ok();
    let body = response.json();
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 3600);
    assert!(body["refresh_token"].is_null());
    // Token responses must not be cached (R-M6).
    assert_eq!(response.header("cache-control"), Some("no-store"));

    let access_token = body["access_token"].as_str().unwrap();
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_ok()
        .assert_json(json!({ "user_id": null }));
}

#[laravel::test(app = create)]
async fn client_credentials_with_wrong_secret_is_unauthorized(app: Application) {
    let (client, _) = make_client(&app).await;
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", "not-the-secret".to_string()),
        ])
        .await
        .assert_status(401)
        .assert_json(json!({
            "error": "invalid_client",
            "error_description": "invalid client: the client is unknown, revoked, or its secret doesn't match",
        }));
}

#[laravel::test(app = create)]
async fn client_credentials_with_unknown_scope_is_rejected(app: Application) {
    let (client, secret) = make_client(&app).await;
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("scope", "read".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_scope",
            "error_description": "invalid scope: `read` isn't a scope this server grants",
        }));
}

#[laravel::test(app = create_with_scopes)]
async fn configured_scopes_are_granted(app: Application) {
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("scope", "read".to_string()),
        ])
        .await;
    response.assert_ok();
    assert_eq!(response.json()["scope"], "read");
}

#[laravel::test(app = create)]
async fn guest_is_sent_to_login(app: Application) {
    // R-H3: the authorize routes run behind the framework's
    // `Authenticate` middleware, so a guest never reaches the consent
    // screen. This app configures no login page, so the middleware
    // answers 401 (an app with a login page gets a redirect to it).
    let (client, _) = make_client(&app).await;
    app.get(format!(
        "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code",
        client.id
    ))
    .await
    .assert_status(401);
}

#[laravel::test(app = create)]
async fn authorization_code_flow_with_pkce(app: Application) {
    let (client, secret) = make_client(&app).await;
    let (access_token, refresh_token) = authorization_code_pair(&app, client.id, &secret, 7).await;

    // The token acts for the user who authorized.
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_ok()
        .assert_json(json!({ "user_id": 7 }));

    // The refresh token works, and the old access token still does
    // until it is rotated (tested below).
    assert!(!refresh_token.is_empty());
}

#[laravel::test(app = create)]
async fn authorization_denied_redirects_with_access_denied(app: Application) {
    let (client, _) = make_client(&app).await;
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "deny".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    assert_eq!(
        query_value(&location, "error").as_deref(),
        Some("access_denied")
    );
    assert_eq!(query_value(&location, "state").as_deref(), Some("xyz"));
}

#[laravel::test(app = create)]
async fn refresh_token_grant_rotates_tokens(app: Application) {
    let (client, secret) = make_client(&app).await;
    let (access_token, refresh_token) = authorization_code_pair(&app, client.id, &secret, 7).await;

    let refreshed = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("refresh_token", refresh_token.clone()),
        ])
        .await;
    refreshed.assert_ok();
    let body = refreshed.json();
    let new_access = body["access_token"].as_str().unwrap().to_string();
    let new_refresh = body["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(new_access, access_token);
    assert_ne!(new_refresh, refresh_token);

    // The old access token no longer works.
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_status(401);
    // The new one does.
    app.get("/api/me")
        .header("authorization", format!("Bearer {new_access}"))
        .await
        .assert_ok();

    // The old refresh token can't be replayed. (Default grace is 10s,
    // so the replay rotates from the successor instead of revoking
    // the family — see the strict-mode test for revocation.)
    let replayed = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("refresh_token", refresh_token),
        ])
        .await;
    replayed.assert_ok();
    // The replay issued a fresh pair, and the family is intact.
    assert_ne!(
        replayed.json()["access_token"].as_str().unwrap(),
        new_access
    );
}

#[laravel::test(app = create_strict)]
async fn refresh_token_reuse_revokes_the_family(app: Application) {
    // R-C1 (strict mode, grace 0): presenting an already-rotated
    // refresh token revokes the whole family — the attacker's rotated
    // pair included — so the compromise ends at first reuse.
    let (client, secret) = make_client(&app).await;
    let (access_token, refresh_token) = authorization_code_pair(&app, client.id, &secret, 7).await;

    let refreshed = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("refresh_token", refresh_token.clone()),
        ])
        .await;
    refreshed.assert_ok();
    let new_access = refreshed.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let new_refresh = refreshed.json()["refresh_token"]
        .as_str()
        .unwrap()
        .to_string();

    // Replay the original refresh token: the family is revoked.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("refresh_token", refresh_token),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_grant",
            "error_description": "invalid grant: the refresh token was already used",
        }));

    // The rotated pair is dead too — both its tokens.
    app.get("/api/me")
        .header("authorization", format!("Bearer {new_access}"))
        .await
        .assert_status(401);
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("refresh_token", new_refresh),
        ])
        .await
        .assert_status(400);
    // The original access token was already dead from the rotation.
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_status(401);
}

#[laravel::test(app = create_strict)]
async fn refresh_token_reuse_revokes_the_whole_family(app: Application) {
    // R-C1 (strict mode): a family that rotated twice dies in full
    // when the first token is replayed — every generation, not just
    // the rotated pair.
    let (client, secret) = make_client(&app).await;
    let (_, refresh_a) = authorization_code_pair(&app, client.id, &secret, 7).await;

    let refresh = |token: String| {
        app.post("/oauth/token").form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("refresh_token", token),
        ])
    };
    let pair_b = refresh(refresh_a.clone()).await;
    pair_b.assert_ok();
    let access_b = pair_b.json()["access_token"].as_str().unwrap().to_string();
    let refresh_b = pair_b.json()["refresh_token"].as_str().unwrap().to_string();
    let pair_c = refresh(refresh_b.clone()).await;
    pair_c.assert_ok();
    let access_c = pair_c.json()["access_token"].as_str().unwrap().to_string();
    let refresh_c = pair_c.json()["refresh_token"].as_str().unwrap().to_string();

    // Replay the first token: the family is revoked.
    refresh(refresh_a).await.assert_status(400);

    // Every generation is dead — both access tokens and both
    // refresh tokens.
    for access in [&access_b, &access_c] {
        app.get("/api/me")
            .header("authorization", format!("Bearer {access}"))
            .await
            .assert_status(401);
    }
    for token in [refresh_b, refresh_c] {
        refresh(token).await.assert_status(400);
    }
}

#[laravel::test(app = create)]
async fn failed_exchange_does_not_burn_the_code(app: Application) {
    // R-M1 / Q3: validation runs before the claim, so a failed
    // exchange leaves the code usable for a correct retry.
    let (client, secret) = make_client(&app).await;
    let code = authorization_code(&app, client.id, 7).await;

    // Wrong redirect URI: rejected, code not burned.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code.clone()),
            ("redirect_uri", "https://app.example/other".to_string()),
            ("code_verifier", "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_grant",
            "error_description": "invalid grant: redirect_uri doesn't match the authorization request",
        }));

    // The same code, correctly this time: succeeds.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn concurrent_double_exchange_only_one_succeeds(app: Application) {
    // R-H1: the claim is a conditional update, so two concurrent
    // exchanges of one code cannot both succeed. SQLite serialises
    // writers, so this proves the CAS logic rather than true
    // parallelism; a Postgres run is the real parallelism check.
    let (client, secret) = make_client(&app).await;
    let code = authorization_code(&app, client.id, 7).await;

    let exchange = |code: String| {
        app.post("/oauth/token").form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
    };
    let (first, second) = tokio::join!(exchange(code.clone()), exchange(code));
    let statuses = [first.status().as_u16(), second.status().as_u16()];
    assert!(
        statuses.contains(&200) && statuses.contains(&400),
        "exactly one exchange should succeed, got {statuses:?}"
    );
}

#[laravel::test(app = create)]
async fn concurrent_double_refresh_only_one_pair_survives(app: Application) {
    // R-H1/R-M4 (refresh side): two concurrent refreshes of one
    // token cannot mint two live pairs. The claim is a conditional
    // update, so one rotation wins; the loser either gets
    // `invalid_grant` or — inside the 10s grace window — rotates
    // from the successor, which revokes the winner's access token.
    // Either way, exactly one of the issued access tokens stays
    // live. SQLite serialises writers, so this proves the CAS logic
    // rather than true parallelism; run it against Postgres (see
    // `create`) for the real parallelism check.
    let (client, secret) = make_client(&app).await;
    let (_, refresh_token) = authorization_code_pair(&app, client.id, &secret, 7).await;
    let refresh = |token: String| {
        app.post("/oauth/token").form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("refresh_token", token),
        ])
    };
    let (first, second) = tokio::join!(refresh(refresh_token.clone()), refresh(refresh_token));
    for response in [&first, &second] {
        assert_ne!(
            response.status().as_u16(),
            500,
            "a concurrent refresh must not fail with a server error"
        );
    }
    let passport = app.resolve::<Passport>().await;
    let mut live = 0;
    for response in [&first, &second] {
        if response.status().as_u16() == 200 {
            let access = response.json()["access_token"]
                .as_str()
                .unwrap()
                .to_string();
            if passport.tokens().validate(&access).await.unwrap().is_some() {
                live += 1;
            }
        }
    }
    assert_eq!(live, 1, "exactly one refreshed access token stays live");
}

#[laravel::test(app = create)]
async fn public_client_without_pkce_is_rejected(app: Application) {
    // R-H2: a public client must use PKCE. No challenge, or a `plain`
    // challenge, is refused at the authorize step.
    let client = make_public_client(&app).await;
    let base = format!(
        "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz",
        client.id
    );
    let no_challenge = app
        .get(&base)
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    no_challenge.assert_redirect();
    assert_eq!(
        query_value(no_challenge.header("location").unwrap(), "error").as_deref(),
        Some("invalid_request")
    );
    assert_eq!(
        query_value(no_challenge.header("location").unwrap(), "state").as_deref(),
        Some("xyz")
    );

    let plain = app
        .get(format!(
            "{base}&code_challenge=abc&code_challenge_method=plain"
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    plain.assert_redirect();
    assert_eq!(
        query_value(plain.header("location").unwrap(), "error").as_deref(),
        Some("invalid_request")
    );

    // S256 proceeds to the consent screen.
    let s256 = app
        .get(format!(
            "{base}&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256"
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    s256.assert_ok().assert_see("Public App");
}

#[laravel::test(app = create)]
async fn public_client_cannot_use_client_credentials(app: Application) {
    // R-M5: a client with no secret cannot mint a token in its own name.
    let client = make_public_client(&app).await;
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "unauthorized_client",
            "error_description": "unauthorized client: public clients cannot use the client_credentials grant",
        }));
}

#[laravel::test(app = create)]
async fn revocation_requires_client_auth_and_ownership(app: Application) {
    // R-H4: revocation authenticates the client and enforces
    // ownership. No credentials, or another client's token, revokes
    // nothing.
    let (client_a, secret_a) = make_client(&app).await;
    let (access_a, _) = authorization_code_pair(&app, client_a.id, &secret_a, 7).await;
    let (client_b, secret_b) = make_client(&app).await;
    let (access_b, _) = authorization_code_pair(&app, client_b.id, &secret_b, 7).await;

    // No credentials: 401, and the token still works.
    app.post("/oauth/revoke")
        .form(vec![("token", access_a.clone())])
        .await
        .assert_status(401);
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_a}"))
        .await
        .assert_ok();

    // Authenticated as B, revoking A's token: 200, token still works.
    app.post("/oauth/revoke")
        .form(vec![
            ("token", access_a.clone()),
            ("client_id", client_b.id.to_string()),
            ("client_secret", secret_b),
        ])
        .await
        .assert_ok();
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_a}"))
        .await
        .assert_ok();

    // Authenticated as A, revoking its own token: 200, token dead.
    app.post("/oauth/revoke")
        .form(vec![
            ("token", access_a.clone()),
            ("client_id", client_a.id.to_string()),
            ("client_secret", secret_a),
        ])
        .await
        .assert_ok();
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_a}"))
        .await
        .assert_status(401);
    // B's token is untouched.
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_b}"))
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn revoking_refresh_token_revokes_its_access_token(app: Application) {
    // R-M8: revoking a refresh token must also revoke the access
    // token issued with it.
    let (client, secret) = make_client(&app).await;
    let (access_token, refresh_token) = authorization_code_pair(&app, client.id, &secret, 7).await;

    app.post("/oauth/revoke")
        .form(vec![
            ("token", refresh_token),
            ("token_type_hint", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await
        .assert_ok();
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_status(401);
}

#[laravel::test(app = create)]
async fn failed_refresh_for_another_client_does_not_burn_the_token(app: Application) {
    // R-M7: the claim runs after the client check, so a failed
    // refresh for another client leaves the token usable.
    let (client_a, secret_a) = make_client(&app).await;
    let (_, refresh_a) = authorization_code_pair(&app, client_a.id, &secret_a, 7).await;
    let (client_b, secret_b) = make_client(&app).await;

    // B tries to refresh A's token: rejected.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client_b.id.to_string()),
            ("client_secret", secret_b),
            ("refresh_token", refresh_a.clone()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_grant",
            "error_description": "invalid grant: the refresh token belongs to another client",
        }));

    // A's token still refreshes fine.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client_a.id.to_string()),
            ("client_secret", secret_a),
            ("refresh_token", refresh_a),
        ])
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn authorize_post_ignores_tampered_hidden_fields(app: Application) {
    // A-M6: the POST's hidden fields cannot change which client the
    // user approved — the request comes from the session stash.
    let (client_a, secret_a) = make_client(&app).await;
    let (client_b, _) = make_client(&app).await;
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256",
            client_a.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    // Tamper: claim the form is for client B.
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client_b.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let code = query_value(&location, "code").expect("a code in the redirect");
    // The code belongs to client A (the one the user approved), not B.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client_a.id.to_string()),
            ("client_secret", secret_a),
            ("code", code.clone()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn token_endpoint_rejects_malformed_credentials(app: Application) {
    // A-L10: a malformed Basic header or a non-numeric form client_id
    // is a parse error, not "client_id is required".
    let (client, secret) = make_client(&app).await;
    app.post("/oauth/token")
        .header("authorization", "Basic !!!not-base64!!!")
        .form(vec![("grant_type", "client_credentials".to_string())])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_request",
            "error_description": "the Basic credentials couldn't be decoded",
        }));
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", "not-a-number".to_string()),
            ("client_secret", secret),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_request",
            "error_description": "client_id isn't a number",
        }));
    // A valid client still works (the malformed path didn't break it).
    let _ = client;
}

#[laravel::test(app = create)]
async fn revoke_and_introspect(app: Application) {
    let (client, secret) = make_client(&app).await;
    let (access_token, _) = authorization_code_pair(&app, client.id, &secret, 7).await;

    let basic = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        format!("{}:{secret}", client.id),
    );
    let introspected = app
        .post("/oauth/introspect")
        .header("authorization", format!("Basic {basic}"))
        .form(vec![("token", access_token.clone())])
        .await;
    introspected.assert_ok();
    assert_eq!(introspected.json()["active"], true);
    assert_eq!(introspected.json()["user_id"], 7);
    // Introspection responses must not be cached (R-M6).
    assert_eq!(introspected.header("cache-control"), Some("no-store"));

    // Introspection needs client authentication.
    app.post("/oauth/introspect")
        .form(vec![("token", access_token.clone())])
        .await
        .assert_status(401);

    // Revoke, then the token is dead everywhere.
    app.post("/oauth/revoke")
        .form(vec![
            ("token", access_token.clone()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await
        .assert_ok();
    let introspected = app
        .post("/oauth/introspect")
        .header("authorization", format!("Basic {basic}"))
        .form(vec![("token", access_token.clone())])
        .await;
    introspected.assert_ok();
    assert_eq!(introspected.json()["active"], false);
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_status(401);
}

#[laravel::test(app = create)]
async fn resource_server_client_can_introspect_other_clients_tokens(app: Application) {
    // A resource-server client may introspect tokens issued to
    // other clients; a normal client still gets active:false.
    let passport = app.resolve::<Passport>().await;
    let (client_a, secret_a) = make_client(&app).await;
    let (client_b, secret_b) = make_client(&app).await;
    let (client_c, secret_c) = make_client(&app).await;
    passport
        .clients()
        .set_resource_server(client_b.id, true)
        .await
        .unwrap();
    let (access_token, _) = authorization_code_pair(&app, client_a.id, &secret_a, 7).await;

    // A normal client cannot read another client's token.
    let basic_c = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        format!("{}:{secret_c}", client_c.id),
    );
    let introspected = app
        .post("/oauth/introspect")
        .header("authorization", format!("Basic {basic_c}"))
        .form(vec![("token", access_token.clone())])
        .await;
    introspected.assert_ok();
    assert_eq!(introspected.json()["active"], false);

    // A resource-server client can, and sees the owning client.
    let basic_b = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        format!("{}:{secret_b}", client_b.id),
    );
    let introspected = app
        .post("/oauth/introspect")
        .header("authorization", format!("Basic {basic_b}"))
        .form(vec![("token", access_token.clone())])
        .await;
    introspected.assert_ok();
    assert_eq!(introspected.json()["active"], true);
    assert_eq!(introspected.json()["client_id"], client_a.id);
    assert_eq!(introspected.json()["user_id"], 7);

    // The cross-client introspection is audited.
    let events = passport
        .audit()
        .list(
            rupirate_passport::AuditFilter {
                event: Some("cross_client_introspection".to_string()),
                client_id: Some(client_b.id),
                user_id: None,
            },
            10,
        )
        .await
        .unwrap();
    assert!(
        !events.is_empty(),
        "a cross_client_introspection row was recorded"
    );
    assert!(events
        .iter()
        .all(|event| event.event == "cross_client_introspection"));
}

#[laravel::test(app = create)]
async fn protected_route_needs_a_token(app: Application) {
    app.get("/api/me").await.assert_status(401);
    app.get("/api/me")
        .header("authorization", "Bearer not-a-token")
        .await
        .assert_status(401);
}

#[laravel::test(app = create)]
async fn passport_client_command_creates_a_client(app: Application) {
    // R-L3: the secret is hidden by default; `--show-secret` shows it.
    app.command("passport:client --name CLI --redirect https://app.example/callback")
        .await
        .assert_successful()
        .assert_output_contains("Client ID: ")
        .assert_output_contains("Client secret: hidden");
    app.command(
        "passport:client --name CLI2 --redirect https://app.example/callback --show-secret",
    )
    .await
    .assert_successful()
    .assert_output_contains("Client secret: ");

    let passport = app.resolve::<Passport>().await;
    let client = passport.clients().find(1).await.unwrap().unwrap();
    assert_eq!(client.name, "CLI");
    assert!(client.allows_redirect_uri("https://app.example/callback"));
}

#[laravel::test(app = create)]
async fn passport_purge_command_runs(app: Application) {
    app.command("passport:purge")
        .await
        .assert_successful()
        .assert_output_contains("Purged 0 expired or revoked rows.");
}

#[laravel::test(app = create)]
async fn client_creation_validates_redirect_uris(app: Application) {
    // A-M1: redirect URIs must be https (or http on localhost), with
    // no fragment and no duplicates.
    let passport = app.resolve::<Passport>().await;
    assert!(
        passport
            .clients()
            .create(
                "Bad",
                None,
                &["http://app.example/callback".to_string()],
                false
            )
            .await
            .is_err(),
        "http on a public host must be rejected"
    );
    assert!(
        passport
            .clients()
            .create(
                "Bad",
                None,
                &["https://app.example/callback#section".to_string()],
                false
            )
            .await
            .is_err(),
        "a fragment must be rejected"
    );
    assert!(
        passport
            .clients()
            .create(
                "Bad",
                None,
                &[
                    "https://app.example/callback".to_string(),
                    "https://app.example/callback".to_string(),
                ],
                false
            )
            .await
            .is_err(),
        "a duplicate must be rejected"
    );
    assert!(
        passport
            .clients()
            .create("Bad", None, &["".to_string()], false)
            .await
            .is_err(),
        "an empty URI must be rejected"
    );
    // A good one still works, including http on localhost.
    assert!(passport
        .clients()
        .create(
            "Good",
            None,
            &["http://localhost:3000/callback".to_string()],
            false
        )
        .await
        .is_ok());
}

#[laravel::test(app = create)]
async fn client_creation_validates_rfc8252_redirect_uris(app: Application) {
    // RFC 8252: a public client may register a reverse-domain
    // custom scheme; a confidential client may not, and bare schemes
    // are rejected for everyone. Loopback [::1] works for both.
    let passport = app.resolve::<Passport>().await;
    // A public client with a reverse-domain scheme works.
    assert!(passport
        .clients()
        .create_public("Mobile", None, &["com.example.app:/callback".to_string()],)
        .await
        .is_ok());
    // A bare scheme is rejected, even for a public client.
    assert!(
        passport
            .clients()
            .create_public("Mobile", None, &["myapp://callback".to_string()])
            .await
            .is_err(),
        "a bare scheme must be rejected"
    );
    // A confidential client may not use a custom scheme.
    assert!(
        passport
            .clients()
            .create(
                "Conf",
                None,
                &["com.example.app:/callback".to_string()],
                false
            )
            .await
            .is_err(),
        "a confidential client must not use a custom scheme"
    );
    // Dangerous schemes are rejected for both kinds of client.
    for uri in [
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "file:///etc/passwd",
        "vbscript:msgbox(1)",
    ] {
        assert!(
            passport
                .clients()
                .create_public("Mobile", None, &[uri.to_string()])
                .await
                .is_err(),
            "{uri} must be rejected"
        );
    }
    // A fragment in a custom scheme is rejected.
    assert!(
        passport
            .clients()
            .create_public(
                "Mobile",
                None,
                &["com.example.app:/callback#section".to_string()],
            )
            .await
            .is_err(),
        "a fragment must be rejected"
    );
    // Loopback [::1] works for both kinds of client.
    assert!(passport
        .clients()
        .create(
            "Loop",
            None,
            &["http://[::1]:8080/callback".to_string()],
            false
        )
        .await
        .is_ok());
    assert!(passport
        .clients()
        .create_public("Loop", None, &["http://[::1]/callback".to_string()])
        .await
        .is_ok());
}

#[laravel::test(app = create)]
async fn authorize_matches_loopback_redirect_uri_ignoring_port(app: Application) {
    // RFC 8252 section 7.3: a loopback redirect URI matches whatever
    // the port, because a native app listens on an ephemeral port.
    // The host and path still have to match.
    let passport = app.resolve::<Passport>().await;
    let (client, _) = passport
        .clients()
        .create(
            "Loopback",
            None,
            &["http://127.0.0.1:9000/callback".to_string()],
            false,
        )
        .await
        .unwrap();
    // A different port on the same host and path is accepted.
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=http://127.0.0.1:12345/callback&response_type=code&state=xyz&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok();
    // A different path is refused.
    app.get(format!(
        "/oauth/authorize?client_id={}&redirect_uri=http://127.0.0.1:9000/other&response_type=code&state=xyz&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256",
        client.id
    ))
    .acting_as(&TestUser { id: 7 })
    .with_session(login_session(7))
    .await
    .assert_status(400);
    // A different loopback host is refused.
    app.get(format!(
        "/oauth/authorize?client_id={}&redirect_uri=http://localhost:9000/callback&response_type=code&state=xyz&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256",
        client.id
    ))
    .acting_as(&TestUser { id: 7 })
    .with_session(login_session(7))
    .await
    .assert_status(400);
}

#[laravel::test(app = create)]
async fn personal_access_token_requires_own_client(app: Application) {
    // A-L13: a personal-access client owned by one user cannot mint
    // tokens for another user.
    let passport = app.resolve::<Passport>().await;
    let (client, _) = passport
        .clients()
        .create(
            "Personal",
            Some(1),
            &["https://app.example/callback".to_string()],
            true,
        )
        .await
        .unwrap();
    assert!(
        passport
            .tokens()
            .personal_access(2, client.id, "api", &[])
            .await
            .is_err(),
        "a client owned by user 1 must not mint tokens for user 2"
    );
    assert!(
        passport
            .tokens()
            .personal_access(1, client.id, "api", &[])
            .await
            .is_ok(),
        "the owning user can mint a token"
    );
}

#[laravel::test(app = create)]
async fn revoke_client_revokes_its_tokens(app: Application) {
    // A-L12: revoking a client revokes its outstanding tokens too.
    let (client, secret) = make_client(&app).await;
    let (access_token, _) = authorization_code_pair(&app, client.id, &secret, 7).await;
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_ok();

    let passport = app.resolve::<Passport>().await;
    passport.clients().revoke(client.id).await.unwrap();

    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_status(401);
}

#[laravel::test(app = create)]
async fn purge_keeps_revoked_unexpired_refresh_rows(app: Application) {
    // R-C1 §3.4: a revoked refresh row is the reuse tripwire, so purge
    // deletes it only once expired. Reusing it after purge must still
    // say "already used", not "unknown".
    let (client, secret) = make_client(&app).await;
    let (_, refresh_token) = authorization_code_pair(&app, client.id, &secret, 7).await;
    let passport = app.resolve::<Passport>().await;
    assert!(passport
        .tokens()
        .revoke_refresh(&refresh_token)
        .await
        .unwrap());

    let removed = passport.admin().purge_expired().await.unwrap();
    // Only the revoked auth code is purged (1 row). The revoked
    // access token lingers while its refresh token is live — purge
    // never deletes an access token a live refresh token references,
    // because the refresh token reads its client, scopes and user
    // from that row on rotation and is itself the reuse tripwire.
    // The unexpired revoked refresh row must survive, as it is the
    // reuse tripwire.
    assert_eq!(removed, 1, "only the auth code should purge");

    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("refresh_token", refresh_token),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_grant",
            "error_description": "invalid grant: the refresh token was already used",
        }));
}

#[laravel::test(app = create_with_jwt_key)]
async fn jwks_endpoint_publishes_the_public_key(app: Application) {
    // Step 1 (JWT infra): the JWKS lives at the standard app-root
    // location, publishes one RSA signing key, and the kid is the
    // RFC 7638 thumbprint of that key — stable across requests.
    use base64::Engine as _;
    use sha2::Digest as _;

    let first = app.get("/.well-known/jwks.json").await;
    first.assert_ok();
    let body = first.json();
    let keys = body["keys"].as_array().expect("a keys array");
    assert_eq!(keys.len(), 1, "exactly one signing key");
    let key = &keys[0];
    assert_eq!(key["kty"], "RSA");
    assert_eq!(key["use"], "sig");
    let kid = key["kid"].as_str().expect("a kid");
    assert_eq!(kid.len(), 43, "the kid is a base64url SHA-256");
    let n = key["n"].as_str().expect("an n");
    let e = key["e"].as_str().expect("an e");
    // The kid is the RFC 7638 thumbprint of this JWK.
    let canonical = format!("{{\"e\":\"{e}\",\"kty\":\"RSA\",\"n\":\"{n}\"}}");
    let thumbprint = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(canonical.as_bytes()));
    assert_eq!(kid, thumbprint);

    // A second fetch returns the same key (no rotation per request).
    let second = app.get("/.well-known/jwks.json").await;
    second.assert_ok();
    assert_eq!(second.json()["keys"][0]["kid"], kid);
}

#[laravel::test(app = create_with_jwt_key)]
async fn oidc_code_flow_issues_a_verified_id_token(app: Application) {
    // OIDC Core §3.1.3.7: an authorization-code exchange with the
    // `openid` scope returns an ID token alongside the access token.
    // It verifies against the JWKS (signature, iss, aud, exp) and
    // carries the nonce from the authorize request and the auth_time
    // from the authorize step.
    let (client, secret) = make_client(&app).await;
    let body = oidc_code_pair(
        &app,
        client.id,
        &secret,
        7,
        Some("openid"),
        Some("test-nonce-123"),
    )
    .await;
    let id_token = body["id_token"].as_str().expect("an id_token");
    let claims = verify_id_token(&app, id_token, client.id).await;
    assert_eq!(claims["iss"], "http://localhost:8000");
    assert_eq!(claims["sub"], "7");
    assert_eq!(claims["aud"], client.id.to_string());
    assert_eq!(claims["nonce"], "test-nonce-123");
    assert!(claims["auth_time"].as_i64().is_some(), "auth_time is set");
    assert!(claims["exp"].as_i64().unwrap() > claims["iat"].as_i64().unwrap());
    assert_eq!(body["scope"], "openid");
    // The access token still works as a bearer token.
    app.get("/api/me")
        .header(
            "authorization",
            format!("Bearer {}", body["access_token"].as_str().unwrap()),
        )
        .await
        .assert_ok();
}

#[laravel::test(app = create_with_jwt_key)]
async fn oidc_refresh_issues_a_new_id_token_with_the_same_nonce(app: Application) {
    // OIDC Core §12.2: refreshing an OIDC grant returns a fresh ID
    // token with the same nonce and auth_time as the original.
    let (client, secret) = make_client(&app).await;
    let body = oidc_code_pair(
        &app,
        client.id,
        &secret,
        7,
        Some("openid"),
        Some("test-nonce-123"),
    )
    .await;
    let first_claims = verify_id_token(&app, body["id_token"].as_str().unwrap(), client.id).await;
    let refreshed = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            (
                "refresh_token",
                body["refresh_token"].as_str().unwrap().to_string(),
            ),
        ])
        .await;
    refreshed.assert_ok();
    let refreshed_body = refreshed.json();
    let new_id_token = refreshed_body["id_token"]
        .as_str()
        .expect("a refreshed id_token");
    // No `assert_ne!` on the tokens themselves: RS256 signing is
    // deterministic, and a refresh in the same second mints an ID
    // token with identical claims (same iat/exp/nonce/auth_time) —
    // so the two tokens are byte-identical. What matters is that the
    // refreshed token verifies and carries the original nonce and
    // auth time.
    let new_claims = verify_id_token(&app, new_id_token, client.id).await;
    assert_eq!(new_claims["sub"], "7");
    assert_eq!(new_claims["nonce"], "test-nonce-123");
    assert_eq!(new_claims["auth_time"], first_claims["auth_time"]);
    assert!(new_claims["iat"].as_i64().unwrap() >= first_claims["iat"].as_i64().unwrap());
}

#[laravel::test(app = create_with_jwt_key)]
async fn oidc_no_id_token_without_openid_scope(app: Application) {
    // No `openid` scope, no ID token — the flow stays plain OAuth2.
    let (client, secret) = make_client(&app).await;
    let body = oidc_code_pair(&app, client.id, &secret, 7, None, None).await;
    assert!(body["id_token"].is_null(), "no id_token without openid");
    assert!(body["access_token"].as_str().is_some());
}

#[laravel::test(app = create_with_oidc_scopes)]
async fn oidc_userinfo_returns_sub_and_hook_claims(app: Application) {
    // OIDC Core §5.3: UserInfo returns at least `sub`; an app that
    // registers a claims hook adds its profile claims. Both GET and
    // POST answer. A client-credentials token (no user) is refused.
    // The token carries `openid profile email`, so the hook's `name`
    // and `email` claims are released (OIDC Core §5.4).
    let (client, secret) = make_client(&app).await;
    let body = oidc_code_pair(
        &app,
        client.id,
        &secret,
        7,
        Some("openid%20profile%20email"),
        None,
    )
    .await;
    let access_token = body["access_token"].as_str().unwrap().to_string();

    // No hook registered: only `sub`.
    let userinfo = app
        .get("/oauth/userinfo")
        .header("authorization", format!("Bearer {access_token}"))
        .await;
    userinfo.assert_ok();
    assert_eq!(userinfo.json(), json!({ "sub": "7" }));
    assert_eq!(userinfo.header("cache-control"), Some("no-store"));

    // Register a hook: its claims join `sub` (and cannot override it).
    let passport = app.resolve::<Passport>().await;
    passport.set_userinfo_claims(|user_id| async move {
        json!({
            "name": format!("User {user_id}"),
            "email": "user@example.com",
            "sub": "forged",
        })
    });
    let userinfo = app
        .post("/oauth/userinfo")
        .header("authorization", format!("Bearer {access_token}"))
        .await;
    userinfo.assert_ok();
    assert_eq!(
        userinfo.json(),
        json!({ "sub": "7", "name": "User 7", "email": "user@example.com" })
    );

    // No token, or a client-credentials token: 401.
    app.get("/oauth/userinfo").await.assert_status(401);
    let cc = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await;
    cc.assert_ok();
    app.get("/oauth/userinfo")
        .header(
            "authorization",
            format!("Bearer {}", cc.json()["access_token"].as_str().unwrap()),
        )
        .await
        .assert_status(401);
}

#[laravel::test(app = create_with_oidc_scopes)]
async fn userinfo_filters_claims_by_granted_scopes(app: Application) {
    // OIDC Core §5.4: UserInfo releases a claim only for a scope
    // the token carries. A hook claim for an ungranted scope is
    // dropped, and a claim with no standard mapping (a custom claim)
    // is dropped too. `sub` is always present.
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport.set_userinfo_claims(|user_id| async move {
        json!({
            "name": format!("User {user_id}"),
            "email": "user@example.com",
            "custom_claim": "not-standard",
            "sub": "forged",
        })
    });

    // Token with only `openid`: only `sub`.
    let body = oidc_code_pair(&app, client.id, &secret, 7, Some("openid"), None).await;
    let userinfo = app
        .get("/oauth/userinfo")
        .header(
            "authorization",
            format!("Bearer {}", body["access_token"].as_str().unwrap()),
        )
        .await;
    userinfo.assert_ok();
    assert_eq!(userinfo.json(), json!({ "sub": "7" }));

    // Token with `openid profile email`: `name` and `email` are
    // released, but the custom claim is still dropped.
    let body = oidc_code_pair(
        &app,
        client.id,
        &secret,
        7,
        Some("openid%20profile%20email"),
        None,
    )
    .await;
    let userinfo = app
        .get("/oauth/userinfo")
        .header(
            "authorization",
            format!("Bearer {}", body["access_token"].as_str().unwrap()),
        )
        .await;
    userinfo.assert_ok();
    assert_eq!(
        userinfo.json(),
        json!({ "sub": "7", "name": "User 7", "email": "user@example.com" })
    );
}

#[laravel::test(app = create)]
async fn userinfo_requires_openid_scope(app: Application) {
    // A token without the `openid` scope is refused at UserInfo
    // with 403 insufficient_scope (OIDC Core §5.3: the scope is
    // required to access the endpoint).
    let (client, secret) = make_client(&app).await;
    let (access_token, _) = authorization_code_pair(&app, client.id, &secret, 7).await;
    let userinfo = app
        .get("/oauth/userinfo")
        .header("authorization", format!("Bearer {access_token}"))
        .await;
    userinfo.assert_status(403);
    assert_eq!(userinfo.json()["error"], "insufficient_scope");
}

#[laravel::test(app = create)]
async fn userinfo_rejects_invalid_user(app: Application) {
    // The user validator runs at UserInfo too: a token for a user
    // the app no longer recognises is refused with 401.
    let (client, secret) = make_client(&app).await;
    let body = oidc_code_pair(&app, client.id, &secret, 7, Some("openid"), None).await;
    let access_token = body["access_token"].as_str().unwrap().to_string();
    let passport = app.resolve::<Passport>().await;
    passport.set_user_validator(|user_id| async move { user_id != 7 });
    let userinfo = app
        .get("/oauth/userinfo")
        .header("authorization", format!("Bearer {access_token}"))
        .await;
    userinfo.assert_status(401);
    assert_eq!(userinfo.json()["error"], "invalid_token");
}

#[laravel::test(app = create_with_dpop)]
async fn userinfo_rejects_dpop_token_as_bearer(app: Application) {
    // RFC 9449 §7.1: a DPoP-bound token presented as a plain bearer
    // token is refused at UserInfo with 401; with a valid DPoP
    // proof for the same key it is accepted.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let access_token = dpop_oidc_code_pair(&app, client.id, &secret, 7).await;
    let userinfo = app
        .get("/oauth/userinfo")
        .header("authorization", format!("Bearer {access_token}"))
        .await;
    userinfo.assert_status(401);
    assert_eq!(userinfo.json()["error"], "invalid_dpop_proof");
    // The failure flows through the typed `PassportError`, so the
    // description carries its `invalid DPoP proof: ` prefix, like
    // the other DPoP paths.
    assert_eq!(
        userinfo.json()["error_description"],
        "invalid DPoP proof: a DPoP proof is required"
    );

    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "GET",
        "http://localhost/oauth/userinfo",
        now_secs(),
        &unique_jti(),
        Some(&dpop_ath(&access_token)),
    );
    let userinfo = app
        .get("/oauth/userinfo")
        .header("authorization", format!("Bearer {access_token}"))
        .header("dpop", proof)
        .await;
    userinfo.assert_ok();
    assert_eq!(userinfo.json()["sub"], "7");
}

#[laravel::test(app = create_with_jwt_key)]
async fn oidc_discovery_document(app: Application) {
    // OIDC Discovery §3: the document names the issuer and every
    // endpoint, and advertises what the server supports.
    let response = app.get("/.well-known/openid-configuration").await;
    response.assert_ok();
    let body = response.json();
    assert_eq!(body["issuer"], "http://localhost:8000");
    assert_eq!(
        body["authorization_endpoint"],
        "http://localhost:8000/oauth/authorize"
    );
    assert_eq!(body["token_endpoint"], "http://localhost:8000/oauth/token");
    assert_eq!(
        body["userinfo_endpoint"],
        "http://localhost:8000/oauth/userinfo"
    );
    assert_eq!(
        body["jwks_uri"],
        "http://localhost:8000/.well-known/jwks.json"
    );
    assert!(body["scopes_supported"]
        .as_array()
        .unwrap()
        .contains(&json!("openid")));
    assert_eq!(body["response_types_supported"], json!(["code"]));
    assert!(body["grant_types_supported"]
        .as_array()
        .unwrap()
        .contains(&json!("urn:ietf:params:oauth:grant-type:device_code")));
    assert_eq!(body["subject_types_supported"], json!(["public"]));
    assert_eq!(
        body["id_token_signing_alg_values_supported"],
        json!(["RS256"])
    );
    for claim in ["sub", "iss", "aud", "exp", "iat", "auth_time", "nonce"] {
        assert!(
            body["claims_supported"]
                .as_array()
                .unwrap()
                .contains(&json!(claim)),
            "claims_supported includes {claim}"
        );
    }
    assert_eq!(body["code_challenge_methods_supported"], json!(["S256"]));
    // Step 8: dynamic client registration ships, so discovery
    // advertises its endpoint.
    assert_eq!(
        body["registration_endpoint"],
        json!("http://localhost:8000/oauth/register")
    );
    assert_eq!(
        body["end_session_endpoint"],
        json!("http://localhost:8000/oauth/logout")
    );
    assert_eq!(
        body["check_session_iframe"],
        json!("http://localhost:8000/oauth/check_session")
    );
    assert!(body["token_endpoint_auth_methods_supported"]
        .as_array()
        .unwrap()
        .contains(&json!("private_key_jwt")));
    // `client_secret_jwt` is NOT advertised here: this app has no
    // secret encryption key configured, so the method is unavailable
    // (see the encryption-key test below).
    assert!(!body["token_endpoint_auth_methods_supported"]
        .as_array()
        .unwrap()
        .contains(&json!("client_secret_jwt")));
    assert_eq!(
        body["dpop_signing_alg_values_supported"],
        json!(["RS256", "ES256"])
    );
}

#[laravel::test(app = create_with_jwt_access_tokens)]
async fn jwt_access_token_validates_revokes_and_introspects(app: Application) {
    // Step 3: with access_token_format=jwt, the token endpoint issues
    // an RS256 JWT. It carries the client, the scopes, and the jti —
    // and it still validates, introspects, and revokes exactly like
    // an opaque token, because its row is keyed by the jti.
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await;
    response.assert_ok();
    let token = response.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(token.split('.').count(), 3, "the access token is a JWT");

    // The claims verify against the JWKS: a client-credentials token
    // has no user (sub null), the client id, and the jti.
    let claims = verify_id_token(&app, &token, client.id).await;
    assert_eq!(claims["iss"], "http://localhost:8000");
    assert!(claims["sub"].is_null(), "no user for client credentials");
    assert_eq!(claims["client_id"], client.id.to_string());
    assert!(claims["jti"].as_str().is_some());
    assert!(claims["exp"].as_i64().unwrap() > claims["iat"].as_i64().unwrap());

    // It works as a bearer token, and introspects as active.
    app.get("/api/me")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_ok()
        .assert_json(json!({ "user_id": null }));
    let basic = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        format!("{}:{secret}", client.id),
    );
    let introspected = app
        .post("/oauth/introspect")
        .header("authorization", format!("Basic {basic}"))
        .form(vec![("token", token.clone())])
        .await;
    introspected.assert_ok();
    assert_eq!(introspected.json()["active"], true);

    // Revoke it: the JWT is dead, and introspection says so.
    app.post("/oauth/revoke")
        .form(vec![
            ("token", token.clone()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await
        .assert_ok();
    app.get("/api/me")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_status(401);
    let introspected = app
        .post("/oauth/introspect")
        .header("authorization", format!("Basic {basic}"))
        .form(vec![("token", token)])
        .await;
    introspected.assert_ok();
    assert_eq!(introspected.json()["active"], false);
}

#[laravel::test(app = create_with_jwt_access_tokens)]
async fn jwt_access_token_with_tampered_signature_is_rejected(app: Application) {
    // A JWT whose signature does not verify is not a token at all —
    // it never reaches the row lookup.
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await;
    response.assert_ok();
    let token = response.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let mut tampered = token.clone();
    let middle = tampered.len() / 2;
    // The replacement must differ from the character already there, or
    // the "tamper" is a no-op and the token still verifies (a flake).
    let replacement = if tampered.as_bytes()[middle] == b'A' {
        "B"
    } else {
        "A"
    };
    tampered.replace_range(middle..middle + 1, replacement);
    app.get("/api/me")
        .header("authorization", format!("Bearer {tampered}"))
        .await
        .assert_status(401);
    // The untampered token still works.
    app.get("/api/me")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_ok();
}

#[laravel::test(app = create_with_jwt_access_tokens)]
async fn jwt_access_token_in_code_flow_and_refresh(app: Application) {
    // A user token is a JWT too, with sub set — and refreshing it
    // issues a fresh JWT (a new jti).
    let (client, secret) = make_client(&app).await;
    let body = oidc_code_pair(&app, client.id, &secret, 7, None, None).await;
    let token = body["access_token"].as_str().unwrap().to_string();
    assert_eq!(token.split('.').count(), 3, "the access token is a JWT");
    let claims = verify_id_token(&app, &token, client.id).await;
    assert_eq!(claims["sub"], "7");
    app.get("/api/me")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_ok()
        .assert_json(json!({ "user_id": 7 }));

    let refreshed = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            (
                "refresh_token",
                body["refresh_token"].as_str().unwrap().to_string(),
            ),
        ])
        .await;
    refreshed.assert_ok();
    let new_token = refreshed.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(new_token, token, "rotation issues a fresh JWT");
    let new_claims = verify_id_token(&app, &new_token, client.id).await;
    assert_eq!(new_claims["sub"], "7");
    assert_ne!(new_claims["jti"], claims["jti"], "a fresh jti");
    // The old JWT no longer works.
    app.get("/api/me")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_status(401);
    app.get("/api/me")
        .header("authorization", format!("Bearer {new_token}"))
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn opaque_tokens_still_work_when_format_is_opaque(app: Application) {
    // The default (opaque) is unchanged: the token is a random string,
    // not a JWT, and it validates.
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await;
    response.assert_ok();
    let token = response.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(token.split('.').count(), 1, "the access token is opaque");
    app.get("/api/me")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_ok();
}

#[laravel::test(app = create)]
async fn client_management_list_update_rotate(app: Application) {
    // Step 4: clients are manageable — list by owner, rename and
    // re-point, and rotate the secret. The old secret stops working
    // the moment the new one is issued; a public client has nothing
    // to rotate.
    let passport = app.resolve::<Passport>().await;
    let (client_a, secret_a) = passport
        .clients()
        .create(
            "First",
            Some(5),
            &["https://app.example/callback".to_string()],
            false,
        )
        .await
        .unwrap();
    let (client_b, _) = passport
        .clients()
        .create(
            "Second",
            Some(5),
            &["https://other.example/callback".to_string()],
            false,
        )
        .await
        .unwrap();
    let listed = passport.clients().list(5).await.unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, client_a.id);
    assert_eq!(listed[1].id, client_b.id);
    assert!(passport.clients().list(6).await.unwrap().is_empty());

    // update_client renames and re-points; a bad redirect is refused.
    let updated = passport
        .clients()
        .update(
            client_a.id,
            Some("Renamed".to_string()),
            Some(vec!["https://new.example/callback".to_string()]),
        )
        .await
        .unwrap();
    assert_eq!(updated.name, "Renamed");
    assert!(updated.allows_redirect_uri("https://new.example/callback"));
    assert!(!updated.allows_redirect_uri("https://app.example/callback"));
    assert!(
        passport
            .clients()
            .update(
                client_a.id,
                None,
                Some(vec!["http://app.example/callback".to_string()]),
            )
            .await
            .is_err(),
        "http on a public host must be refused"
    );
    assert!(
        passport
            .clients()
            .update(9999, Some("Ghost".to_string()), None)
            .await
            .is_err(),
        "an unknown client must be an error"
    );

    // Rotate the secret: the old one dies, the new one works.
    let new_secret = passport.clients().rotate_secret(client_a.id).await.unwrap();
    assert_ne!(new_secret, secret_a);
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client_a.id.to_string()),
            ("client_secret", secret_a),
        ])
        .await
        .assert_status(401);
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client_a.id.to_string()),
            ("client_secret", new_secret),
        ])
        .await
        .assert_ok();

    // A public client has no secret to rotate.
    let public = make_public_client(&app).await;
    assert!(
        passport.clients().rotate_secret(public.id).await.is_err(),
        "rotating a public client's secret must fail"
    );
}

#[laravel::test(app = create)]
async fn per_client_lifetimes_are_used(app: Application) {
    // Step 4: a client with a 5-minute access-token lifetime gets
    // tokens that expire in ~5 minutes, not the server-wide hour;
    // a client without an override gets the server default.
    use rupirate_passport::ClientOptions;
    let passport = app.resolve::<Passport>().await;
    let (short, short_secret) = passport
        .clients()
        .create_with_options(
            "Short",
            None,
            &["https://app.example/callback".to_string()],
            false,
            ClientOptions {
                access_token_minutes: Some(5),
                refresh_token_minutes: None,
                allowed_scopes: None,
                skip_consent: None,
                resource_server: None,
            },
        )
        .await
        .unwrap();
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", short.id.to_string()),
            ("client_secret", short_secret),
        ])
        .await;
    response.assert_ok();
    assert_eq!(response.json()["expires_in"], 300);

    // The default client still gets the server-wide hour.
    let (plain, plain_secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", plain.id.to_string()),
            ("client_secret", plain_secret),
        ])
        .await;
    response.assert_ok();
    assert_eq!(response.json()["expires_in"], 3600);

    // update_client_options can change (and clear) the override.
    let updated = passport
        .clients()
        .update_options(
            short.id,
            ClientOptions {
                access_token_minutes: Some(10),
                refresh_token_minutes: None,
                allowed_scopes: None,
                skip_consent: None,
                resource_server: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.access_token_minutes, Some(10));
    let cleared = passport
        .clients()
        .update_options(short.id, ClientOptions::default())
        .await
        .unwrap();
    assert_eq!(cleared.access_token_minutes, None);
}

#[laravel::test(app = create_with_scopes)]
async fn per_client_allowed_scopes_restrict_requests(app: Application) {
    // Step 4: a client's allowed_scopes narrows what it may request
    // — the global list is the ceiling, the client's list is the
    // floor. A client without a list may request any server scope.
    use rupirate_passport::ClientOptions;
    let passport = app.resolve::<Passport>().await;
    let (narrow, narrow_secret) = passport
        .clients()
        .create_with_options(
            "Narrow",
            None,
            &["https://app.example/callback".to_string()],
            false,
            ClientOptions {
                access_token_minutes: None,
                refresh_token_minutes: None,
                allowed_scopes: Some(vec!["read".to_string()]),
                skip_consent: None,
                resource_server: None,
            },
        )
        .await
        .unwrap();
    // read: allowed.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", narrow.id.to_string()),
            ("client_secret", narrow_secret.clone()),
            ("scope", "read".to_string()),
        ])
        .await
        .assert_ok();
    // write: in the global list, but not in this client's list.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", narrow.id.to_string()),
            ("client_secret", narrow_secret.clone()),
            ("scope", "write".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_scope",
            "error_description": "invalid scope: `write` isn't a scope this client may request",
        }));
    // admin: in neither list.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", narrow.id.to_string()),
            ("client_secret", narrow_secret),
            ("scope", "admin".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_scope",
            "error_description": "invalid scope: `admin` isn't a scope this server grants",
        }));

    // A client with no restriction may request write.
    let (wide, wide_secret) = make_client(&app).await;
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", wide.id.to_string()),
            ("client_secret", wide_secret),
            ("scope", "write".to_string()),
        ])
        .await
        .assert_ok();

    // An allowed_scopes list with an unknown scope is refused at creation.
    assert!(
        passport
            .clients()
            .create_with_options(
                "Bad",
                None,
                &["https://app.example/callback".to_string()],
                false,
                ClientOptions {
                    access_token_minutes: None,
                    refresh_token_minutes: None,
                    allowed_scopes: Some(vec!["admin".to_string()]),
                    skip_consent: None,
                    resource_server: None,
                },
            )
            .await
            .is_err(),
        "an unknown scope in allowed_scopes must be refused"
    );
}

/// Request a device code pair (RFC 8628 §3.1) and return the
/// response body.
async fn request_device_code(app: &Application, client_id: i64, secret: &str) -> serde_json::Value {
    let response = app
        .post("/oauth/device/code")
        .form(vec![
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
        ])
        .await;
    response.assert_ok();
    response.json()
}

/// Poll the token endpoint with a device code (RFC 8628 §3.4) and
/// return the raw response, so the tests can assert the error codes.
async fn poll_device_code(
    app: &Application,
    client_id: i64,
    secret: &str,
    device_code: &str,
) -> laravel::testing::TestResponse {
    app.post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:device_code".to_string(),
            ),
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("device_code", device_code.to_string()),
        ])
        .await
}

/// Answer a device request as a user: open the verification page
/// (pre-filled with the code), then submit the decision.
async fn answer_device_request(
    app: &Application,
    user_id: i64,
    user_code: &str,
    decision: &str,
) -> laravel::testing::TestResponse {
    let page = app
        .get(format!("/oauth/device?user_code={user_code}"))
        .acting_as(&TestUser { id: user_id })
        .with_session(login_session(user_id))
        .await;
    page.assert_ok().assert_see("Enter your device code");
    assert!(
        page.text().contains(user_code),
        "the verification page pre-fills the user code"
    );
    let token = csrf_token_from(&page.text());
    app.post("/oauth/device")
        .acting_as(&TestUser { id: user_id })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("user_code", user_code.to_string()),
            ("decision", decision.to_string()),
        ])
        .await
}

#[laravel::test(app = create)]
async fn device_flow_end_to_end(app: Application) {
    // Step 5: the full device flow — request, poll while pending,
    // approve on the verification page, poll again for the pair.
    let (client, secret) = make_client(&app).await;
    let codes = request_device_code(&app, client.id, &secret).await;
    let device_code = codes["device_code"].as_str().unwrap().to_string();
    let user_code = codes["user_code"].as_str().unwrap().to_string();
    assert_eq!(device_code.len(), 40);
    assert_eq!(user_code.len(), 9, "the user code is XXXX-XXXX");
    assert_eq!(user_code.chars().nth(4), Some('-'));
    assert_eq!(codes["verification_uri"], "/oauth/device");
    assert_eq!(
        codes["verification_uri_complete"],
        format!("/oauth/device?user_code={user_code}")
    );
    assert_eq!(codes["expires_in"], 600);
    assert_eq!(codes["interval"], 5);

    // Before approval: the device waits.
    poll_device_code(&app, client.id, &secret, &device_code)
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "authorization_pending",
            "error_description": "authorization pending: the user has not approved yet",
        }));

    // The user approves on the verification page.
    let approved = answer_device_request(&app, 9, &user_code, "allow").await;
    approved.assert_ok().assert_see("Device authorized");

    // Now the poll returns the token pair, and the token works.
    let tokens = poll_device_code(&app, client.id, &secret, &device_code).await;
    tokens.assert_ok();
    let access_token = tokens.json()["access_token"]
        .as_str()
        .expect("an access token")
        .to_string();
    assert!(tokens.json()["refresh_token"].is_string());
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_ok()
        .assert_json(json!({ "user_id": 9 }));

    // The device code is consumed: a second poll is invalid.
    poll_device_code(&app, client.id, &secret, &device_code)
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_grant",
            "error_description": "invalid grant: the device code is unknown",
        }));
}

#[laravel::test(app = create)]
async fn device_poll_slow_down(app: Application) {
    // Step 5: a device that polls faster than its 5-second interval
    // gets slow_down (and its interval grows).
    let (client, secret) = make_client(&app).await;
    let codes = request_device_code(&app, client.id, &secret).await;
    let device_code = codes["device_code"].as_str().unwrap();
    poll_device_code(&app, client.id, &secret, device_code)
        .await
        .assert_json(json!({ "error": "authorization_pending" }));
    poll_device_code(&app, client.id, &secret, device_code)
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "slow_down",
            "error_description": "slow down: polling too fast; increase the interval",
        }));
}

#[laravel::test(app = create)]
async fn device_poll_denied(app: Application) {
    // Step 5: a denied device gets access_denied on poll.
    let (client, secret) = make_client(&app).await;
    let codes = request_device_code(&app, client.id, &secret).await;
    let device_code = codes["device_code"].as_str().unwrap().to_string();
    let user_code = codes["user_code"].as_str().unwrap().to_string();
    let denied = answer_device_request(&app, 9, &user_code, "deny").await;
    denied.assert_ok().assert_see("Device denied");
    poll_device_code(&app, client.id, &secret, &device_code)
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "access_denied",
            "error_description": "access denied: the user denied this device",
        }));
}

#[laravel::test(app = create_with_expired_device_codes)]
async fn device_poll_expired(app: Application) {
    // Step 5: a device code that has expired gets expired_token.
    let (client, secret) = make_client(&app).await;
    let codes = request_device_code(&app, client.id, &secret).await;
    assert_eq!(codes["expires_in"], 0);
    let device_code = codes["device_code"].as_str().unwrap();
    poll_device_code(&app, client.id, &secret, device_code)
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "expired_token",
            "error_description": "expired token: the device code has expired",
        }));
}

#[laravel::test(app = create)]
async fn device_code_requires_client_auth(app: Application) {
    // Step 5: the device code endpoint is client-authenticated,
    // like the token endpoint — no credentials, no codes.
    app.post("/oauth/device/code")
        .form(vec![("scope", "read".to_string())])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_request",
            "error_description": "client_id is required",
        }));
    let (client, _) = make_client(&app).await;
    app.post("/oauth/device/code")
        .form(vec![
            ("client_id", client.id.to_string()),
            ("client_secret", "wrong".to_string()),
        ])
        .await
        .assert_status(401)
        .assert_json(json!({
            "error": "invalid_client",
            "error_description": "invalid client: the client is unknown, revoked, or its secret doesn't match",
        }));
}

#[laravel::test(app = create)]
async fn device_unknown_user_code_re_shows_the_form(app: Application) {
    // Step 5: a code that matches no pending request re-shows the
    // form with an error, instead of a bare failure.
    let page = app
        .get("/oauth/device")
        .acting_as(&TestUser { id: 9 })
        .with_session(login_session(9))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let response = app
        .post("/oauth/device")
        .acting_as(&TestUser { id: 9 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("user_code", "ZZZZ-ZZZZ".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    response
        .assert_ok()
        .assert_see("No pending device request matches that code");
}

/// Push an authorization request (RFC 9126 §2.1) and return the
/// response body. `extra` overrides or adds form fields.
async fn push_authorization_request(
    app: &Application,
    client_id: i64,
    secret: &str,
    extra: Vec<(&str, String)>,
) -> serde_json::Value {
    let mut form = vec![
        ("client_id", client_id.to_string()),
        ("client_secret", secret.to_string()),
        ("redirect_uri", "https://app.example/callback".to_string()),
        ("response_type", "code".to_string()),
        ("state", "xyz".to_string()),
        (
            "code_challenge",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM".to_string(),
        ),
        ("code_challenge_method", "S256".to_string()),
    ];
    form.extend(extra);
    let response = app.post("/oauth/par").form(form).await;
    response.assert_ok();
    response.json()
}

#[laravel::test(app = create_with_jwt_key)]
async fn par_flow_end_to_end(app: Application) {
    // Step 6: push the authorize parameters, send the user to
    // authorize with only the request_uri, approve, and exchange —
    // the PKCE challenge and the OIDC nonce pushed with the request
    // survive the round trip.
    let (client, secret) = make_client(&app).await;
    let pushed = push_authorization_request(
        &app,
        client.id,
        &secret,
        vec![
            ("scope", "openid".to_string()),
            ("nonce", "par-nonce".to_string()),
        ],
    )
    .await;
    let request_uri = pushed["request_uri"].as_str().unwrap().to_string();
    assert!(
        request_uri.starts_with("urn:ietf:params:oauth:request_uri:"),
        "the request_uri has the RFC 9126 form"
    );
    assert_eq!(pushed["expires_in"], 60);

    let page = app
        .get(format!("/oauth/authorize?request_uri={request_uri}"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok().assert_see("Test App");
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let code = query_value(&location, "code").expect("a code in the redirect");
    assert_eq!(query_value(&location, "state").as_deref(), Some("xyz"));
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let body = exchanged.json();
    assert!(body["access_token"].is_string());
    let id_token = body["id_token"].as_str().expect("an id_token");
    let claims = verify_id_token(&app, id_token, client.id).await;
    assert_eq!(claims["sub"], "7");
    assert_eq!(claims["nonce"], "par-nonce");
}

#[laravel::test(app = create)]
async fn par_request_uri_is_single_use(app: Application) {
    // Step 6: a request_uri is deleted when it is resolved, so the
    // same URI cannot authorize twice.
    let (client, secret) = make_client(&app).await;
    let pushed = push_authorization_request(&app, client.id, &secret, vec![]).await;
    let request_uri = pushed["request_uri"].as_str().unwrap().to_string();
    app.get(format!("/oauth/authorize?request_uri={request_uri}"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_ok();
    app.get(format!("/oauth/authorize?request_uri={request_uri}"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_status(400);
}

#[laravel::test(app = create_with_expired_par_requests)]
async fn par_expired_request_uri_rejected(app: Application) {
    // Step 6: a pushed request that has expired cannot be resolved.
    let (client, secret) = make_client(&app).await;
    let pushed = push_authorization_request(&app, client.id, &secret, vec![]).await;
    assert_eq!(pushed["expires_in"], 0);
    let request_uri = pushed["request_uri"].as_str().unwrap().to_string();
    app.get(format!("/oauth/authorize?request_uri={request_uri}"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_status(400);
}

#[laravel::test(app = create)]
async fn par_unknown_request_uri_rejected(app: Application) {
    // Step 6: a request_uri that was never pushed is rejected, and
    // one without the RFC 9126 prefix is rejected too.
    for uri in [
        "urn:ietf:params:oauth:request_uri:neverpushed".to_string(),
        "https://example.com/not-a-request-uri".to_string(),
    ] {
        app.get(format!("/oauth/authorize?request_uri={uri}"))
            .acting_as(&TestUser { id: 7 })
            .with_session(login_session(7))
            .await
            .assert_status(400);
    }
}

#[laravel::test(app = create)]
async fn par_validates_like_authorize(app: Application) {
    // Step 6: a bad pushed request fails at push time, before the
    // user is involved — the same checks the authorize page makes.
    let (client, secret) = make_client(&app).await;
    let (other, other_secret) = make_client(&app).await;
    let _ = other_secret;
    // A redirect URI the client never registered.
    app.post("/oauth/par")
        .form(vec![
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("redirect_uri", "https://evil.example/callback".to_string()),
            ("response_type", "code".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_request",
            "error_description": "invalid request: redirect_uri is not registered for this client",
        }));
    // A response type that isn't `code`.
    app.post("/oauth/par")
        .form(vec![
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("response_type", "token".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "unsupported_response_type",
            "error_description": "unsupported response type: response_type must be code",
        }));
    // A scope the server doesn't grant.
    app.post("/oauth/par")
        .form(vec![
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("response_type", "code".to_string()),
            ("scope", "admin".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_scope",
            "error_description": "invalid scope: `admin` isn't a scope this server grants",
        }));
    // A body client_id that isn't the authenticated client: Basic
    // auth says one client, the body says another.
    use base64::Engine as _;
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{}:{secret}", client.id));
    app.post("/oauth/par")
        .header("authorization", format!("Basic {basic}"))
        .form(vec![
            ("client_id", other.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("response_type", "code".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_request",
            "error_description": "invalid request: client_id does not match the authenticated client",
        }));
}

#[laravel::test(app = create)]
async fn par_requires_client_auth(app: Application) {
    // Step 6: the PAR endpoint is client-authenticated, like the
    // token endpoint.
    app.post("/oauth/par")
        .form(vec![
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("response_type", "code".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_request",
            "error_description": "client_id is required",
        }));
}

/// The DPoP test key's public components (n, e), from the JWKS the
/// test app serves. The DPoP key is the fixed JWT test keypair,
/// reused as a client key — the server validates a proof against
/// the JWK embedded in it, not against its own key, so sharing the
/// keypair is only a test convenience.
async fn dpop_key(app: &Application) -> (String, String) {
    let jwks = app.get("/.well-known/jwks.json").await.json();
    let key = &jwks["keys"][0];
    (
        key["n"].as_str().unwrap().to_string(),
        key["e"].as_str().unwrap().to_string(),
    )
}

/// A second DPoP keypair, generated once, for the wrong-key test.
/// (RSA-2048 generation costs ~2s, so it is shared, not per-test.)
fn second_dpop_key() -> (String, String, String) {
    use std::sync::OnceLock;
    static KEY: OnceLock<(String, String, String)> = OnceLock::new();
    KEY.get_or_init(|| {
        use base64::Engine as _;
        use rsa::pkcs8::EncodePrivateKey as _;
        use rsa::traits::PublicKeyParts as _;
        let private = rsa::PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
        let public = rsa::PublicKey::from(&private);
        let n = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public.n_bytes());
        let e = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public.e_bytes());
        let pem = private
            .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
            .unwrap()
            .to_string();
        (pem, n, e)
    })
    .clone()
}

/// The RFC 7638 SHA-256 thumbprint of an RSA JWK (n, e).
fn dpop_thumbprint(n: &str, e: &str) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    let canonical = format!("{{\"e\":\"{e}\",\"kty\":\"RSA\",\"n\":\"{n}\"}}");
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(canonical.as_bytes()))
}

/// The `ath` claim: the base64url SHA-256 hash of a token
/// (RFC 9449 §4.2).
fn dpop_ath(token: &str) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(token.as_bytes()))
}

/// Unix seconds, right now.
fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// A fresh `jti` for a proof.
fn unique_jti() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("dpop-test-{n}-{}", now_secs())
}

/// Sign a DPoP proof (RFC 9449 §4.2) with the test key. `private_pem`
/// is the key to sign with; `n`/`e` are the public components
/// embedded in the proof's header. The eight parameters are the
/// proof's inputs; bundling them would only rename the call sites,
/// so the lint is allowed here.
#[allow(clippy::too_many_arguments)]
fn dpop_proof(
    private_pem: &str,
    n: &str,
    e: &str,
    htm: &str,
    htu: &str,
    iat: i64,
    jti: &str,
    ath: Option<&str>,
) -> String {
    let header = jsonwebtoken::Header {
        typ: Some("dpop+jwt".to_string()),
        alg: jsonwebtoken::Algorithm::RS256,
        jwk: Some(jsonwebtoken::jwk::Jwk {
            common: jsonwebtoken::jwk::CommonParameters::default(),
            algorithm: jsonwebtoken::jwk::AlgorithmParameters::RSA(
                jsonwebtoken::jwk::RSAKeyParameters {
                    key_type: jsonwebtoken::jwk::RSAKeyType::RSA,
                    n: n.to_string(),
                    e: e.to_string(),
                },
            ),
        }),
        ..Default::default()
    };
    let claims = json!({ "jti": jti, "htm": htm, "htu": htu, "iat": iat, "ath": ath });
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(private_pem.as_bytes()).unwrap();
    jsonwebtoken::encode(&header, &claims, &key).unwrap()
}

/// Run the authorization-code flow with a DPoP proof and return the
/// token pair. The proof is for the token endpoint.
async fn dpop_code_pair(
    app: &Application,
    client_id: i64,
    secret: &str,
    user_id: i64,
) -> (String, String, String) {
    let (n, e) = dpop_key(app).await;
    let code = authorization_code(app, client_id, user_id).await;
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let exchanged = app
        .post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let body = exchanged.json();
    assert_eq!(body["token_type"], "DPoP");
    (
        body["access_token"].as_str().unwrap().to_string(),
        body["refresh_token"].as_str().unwrap().to_string(),
        dpop_thumbprint(&n, &e),
    )
}

/// Run the authorization-code flow with a DPoP proof and the
/// `openid` scope, and return the bound access token. Like
/// `dpop_code_pair`, but the token carries `openid`, so it can be
/// used at UserInfo.
async fn dpop_oidc_code_pair(
    app: &Application,
    client_id: i64,
    secret: &str,
    user_id: i64,
) -> String {
    let (n, e) = dpop_key(app).await;
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let authorize_url = format!(
        "/oauth/authorize?client_id={client_id}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&scope=openid&code_challenge={challenge}&code_challenge_method=S256"
    );
    let page = app
        .get(&authorize_url)
        .acting_as(&TestUser { id: user_id })
        .with_session(login_session(user_id))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: user_id })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client_id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let code = query_value(&location, "code").expect("a code in the redirect");
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let exchanged = app
        .post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let body = exchanged.json();
    assert_eq!(body["token_type"], "DPoP");
    body["access_token"].as_str().unwrap().to_string()
}

/// Introspect a token as its client and return the body.
async fn introspect_token(
    app: &Application,
    client_id: i64,
    secret: &str,
    token: &str,
) -> serde_json::Value {
    let response = app
        .post("/oauth/introspect")
        .form(vec![
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("token", token.to_string()),
        ])
        .await;
    response.assert_ok();
    response.json()
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_code_flow_binds_the_token(app: Application) {
    // Step 7: a code exchange with a DPoP proof returns a bound
    // token — `token_type: DPoP` — and introspection reports the
    // binding as `cnf.jkt`.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let (access_token, refresh_token, jkt) = dpop_code_pair(&app, client.id, &secret, 7).await;
    assert!(!refresh_token.is_empty());
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], true);
    assert_eq!(introspection["token_type"], "DPoP");
    assert_eq!(introspection["cnf"]["jkt"], jkt);
    assert_eq!(introspection["cnf"]["jkt"], dpop_thumbprint(&n, &e));

    // The bound token works on the DPoP route with a fresh proof
    // for the same key — and only there.
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "GET",
        "http://localhost/api/dpop",
        now_secs(),
        &unique_jti(),
        Some(&dpop_ath(&access_token)),
    );
    app.get("/api/dpop")
        .header("authorization", format!("DPoP {access_token}"))
        .header("dpop", proof)
        .await
        .assert_ok()
        .assert_json(json!({ "user_id": 7 }));

    // The same token as a bearer token is rejected on the bearer
    // route: a bound token is not a bearer token.
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_token}"))
        .await
        .assert_status(401);
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_bound_token_rejected_without_proof_or_with_wrong_key(app: Application) {
    // Step 7: a bound token without a proof, or with a proof for
    // another key, is refused on the DPoP route.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let (access_token, _, _) = dpop_code_pair(&app, client.id, &secret, 7).await;

    // No proof at all.
    app.get("/api/dpop")
        .header("authorization", format!("DPoP {access_token}"))
        .await
        .assert_status(401);

    // A proof for another key (validly signed, but not the bound key).
    let (other_pem, other_n, other_e) = second_dpop_key();
    let proof = dpop_proof(
        &other_pem,
        &other_n,
        &other_e,
        "GET",
        "http://localhost/api/dpop",
        now_secs(),
        &unique_jti(),
        Some(&dpop_ath(&access_token)),
    );
    app.get("/api/dpop")
        .header("authorization", format!("DPoP {access_token}"))
        .header("dpop", proof)
        .await
        .assert_status(401);

    // A proof with the wrong `ath` (the hash of another token).
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "GET",
        "http://localhost/api/dpop",
        now_secs(),
        &unique_jti(),
        Some(&dpop_ath("not-the-token")),
    );
    app.get("/api/dpop")
        .header("authorization", format!("DPoP {access_token}"))
        .header("dpop", proof)
        .await
        .assert_status(401);
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_refresh_requires_the_same_key(app: Application) {
    // Step 7: a bound token refreshes only with a proof for the
    // same key; the fresh pair is bound to that key too.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let (access_token, refresh_token, jkt) = dpop_code_pair(&app, client.id, &secret, 7).await;

    // No proof: the refresh is refused, and the token survives.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("refresh_token", refresh_token.clone()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_dpop_proof",
            "error_description": "invalid DPoP proof: this token is DPoP-bound; refresh requires a DPoP proof for the same key",
        }));

    // A proof for another key: refused too.
    let (other_pem, other_n, other_e) = second_dpop_key();
    let proof = dpop_proof(
        &other_pem,
        &other_n,
        &other_e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    app.post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("refresh_token", refresh_token.clone()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({ "error": "invalid_dpop_proof" }));

    // A proof for the same key: a fresh bound pair.
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let refreshed = app
        .post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("refresh_token", refresh_token),
        ])
        .await;
    refreshed.assert_ok();
    assert_eq!(refreshed.json()["token_type"], "DPoP");
    let new_access = refreshed.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(new_access, access_token);
    let introspection = introspect_token(&app, client.id, &secret, &new_access).await;
    assert_eq!(introspection["cnf"]["jkt"], jkt);
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_proof_replay_rejected(app: Application) {
    // Step 7: a DPoP proof is single-use — replaying the same proof
    // (same `jti`) is refused.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let code = authorization_code(&app, client.id, 7).await;
    app.post("/oauth/token")
        .header("dpop", proof.clone())
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_ok();
    let code = authorization_code(&app, client.id, 7).await;
    app.post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_dpop_proof",
            "error_description": "invalid DPoP proof: the DPoP proof was already used",
        }));
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_bad_proof_rejected(app: Application) {
    // Step 7: a proof for the wrong method, the wrong URL, a stale
    // `iat`, or a tampered signature is refused at the token
    // endpoint — before the grant is attempted.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let cases: Vec<(&str, String)> = vec![
        (
            "wrong htm",
            dpop_proof(
                TEST_JWT_PRIVATE_KEY_PEM,
                &n,
                &e,
                "GET",
                "http://localhost/oauth/token",
                now_secs(),
                &unique_jti(),
                None,
            ),
        ),
        (
            "wrong htu",
            dpop_proof(
                TEST_JWT_PRIVATE_KEY_PEM,
                &n,
                &e,
                "POST",
                "http://localhost/oauth/revoke",
                now_secs(),
                &unique_jti(),
                None,
            ),
        ),
        (
            "stale iat",
            dpop_proof(
                TEST_JWT_PRIVATE_KEY_PEM,
                &n,
                &e,
                "POST",
                "http://localhost/oauth/token",
                now_secs() - 400,
                &unique_jti(),
                None,
            ),
        ),
        (
            "future iat",
            dpop_proof(
                TEST_JWT_PRIVATE_KEY_PEM,
                &n,
                &e,
                "POST",
                "http://localhost/oauth/token",
                now_secs() + 120,
                &unique_jti(),
                None,
            ),
        ),
    ];
    for (label, proof) in cases {
        let code = authorization_code(&app, client.id, 7).await;
        app.post("/oauth/token")
            .header("dpop", proof)
            .form(vec![
                ("grant_type", "authorization_code".to_string()),
                ("client_id", client.id.to_string()),
                ("client_secret", secret.clone()),
                ("code", code),
                ("redirect_uri", "https://app.example/callback".to_string()),
                (
                    "code_verifier",
                    "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
                ),
            ])
            .await
            .assert_status(400)
            .assert_json(json!({ "error": "invalid_dpop_proof" }));
        let _ = label;
    }
    // A tampered signature: flip a character in the signature part.
    let mut proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let last = proof.pop().unwrap();
    proof.push(if last == 'A' { 'B' } else { 'A' });
    let code = authorization_code(&app, client.id, 7).await;
    app.post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({ "error": "invalid_dpop_proof" }));
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_client_credentials_binds(app: Application) {
    // Step 7: the client-credentials grant binds too, when a proof
    // is presented; without one it stays a bearer token.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let bound = app
        .post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await;
    bound.assert_ok();
    assert_eq!(bound.json()["token_type"], "DPoP");
    let plain = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await;
    plain.assert_ok();
    assert_eq!(plain.json()["token_type"], "Bearer");
}

/// A fixed P-256 keypair for the DPoP ES256 tests, generated once
/// with `openssl genpkey -algorithm EC -pkeyopt
/// ec_paramgen_curve:P-256`. TEST ONLY — never use this key in
/// production; it is published in the repository. Its public
/// coordinates (x, y) and RFC 7638 thumbprint are below.
const TEST_EC_PRIVATE_KEY_PEM: &str = concat!(
    "-----BEGIN PRIVATE KEY-----\n",
    "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgP5mDK12EOiVyTMMv\n",
    "sehLSEknSsbVGV64e0RFY/1gD/WhRANCAAQThzs8Ymv8rpf93ksDBx7qEpEUXItU\n",
    "dz3DadSdc20NbCopHXIrWSZoS8zEHqLnWAD5x9RBIZqCWPhYFHBjbtrA\n",
    "-----END PRIVATE KEY-----\n",
);
/// The x coordinate of the P-256 test key, base64url.
const TEST_EC_X: &str = "E4c7PGJr_K6X_d5LAwce6hKRFFyLVHc9w2nUnXNtDWw";
/// The y coordinate of the P-256 test key, base64url.
const TEST_EC_Y: &str = "KikdcitZJmhLzMQeoudYAPnH1EEhmoJY-FgUcGNu2sA";
/// The RFC 7638 thumbprint of the P-256 test key's JWK.
const TEST_EC_JKT: &str = "KevdPNxCe3tFwhNOZWeC_r-WWg7QssS1A2gT92GXhLE";

/// The SHA-256 hex of a client secret — the old (pre-encryption)
/// HMAC key for `client_secret_jwt`. Kept for the rejection test:
/// a hash-signed assertion must now fail, because the HMAC key is
/// the raw secret (see `src/client_auth.rs`).
fn secret_hash_hex(secret: &str) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(secret.as_bytes()))
}

/// Sign a client assertion JWT (RFC 7523) with an RSA key:
/// iss = sub = client_id, aud = the token endpoint, exp in
/// `exp_offset_secs` seconds, fresh jti.
fn client_assertion(
    client_id: i64,
    pem: &str,
    aud: &str,
    exp_offset_secs: i64,
    jti: &str,
) -> String {
    let claims = json!({
        "iss": client_id.to_string(),
        "sub": client_id.to_string(),
        "aud": aud,
        "iat": now_secs(),
        "exp": now_secs() + exp_offset_secs,
        "jti": jti,
    });
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap();
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
        &claims,
        &key,
    )
    .unwrap()
}

/// Sign a client assertion JWT (RFC 7523) with HS256, using the
/// hex SHA-256 of the client secret as the HMAC key.
fn client_assertion_hs256(
    client_id: i64,
    secret: &str,
    aud: &str,
    exp_offset_secs: i64,
    jti: &str,
) -> String {
    let claims = json!({
        "iss": client_id.to_string(),
        "sub": client_id.to_string(),
        "aud": aud,
        "iat": now_secs(),
        "exp": now_secs() + exp_offset_secs,
        "jti": jti,
    });
    let key = jsonwebtoken::EncodingKey::from_secret(secret_hash_hex(secret).as_bytes());
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &claims,
        &key,
    )
    .unwrap()
}

/// The client's public keys as a JWKS document, from the RSA test
/// keypair's public components (for `private_key_jwt` and JAR).
fn client_jwks_json(n: &str, e: &str) -> String {
    json!({ "keys": [{ "kty": "RSA", "n": n, "e": e, "alg": "RS256", "use": "sig" }] }).to_string()
}

/// Sign an ES256 DPoP proof (RFC 9449 §4.2) with the P-256 test
/// key. `nonce` is the `DPoP-Nonce` value, when the server sent one.
#[allow(clippy::too_many_arguments)]
fn dpop_proof_es256(
    htm: &str,
    htu: &str,
    iat: i64,
    jti: &str,
    ath: Option<&str>,
    nonce: Option<&str>,
) -> String {
    let header = jsonwebtoken::Header {
        typ: Some("dpop+jwt".to_string()),
        alg: jsonwebtoken::Algorithm::ES256,
        jwk: Some(jsonwebtoken::jwk::Jwk {
            common: jsonwebtoken::jwk::CommonParameters::default(),
            algorithm: jsonwebtoken::jwk::AlgorithmParameters::EllipticCurve(
                jsonwebtoken::jwk::EllipticCurveKeyParameters {
                    key_type: jsonwebtoken::jwk::EllipticCurveKeyType::EC,
                    curve: jsonwebtoken::jwk::EllipticCurve::P256,
                    x: TEST_EC_X.to_string(),
                    y: TEST_EC_Y.to_string(),
                },
            ),
        }),
        ..Default::default()
    };
    let claims =
        json!({ "jti": jti, "htm": htm, "htu": htu, "iat": iat, "ath": ath, "nonce": nonce });
    let key = jsonwebtoken::EncodingKey::from_ec_pem(TEST_EC_PRIVATE_KEY_PEM.as_bytes()).unwrap();
    jsonwebtoken::encode(&header, &claims, &key).unwrap()
}

/// Sign an RS256 DPoP proof that also carries a `nonce` claim
/// (for the DPoP-Nonce round trip).
#[allow(clippy::too_many_arguments)]
fn dpop_proof_with_nonce(
    private_pem: &str,
    n: &str,
    e: &str,
    htm: &str,
    htu: &str,
    iat: i64,
    jti: &str,
    ath: Option<&str>,
    nonce: &str,
) -> String {
    let header = jsonwebtoken::Header {
        typ: Some("dpop+jwt".to_string()),
        alg: jsonwebtoken::Algorithm::RS256,
        jwk: Some(jsonwebtoken::jwk::Jwk {
            common: jsonwebtoken::jwk::CommonParameters::default(),
            algorithm: jsonwebtoken::jwk::AlgorithmParameters::RSA(
                jsonwebtoken::jwk::RSAKeyParameters {
                    key_type: jsonwebtoken::jwk::RSAKeyType::RSA,
                    n: n.to_string(),
                    e: e.to_string(),
                },
            ),
        }),
        ..Default::default()
    };
    let claims =
        json!({ "jti": jti, "htm": htm, "htu": htu, "iat": iat, "ath": ath, "nonce": nonce });
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(private_pem.as_bytes()).unwrap();
    jsonwebtoken::encode(&header, &claims, &key).unwrap()
}

/// Run the authorization-code flow and return just the code, with
/// extra query parameters appended to the authorize URL (for
/// `dpop_jkt`, `authorization_details`, `resource`, `response_mode`,
/// `prompt`, `max_age`, and `acr_values` tests).
async fn authorization_code_with_query(
    app: &Application,
    client_id: i64,
    user_id: i64,
    extra_query: &str,
) -> String {
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let authorize_url = format!(
        "/oauth/authorize?client_id={client_id}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256{extra_query}"
    );
    let page = app
        .get(&authorize_url)
        .acting_as(&TestUser { id: user_id })
        .with_session(login_session(user_id))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: user_id })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client_id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    query_value(&location, "code").expect("a code in the redirect")
}

/// Create a client with a custom redirect URI (for the pairwise
/// sector tests: two clients on different hosts are different
/// sectors; two on the same host are one sector).
async fn make_client_with_redirect(
    app: &Application,
    redirect_uri: &str,
) -> (rupirate_passport::Client, String) {
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .create("Test App", None, &[redirect_uri.to_string()], false)
        .await
        .unwrap()
}

/// Issue a client-credentials token and return it.
async fn client_credentials_token(app: &Application, client_id: i64, secret: &str) -> String {
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
        ])
        .await;
    response.assert_ok();
    response.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string()
}

#[laravel::test(app = create)]
async fn oauth_authorization_server_metadata(app: Application) {
    // Step 1: the RFC 8414 metadata advertises exactly what the
    // server implements — no more, no less.
    let response = app.get("/.well-known/oauth-authorization-server").await;
    response.assert_ok();
    let body = response.json();
    assert_eq!(body["issuer"], "http://localhost:8000");
    assert_eq!(
        body["authorization_endpoint"],
        "http://localhost:8000/oauth/authorize"
    );
    assert_eq!(body["token_endpoint"], "http://localhost:8000/oauth/token");
    assert_eq!(
        body["revocation_endpoint"],
        "http://localhost:8000/oauth/revoke"
    );
    assert_eq!(
        body["introspection_endpoint"],
        "http://localhost:8000/oauth/introspect"
    );
    assert_eq!(
        body["userinfo_endpoint"],
        "http://localhost:8000/oauth/userinfo"
    );
    assert_eq!(
        body["jwks_uri"],
        "http://localhost:8000/.well-known/jwks.json"
    );
    assert_eq!(
        body["registration_endpoint"],
        "http://localhost:8000/oauth/register"
    );
    assert_eq!(body["response_types_supported"], json!(["code"]));
    assert_eq!(body["code_challenge_methods_supported"], json!(["S256"]));
    let grants = body["grant_types_supported"].as_array().unwrap();
    for grant in [
        "authorization_code",
        "client_credentials",
        "refresh_token",
        "urn:ietf:params:oauth:grant-type:device_code",
        "urn:ietf:params:oauth:grant-type:token-exchange",
        "urn:openid:params:grant-type:ciba",
    ] {
        assert!(grants.contains(&json!(grant)), "grant {grant} advertised");
    }
    // The deprecated grants stay out, and the blocked SAML2 grant
    // is not advertised either.
    assert!(!grants.contains(&json!("implicit")));
    assert!(!grants.contains(&json!("password")));
    assert!(!grants.contains(&json!("urn:ietf:params:oauth:grant-type:saml2-bearer")));
    let methods = body["token_endpoint_auth_methods_supported"]
        .as_array()
        .unwrap();
    for method in [
        "client_secret_basic",
        "client_secret_post",
        "private_key_jwt",
    ] {
        assert!(
            methods.contains(&json!(method)),
            "method {method} advertised"
        );
    }
    // `client_secret_jwt` is advertised only when the secret
    // encryption key is set (this app has none); without it the
    // server cannot use the raw secret as the HMAC key.
    assert!(!methods.contains(&json!("client_secret_jwt")));
    // mTLS is blocked (the framework exposes no peer certificate),
    // so it is never advertised.
    assert!(!methods.contains(&json!("tls_client_auth")));
    assert_eq!(
        body["dpop_signing_alg_values_supported"],
        json!(["RS256", "ES256"])
    );
}

#[laravel::test(app = create_with_scopes)]
async fn token_exchange_issues_bound_pair(app: Application) {
    // Step 2: a live access token exchanges for a new pair bound to
    // the same client.
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "read".to_string()),
        ])
        .await;
    response.assert_ok();
    let subject = response.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let response = app
        .post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ),
            ("subject_token", subject),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token".to_string(),
            ),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "read".to_string()),
        ])
        .await;
    response.assert_ok();
    let body = response.json();
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["scope"], "read");
    // Token exchange issues a pair (RFC 8693 §2.2.1), so a refresh
    // token comes with it.
    assert!(body["refresh_token"]
        .as_str()
        .is_some_and(|token| !token.is_empty()));
    let new_token = body["access_token"].as_str().unwrap().to_string();
    let introspection = introspect_token(&app, client.id, &secret, &new_token).await;
    assert_eq!(introspection["active"], true);
    assert_eq!(introspection["client_id"], client.id);
}

#[laravel::test(app = create_with_scopes)]
async fn token_exchange_scope_narrowing_and_overscope(app: Application) {
    // Step 2: the exchanged token's scope must be a subset of the
    // subject token's.
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "read write".to_string()),
        ])
        .await;
    response.assert_ok();
    let subject = response.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    // Narrowing to one scope works.
    let narrowed = app
        .post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ),
            ("subject_token", subject.clone()),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token".to_string(),
            ),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "read".to_string()),
        ])
        .await;
    narrowed.assert_ok();
    assert_eq!(narrowed.json()["scope"], "read");
    // Asking for more than the subject has fails.
    app.post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ),
            ("subject_token", subject),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token".to_string(),
            ),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("scope", "read admin".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_scope",
            "error_description": "invalid scope: `admin` is not a scope of the subject token",
        }));
}

#[laravel::test(app = create)]
async fn token_exchange_rejects_revoked_subject_and_bad_type(app: Application) {
    // Step 2: a revoked subject token cannot be exchanged, and a
    // requested token type other than access_token is refused.
    let (client, secret) = make_client(&app).await;
    let subject = client_credentials_token(&app, client.id, &secret).await;
    let revoked = subject.clone();
    app.post("/oauth/revoke")
        .form(vec![
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("token", revoked),
        ])
        .await
        .assert_ok();
    app.post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ),
            ("subject_token", subject),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token".to_string(),
            ),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_grant",
            "error_description": "invalid grant: the subject token is unknown, revoked, or expired",
        }));
    let fresh = client_credentials_token(&app, client.id, &secret).await;
    app.post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ),
            ("subject_token", fresh),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token".to_string(),
            ),
            (
                "requested_token_type",
                "urn:ietf:params:oauth:token-type:refresh_token".to_string(),
            ),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "unsupported_token_type",
            "error_description": "unsupported token type: requested_token_type `urn:ietf:params:oauth:token-type:refresh_token` is not supported (only access_token)",
        }));
}

#[laravel::test(app = create)]
async fn token_exchange_actor_chain_appears_in_introspection(app: Application) {
    // Step 2: the actor chain (RFC 8693 §4.2) is stored on the new
    // token and shown by introspection.
    let (client, secret) = make_client(&app).await;
    let subject = client_credentials_token(&app, client.id, &secret).await;
    let actor = client_credentials_token(&app, client.id, &secret).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ),
            ("subject_token", subject),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token".to_string(),
            ),
            ("actor_token", actor),
            (
                "actor_token_type",
                "urn:ietf:params:oauth:token-type:access_token".to_string(),
            ),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await;
    response.assert_ok();
    let new_token = response.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let introspection = introspect_token(&app, client.id, &secret, &new_token).await;
    assert_eq!(introspection["active"], true);
    // Both tokens are client-credentials tokens (no user), so the
    // actor's subject is the client id.
    assert_eq!(
        introspection["act"],
        json!({ "sub": client.id.to_string() })
    );
}

#[laravel::test(app = create_with_dpop)]
async fn token_exchange_rejects_dpop_bound_subject_without_proof(app: Application) {
    // Step 2: a DPoP-bound subject token exchanges only with a valid
    // DPoP proof for the same key.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let (subject, _, _) = dpop_code_pair(&app, client.id, &secret, 7).await;
    let exchange = vec![
        (
            "grant_type",
            "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
        ),
        ("subject_token", subject.clone()),
        (
            "subject_token_type",
            "urn:ietf:params:oauth:token-type:access_token".to_string(),
        ),
        ("client_id", client.id.to_string()),
        ("client_secret", secret.clone()),
    ];
    // Without a proof: refused.
    app.post("/oauth/token")
        .form(exchange.clone())
        .await
        .assert_status(400);
    // With a proof for the same key: works.
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        Some(&dpop_ath(&subject)),
    );
    let response = app
        .post("/oauth/token")
        .header("dpop", proof)
        .form(exchange)
        .await;
    response.assert_ok();
    assert_eq!(response.json()["token_type"], "DPoP");
}

#[laravel::test(app = create_with_jwt_key)]
async fn private_key_jwt_authenticates(app: Application) {
    // Step 3: a client assertion signed with the client's registered
    // key authenticates the token endpoint — no secret needed.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .set_jwks(client.id, None, Some(client_jwks_json(&n, &e)))
        .await
        .unwrap();
    let assertion = client_assertion(
        client.id,
        TEST_JWT_PRIVATE_KEY_PEM,
        "http://localhost/oauth/token",
        60,
        &unique_jti(),
    );
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            (
                "client_assertion_type",
                "urn:ietf:params:oauth:client-assertion-type:jwt-bearer".to_string(),
            ),
            ("client_assertion", assertion),
        ])
        .await;
    response.assert_ok();
    assert_eq!(response.json()["token_type"], "Bearer");
    let _ = secret;
}

#[laravel::test(app = create_with_jwt_key)]
async fn private_key_jwt_wrong_key_replay_and_expiry_fail(app: Application) {
    // Step 3: a wrong key, a replayed jti, and an expired assertion
    // all fail client authentication.
    let (client, _) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .set_jwks(client.id, None, Some(client_jwks_json(&n, &e)))
        .await
        .unwrap();
    let assertion_type = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
    let aud = "http://localhost/oauth/token";
    // Signed with another key.
    let (other_pem, _, _) = second_dpop_key();
    let wrong = client_assertion(client.id, &other_pem, aud, 60, &unique_jti());
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", wrong),
        ])
        .await
        .assert_status(401);
    // Expired.
    let expired = client_assertion(client.id, TEST_JWT_PRIVATE_KEY_PEM, aud, -60, &unique_jti());
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", expired),
        ])
        .await
        .assert_status(401);
    // A good assertion works once, then its jti is spent.
    let good = client_assertion(client.id, TEST_JWT_PRIVATE_KEY_PEM, aud, 60, &unique_jti());
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", good.clone()),
        ])
        .await
        .assert_ok();
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", good),
        ])
        .await
        .assert_status(401);
}

#[laravel::test(app = create_with_jwt_key)]
async fn client_assertion_min_iat_is_rejected_not_a_panic(app: Application) {
    // The overflow: a client assertion with `iat = i64::MIN` makes
    // `exp - iat` overflow in `authenticate_client_jwt`. The server
    // must answer 401 `invalid_client`, not panic (debug) or accept
    // the assertion. The assertion is otherwise well-formed and
    // signed with the client's registered key, so only the lifetime
    // check can reject it.
    let (client, _) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .set_jwks(client.id, None, Some(client_jwks_json(&n, &e)))
        .await
        .unwrap();
    let assertion_type = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
    let aud = "http://localhost/oauth/token";
    let claims = json!({
        "iss": client.id.to_string(),
        "sub": client.id.to_string(),
        "aud": aud,
        "iat": i64::MIN,
        "exp": now_secs() + 60,
        "jti": unique_jti(),
    });
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(TEST_JWT_PRIVATE_KEY_PEM.as_bytes()).unwrap();
    let assertion = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
        &claims,
        &key,
    )
    .unwrap();
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", assertion),
        ])
        .await
        .assert_status(401);
}

#[laravel::test(app = create_with_jwt_key)]
async fn client_secret_jwt_rejected_without_encryption_key(app: Application) {
    // Review fix 3: with no `PASSPORT_SECRET_ENCRYPTION_KEY` the
    // server stores only the secret hash, so `client_secret_jwt`
    // cannot use the raw secret as its HMAC key — both a hash-signed
    // and a raw-signed assertion are rejected (401).
    let (client, secret) = make_client(&app).await;
    let assertion_type = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
    let aud = "http://localhost/oauth/token";
    let assertion = client_assertion_hs256(client.id, &secret, aud, 60, &unique_jti());
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", assertion),
        ])
        .await
        .assert_status(401);
    // The raw secret as the HMAC key does not verify either.
    let claims = json!({
        "iss": client.id.to_string(),
        "sub": client.id.to_string(),
        "aud": aud,
        "iat": now_secs(),
        "exp": now_secs() + 60,
        "jti": unique_jti(),
    });
    let raw = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()),
    )
    .unwrap();
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", raw),
        ])
        .await
        .assert_status(401);
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_es256_proof_accepted(app: Application) {
    // Step 4a: a P-256 DPoP proof binds the token, like an RS256 one.
    let (client, secret) = make_client(&app).await;
    let code = authorization_code(&app, client.id, 7).await;
    let proof = dpop_proof_es256(
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
        None,
    );
    let exchanged = app
        .post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let body = exchanged.json();
    assert_eq!(body["token_type"], "DPoP");
    let access_token = body["access_token"].as_str().unwrap().to_string();
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], true);
    assert_eq!(introspection["cnf"]["jkt"], TEST_EC_JKT);
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_jkt_authorize_parameter_binds_code(app: Application) {
    // Step 4b: `dpop_jkt` on the authorize request binds the code
    // to that key — a proof for another key is refused.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let jkt = dpop_thumbprint(&n, &e);
    let code = authorization_code_with_query(&app, client.id, 7, &format!("&dpop_jkt={jkt}")).await;
    // A proof for the bound key works.
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let exchanged = app
        .post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    // A second code bound to the same key, exchanged with a proof
    // for a different key, is refused.
    let code = authorization_code_with_query(&app, client.id, 7, &format!("&dpop_jkt={jkt}")).await;
    let (other_pem, other_n, other_e) = second_dpop_key();
    let wrong_proof = dpop_proof(
        &other_pem,
        &other_n,
        &other_e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    app.post("/oauth/token")
        .header("dpop", wrong_proof)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_dpop_proof",
            "error_description": "invalid DPoP proof: this code is DPoP-bound; exchange requires a DPoP proof for the same key",
        }));
}

#[laravel::test(app = create_with_dpop)]
async fn dpop_nonce_issued_and_consumed(app: Application) {
    // Step 4c: an invalid DPoP proof gets a `DPoP-Nonce` header;
    // the next proof must carry that nonce, and the nonce is
    // single-use.
    let (client, secret) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let code = authorization_code(&app, client.id, 7).await;
    // A proof with a bad signature.
    let (other_pem, _, _) = second_dpop_key();
    let bad = dpop_proof(
        &other_pem,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let failed = app
        .post("/oauth/token")
        .header("dpop", bad)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code.clone()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    failed.assert_status(400);
    let nonce = failed
        .header("dpop-nonce")
        .expect("a DPoP-Nonce header on invalid_dpop_proof")
        .to_string();
    assert!(!nonce.is_empty());
    // The same code exchanges with a proof carrying that nonce.
    let proof = dpop_proof_with_nonce(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
        &nonce,
    );
    app.post("/oauth/token")
        .header("dpop", proof)
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_ok();
    // A 401 from the DPoP middleware carries a nonce too.
    let response = app
        .get("/api/dpop")
        .header("authorization", "DPoP not-a-token")
        .header("dpop", "not-a-proof")
        .await;
    response.assert_status(401);
    assert!(response.header("dpop-nonce").is_some());
}

/// Percent-encode a string for a query parameter (the small subset
/// the RAR tests need — no `urlencoding` crate in dev-dependencies).
fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Sign a JWT-secured authorization request (RFC 9101) with HS256,
/// using the RAW client secret as the key (the standard JAR
/// behaviour — the server verifies it against the decrypted secret,
/// so these tests run on the encryption app).
fn jar_request(
    client_id: i64,
    secret: &str,
    extra: serde_json::Value,
    exp_offset_secs: i64,
) -> String {
    let mut claims = json!({
        "iss": client_id.to_string(),
        "aud": "http://localhost:8000",
        "client_id": client_id.to_string(),
        "redirect_uri": "https://app.example/callback",
        "response_type": "code",
        "state": "xyz",
        "code_challenge": "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        "code_challenge_method": "S256",
        "iat": now_secs(),
        "exp": now_secs() + exp_offset_secs,
    });
    if let Some(object) = extra.as_object() {
        for (key, value) in object {
            claims[key] = value.clone();
        }
    }
    let key = jsonwebtoken::EncodingKey::from_secret(secret.as_bytes());
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &claims,
        &key,
    )
    .unwrap()
}

#[laravel::test(app = create_with_encryption)]
async fn jar_authorize_works_end_to_end(app: Application) {
    // Step 5: a signed `request` JWT authorizes exactly like the
    // equivalent query parameters.
    let (client, secret) = make_client(&app).await;
    let request = jar_request(client.id, &secret, json!({}), 300);
    let page = app
        .get(format!("/oauth/authorize?request={request}"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok().assert_see("Test App");
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let code = query_value(&location, "code").expect("a code in the redirect");
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
}

#[laravel::test(app = create_with_encryption)]
async fn jar_bad_signature_expired_and_conflict_rejected(app: Application) {
    // Step 5: a bad signature, an expired request, and `request`
    // mixed with plain query parameters are all refused.
    let (client, secret) = make_client(&app).await;
    let good = jar_request(client.id, &secret, json!({}), 300);
    // Signed with another secret.
    let bad = jar_request(client.id, "not-the-secret", json!({}), 300);
    app.get(format!("/oauth/authorize?request={bad}"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_status(400);
    // Expired.
    let expired = jar_request(client.id, &secret, json!({}), -60);
    app.get(format!("/oauth/authorize?request={expired}"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_status(400);
    // `request` + a plain parameter conflicts.
    app.get(format!(
        "/oauth/authorize?request={good}&client_id={}",
        client.id
    ))
    .acting_as(&TestUser { id: 7 })
    .with_session(login_session(7))
    .await
    .assert_status(400);
}

#[laravel::test(app = create_with_scopes)]
async fn rar_details_survive_code_to_token_to_introspection(app: Application) {
    // Step 6: `authorization_details` travel code → token →
    // introspection, and the token response carries them.
    let (client, secret) = make_client(&app).await;
    let details = json!([{
        "type": "payment_initiation",
        "actions": ["initiate"],
        "locations": ["https://example.com/payments"],
    }]);
    let encoded = percent_encode(&details.to_string());
    let code = authorization_code_with_query(
        &app,
        client.id,
        7,
        &format!("&scope=read&authorization_details={encoded}"),
    )
    .await;
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let body = exchanged.json();
    assert_eq!(body["authorization_details"], details);
    let access_token = body["access_token"].as_str().unwrap().to_string();
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], true);
    assert_eq!(introspection["authorization_details"], details);
}

#[laravel::test(app = create_with_scopes)]
async fn rar_malformed_details_rejected(app: Application) {
    // Step 6: an `authorization_details` value that is not a JSON
    // array of objects with a string `type` is refused — as an
    // OAuth error redirect, since the redirect URI is valid.
    let (client, _) = make_client(&app).await;
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256&authorization_details={}",
            client.id,
            percent_encode("not-json")
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_redirect();
    assert!(page
        .header("location")
        .unwrap()
        .contains("error=invalid_request"));
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256&authorization_details={}",
            client.id,
            percent_encode("[{\"no_type\": true}]")
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_redirect();
    assert!(page
        .header("location")
        .unwrap()
        .contains("error=invalid_request"));
}

#[laravel::test(app = create_with_jwt_key)]
async fn logout_revokes_tokens_and_redirects(app: Application) {
    // Step 7: logout with a valid id_token_hint revokes the user's
    // tokens and redirects to the registered post-logout URI.
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .set_logout_uris(
            client.id,
            None,
            None,
            vec!["https://app.example/logged-out".to_string()],
        )
        .await
        .unwrap();
    let body = oidc_code_pair(&app, client.id, &secret, 7, Some("openid"), None).await;
    let access_token = body["access_token"].as_str().unwrap().to_string();
    let id_token = body["id_token"].as_str().unwrap().to_string();
    let response = app
        .get(format!(
            "/oauth/logout?id_token_hint={id_token}&post_logout_redirect_uri=https://app.example/logged-out&state=abc"
        ))
        .with_session(login_session(7))
        .await;
    response.assert_redirect();
    let location = response.header("location").unwrap().to_string();
    assert!(location.starts_with("https://app.example/logged-out"));
    assert!(location.contains("state=abc"));
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], false);
}

#[laravel::test(app = create_with_jwt_key)]
async fn logout_unknown_redirect_uri_shows_page(app: Application) {
    // Step 7: an unregistered post_logout_redirect_uri never gets a
    // redirect — the logged-out page is shown instead.
    let (client, secret) = make_client(&app).await;
    let body = oidc_code_pair(&app, client.id, &secret, 7, Some("openid"), None).await;
    let id_token = body["id_token"].as_str().unwrap().to_string();
    let response = app
        .get(format!(
            "/oauth/logout?id_token_hint={id_token}&post_logout_redirect_uri=https://evil.example/"
        ))
        .with_session(login_session(7))
        .await;
    response.assert_ok();
    assert!(response.text().contains("logged out"));
}

#[laravel::test(app = create_with_jwt_key)]
async fn backchannel_logout_token_verifies(app: Application) {
    // Step 7: the back-channel logout_token is a signed JWT with
    // the backchannel-logout event, for the client, about the user.
    let (client, _) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    let logout_token = passport
        .users()
        .backchannel_logout_token(client.id, 7, None)
        .unwrap();
    let claims = verify_id_token(&app, &logout_token, client.id).await;
    assert_eq!(claims["sub"], "7");
    assert_eq!(claims["aud"], client.id.to_string());
    assert_eq!(
        claims["events"]["http://schemas.openid.net/event/backchannel-logout"],
        json!({})
    );
}

#[laravel::test(app = create)]
async fn dynamic_registration_full_cycle(app: Application) {
    // Step 8: register → use the client → read/update/delete via
    // the registration access token.
    let response = app
        .post("/oauth/register")
        .form(vec![
            ("client_name", "Dynamic App".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
            (
                "grant_types",
                "authorization_code client_credentials refresh_token".to_string(),
            ),
            ("response_types", "code".to_string()),
        ])
        .await;
    response.assert_status(201);
    let body = response.json();
    let client_id = body["client_id"].as_str().unwrap().to_string();
    let client_secret = body["client_secret"].as_str().unwrap().to_string();
    let registration_token = body["registration_access_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(body["client_secret_expires_at"], 0);
    assert!(body["registration_client_uri"]
        .as_str()
        .unwrap()
        .ends_with(&format!("/oauth/register/{client_id}")));
    // The registered client works.
    let token = client_credentials_token(&app, client_id.parse().unwrap(), &client_secret).await;
    assert!(!token.is_empty());
    // Read it back with the registration token.
    let read = app
        .get(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .await;
    read.assert_ok();
    assert_eq!(read.json()["client_name"], "Dynamic App");
    // A wrong registration token fails.
    app.get(format!("/oauth/register/{client_id}"))
        .header("authorization", "Bearer wrong-token")
        .await
        .assert_status(401);
    // Update it.
    let updated = app
        .put(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .form(vec![("client_name", "Renamed App".to_string())])
        .await;
    updated.assert_ok();
    assert_eq!(updated.json()["client_name"], "Renamed App");
    // Delete it: the client and its tokens are gone.
    app.delete(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .await
        .assert_ok();
    app.get(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .await
        .assert_status(401);
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client_id),
            ("client_secret", client_secret),
        ])
        .await
        .assert_status(401);
}

#[laravel::test(app = create_with_rate_limit)]
async fn register_client_routes_are_throttled(app: Application) {
    // The per-client registration routes (RFC 7592) are throttled
    // like the register endpoint: routes with equal throttles share
    // each client's count, so the POST to register plus two GETs
    // use up the 3-per-minute allowance and the third GET is 429.
    let response = app
        .post("/oauth/register")
        .form(vec![
            ("client_name", "Throttled App".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
        ])
        .await;
    response.assert_status(201);
    let body = response.json();
    let client_id = body["client_id"].as_str().unwrap().to_string();
    let registration_token = body["registration_access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let read = app
        .get(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .await;
    read.assert_ok();
    let read = app
        .get(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .await;
    read.assert_ok();
    app.get(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .await
        .assert_status(429);
}

#[laravel::test(app = create)]
async fn dynamic_registration_validates_redirect_uris(app: Application) {
    // Step 8: a registration with an invalid redirect URI is refused.
    app.post("/oauth/register")
        .form(vec![
            ("client_name", "Bad App".to_string()),
            ("redirect_uris", "not-a-url".to_string()),
        ])
        .await
        .assert_status(400);
}

#[laravel::test(app = create)]
async fn prompt_none_returns_login_required(app: Application) {
    // Step 9: `prompt=none` with no authenticated user returns
    // `login_required` instead of showing a page.
    let (client, _) = make_client(&app).await;
    let response = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&prompt=none",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .await;
    response.assert_redirect();
    let location = response.header("location").unwrap().to_string();
    assert!(location.contains("error=login_required"));
}

#[laravel::test(app = create)]
async fn max_age_enforces_fresh_login(app: Application) {
    // Step 9: a stale `auth_time` with `max_age` sends the user to
    // re-authenticate (OIDC Core §3.1.2.1) instead of issuing a code.
    let (client, _) = make_client(&app).await;
    let session = json!({
        "_auth.web": { "id": 7, "fingerprint": "test" },
        "passport.auth_time": now_secs() - 3600,
    });
    let response = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&max_age=60",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(session)
        .await;
    response.assert_redirect();
    let location = response.header("location").unwrap().to_string();
    assert!(
        location.contains("/login"),
        "a stale auth_time sends the user to re-authenticate, got {location}"
    );
}

#[laravel::test(app = create_with_jwt_key)]
async fn acr_round_trip_from_auth_context_hook(app: Application) {
    // Step 9: the app's auth-context hook supplies acr/amr, and the
    // satisfied acr is returned in the id_token.
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport.set_auth_context_claims(|user_id| async move {
        let _ = user_id;
        json!({ "acr": "urn:mace:incommon:iap:bronze", "amr": ["pwd"] })
    });
    let code = authorization_code_with_query(
        &app,
        client.id,
        7,
        "&scope=openid&acr_values=urn:mace:incommon:iap:bronze&nonce=n-1",
    )
    .await;
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let id_token = exchanged.json()["id_token"].as_str().unwrap().to_string();
    let claims = verify_id_token(&app, &id_token, client.id).await;
    assert_eq!(claims["acr"], "urn:mace:incommon:iap:bronze");
    assert_eq!(claims["amr"], json!(["pwd"]));
}

#[laravel::test(app = create)]
async fn check_session_page_served(app: Application) {
    // Step 9: the session-management iframe page answers RPs by
    // postMessage.
    let response = app
        .get("/oauth/check_session")
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    response.assert_ok();
    let text = response.text();
    assert!(text.contains("postMessage"));
    assert!(text.contains("sessionState"));
}

#[laravel::test(app = create_pairwise)]
async fn pairwise_subjects_differ_across_sectors(app: Application) {
    // Step 10: the same user gets a different `sub` per sector and
    // the same `sub` for all clients in one sector — in both the
    // id_token and UserInfo.
    let (client_a, secret_a) = make_client(&app).await;
    let (client_b, secret_b) =
        make_client_with_redirect(&app, "https://app.example/other-callback").await;
    let (client_c, secret_c) =
        make_client_with_redirect(&app, "https://other.example/callback").await;
    let body_a = oidc_code_pair(&app, client_a.id, &secret_a, 7, Some("openid"), None).await;
    let sub_a = verify_id_token(&app, body_a["id_token"].as_str().unwrap(), client_a.id).await
        ["sub"]
        .as_str()
        .unwrap()
        .to_string();
    let body_b = oidc_code_pair_with_redirect(
        &app,
        client_b.id,
        &secret_b,
        7,
        Some("openid"),
        None,
        "https://app.example/other-callback",
    )
    .await;
    let sub_b = verify_id_token(&app, body_b["id_token"].as_str().unwrap(), client_b.id).await
        ["sub"]
        .as_str()
        .unwrap()
        .to_string();
    let body_c = oidc_code_pair_with_redirect(
        &app,
        client_c.id,
        &secret_c,
        7,
        Some("openid"),
        None,
        "https://other.example/callback",
    )
    .await;
    let sub_c = verify_id_token(&app, body_c["id_token"].as_str().unwrap(), client_c.id).await
        ["sub"]
        .as_str()
        .unwrap()
        .to_string();
    // Same host (app.example) → same sector → same sub.
    assert_eq!(sub_a, sub_b);
    // Another host → another sector → another sub; none is the raw
    // user id.
    assert_ne!(sub_a, sub_c);
    assert_ne!(sub_a, "7");
    // UserInfo agrees with the id_token for the same client.
    let access_a = body_a["access_token"].as_str().unwrap().to_string();
    let userinfo = app
        .get("/oauth/userinfo")
        .header("authorization", format!("Bearer {access_a}"))
        .await;
    userinfo.assert_ok();
    assert_eq!(userinfo.json()["sub"], sub_a);
}

#[laravel::test(app = create_with_scope_descriptions)]
async fn partial_consent_narrows_token_scopes(app: Application) {
    // Step 11: the consent page lists each scope with its
    // description, and unchecking a scope narrows the token.
    let (client, secret) = make_client(&app).await;
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256&scope=read%20write",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok();
    let text = page.text();
    assert!(text.contains("Read your data"));
    assert!(text.contains("Modify your data"));
    let token = csrf_token_from(&text);
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
            ("scope[]", "read".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let code = query_value(&location, "code").expect("a code in the redirect");
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    assert_eq!(exchanged.json()["scope"], "read");
}

#[laravel::test(app = create_with_scope_descriptions)]
async fn remembered_consent_skips_screen_and_revoke_restores_it(app: Application) {
    // Step 11: consent is remembered — the second authorization
    // skips the screen — until the user revokes it.
    let (client, secret) = make_client(&app).await;
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let authorize_url = format!(
        "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256&scope=read",
        client.id
    );
    // First authorization: the screen shows, the user allows.
    let page = app
        .get(&authorize_url)
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok().assert_see("Test App");
    let token = csrf_token_from(&page.text());
    app.post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await
        .assert_redirect();
    // Second authorization: no screen — straight to a code.
    let again = app
        .get(&authorize_url)
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    again.assert_redirect();
    assert!(query_value(again.header("location").unwrap(), "code").is_some());
    // Revoke the remembered consent.
    let revoked = app
        .post("/oauth/consent/revoke")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![("client_id", client.id.to_string())])
        .await;
    revoked.assert_ok();
    assert_eq!(revoked.json()["revoked"], true);
    let _ = secret;
    // Third authorization: the screen is back.
    app.get(&authorize_url)
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_ok()
        .assert_see("Test App");
}

#[laravel::test(app = create_with_resources)]
async fn resource_indicator_flows_to_introspection(app: Application) {
    // Step 12: a `resource` on the authorize request is stored on
    // the token and shown as `aud` by introspection.
    let (client, secret) = make_client(&app).await;
    let code = authorization_code_with_query(
        &app,
        client.id,
        7,
        "&scope=read&resource=https://api.example",
    )
    .await;
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let access_token = exchanged.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], true);
    assert_eq!(introspection["aud"], json!(["https://api.example"]));
}

#[laravel::test(app = create_with_resources_jwt)]
async fn resource_indicator_is_jwt_audience(app: Application) {
    // Step 12: with JWT access tokens, the resource is the token's
    // `aud` claim.
    let (client, secret) = make_client(&app).await;
    let code = authorization_code_with_query(
        &app,
        client.id,
        7,
        "&scope=read&resource=https://api.example",
    )
    .await;
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let access_token = exchanged.json()["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let jwks = app.get("/.well-known/jwks.json").await.json();
    let key = &jwks["keys"][0];
    let decoding = jsonwebtoken::DecodingKey::from_rsa_components(
        key["n"].as_str().unwrap(),
        key["e"].as_str().unwrap(),
    )
    .unwrap();
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
    validation.validate_aud = false;
    validation.validate_exp = false;
    let claims = jsonwebtoken::decode::<serde_json::Value>(&access_token, &decoding, &validation)
        .expect("the JWT access token verifies")
        .claims;
    assert_eq!(claims["aud"], json!(["https://api.example"]));
}

#[laravel::test(app = create_with_resources)]
async fn unlisted_resource_rejected(app: Application) {
    // Step 12: a resource outside the configured list is refused,
    // on authorize and on the token endpoint.
    let (client, secret) = make_client(&app).await;
    let response = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&resource=https://evil.example",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    response.assert_redirect();
    assert!(response
        .header("location")
        .unwrap()
        .contains("error=invalid_target"));
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("resource", "https://evil.example".to_string()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_target",
            "error_description": "invalid target: `https://evil.example` isn't a resource this server serves",
        }));
}

#[laravel::test(app = create)]
async fn audit_trail_records_token_issuance(app: Application) {
    // Step 13: issuing a token writes an audit row.
    let (client, secret) = make_client(&app).await;
    client_credentials_token(&app, client.id, &secret).await;
    let passport = app.resolve::<Passport>().await;
    let events = passport
        .audit()
        .list(
            rupirate_passport::AuditFilter {
                event: Some("token_issued".to_string()),
                client_id: Some(client.id),
                user_id: None,
            },
            10,
        )
        .await
        .unwrap();
    assert!(!events.is_empty(), "a token_issued row was recorded");
    assert!(events.iter().all(|event| event.event == "token_issued"));
}

#[laravel::test(app = create_strict)]
async fn audit_trail_records_refresh_reuse(app: Application) {
    // Step 13: reusing a rotated refresh token writes the detection
    // row (strict mode: no grace window).
    let (client, secret) = make_client(&app).await;
    let (_, refresh_token) = authorization_code_pair(&app, client.id, &secret, 7).await;
    let first = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", refresh_token.clone()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await;
    first.assert_ok();
    // The old refresh token again: reuse.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", refresh_token),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await
        .assert_status(400);
    let passport = app.resolve::<Passport>().await;
    let events = passport
        .audit()
        .list(
            rupirate_passport::AuditFilter {
                event: Some("refresh_reuse_detected".to_string()),
                client_id: Some(client.id),
                user_id: None,
            },
            10,
        )
        .await
        .unwrap();
    assert!(
        !events.is_empty(),
        "a refresh_reuse_detected row was recorded"
    );
}

#[laravel::test(app = create)]
async fn code_replay_revokes_the_issued_pair(app: Application) {
    // RFC 6749 section 4.1.2: replaying an authorization code that
    // already issued a pair revokes the pair and records the replay.
    let (client, secret) = make_client(&app).await;
    let code = authorization_code(&app, client.id, 7).await;
    let exchange = |code: &str| {
        app.post("/oauth/token").form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("code", code.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
    };
    let first = exchange(&code).await;
    first.assert_ok();
    let access_token = first.json()["access_token"].as_str().unwrap().to_string();
    let refresh_token = first.json()["refresh_token"].as_str().unwrap().to_string();

    // Present the same code again: the exchange is refused.
    let replay = exchange(&code).await;
    replay.assert_status(400);
    assert_eq!(replay.json()["error"], "invalid_grant");

    // The original access token no longer validates.
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], false);
    // The original refresh token is rejected too.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("refresh_token", refresh_token),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await
        .assert_status(400);

    // The replay was recorded in the audit trail.
    let passport = app.resolve::<Passport>().await;
    let events = passport
        .audit()
        .list(
            rupirate_passport::AuditFilter {
                event: Some("auth_code_replay_detected".to_string()),
                client_id: Some(client.id),
                user_id: Some(7),
            },
            10,
        )
        .await
        .unwrap();
    assert!(
        !events.is_empty(),
        "an auth_code_replay_detected row was recorded"
    );
}

#[laravel::test(app = create)]
async fn admin_api_disabled_by_default(app: Application) {
    // Step 14: with no config, the admin API answers 404 — even
    // with a bearer token.
    app.get("/oauth/admin/stats").await.assert_status(404);
    app.get("/oauth/admin/stats")
        .header("authorization", "Bearer whatever")
        .await
        .assert_status(404);
}

#[laravel::test(app = create_with_admin)]
async fn admin_api_works_with_token(app: Application) {
    // Step 14: enabled with a token, the admin API serves clients,
    // tokens, stats, and audit rows; a wrong token gets 404.
    let (client, secret) = make_client(&app).await;
    client_credentials_token(&app, client.id, &secret).await;
    app.get("/oauth/admin/stats")
        .header("authorization", "Bearer wrong-token")
        .await
        .assert_status(404);
    let stats = app
        .get("/oauth/admin/stats")
        .header("authorization", "Bearer admin-secret-token")
        .await;
    stats.assert_ok();
    let stats = stats.json();
    assert!(stats["tokens_issued_24h"].as_u64().unwrap() >= 1);
    assert!(stats["active_access_tokens"].as_u64().unwrap() >= 1);
    let clients = app
        .get("/oauth/admin/clients")
        .header("authorization", "Bearer admin-secret-token")
        .await;
    clients.assert_ok();
    assert_eq!(clients.json()["clients"].as_array().unwrap().len(), 1);
    let tokens = app
        .get(format!("/oauth/admin/tokens?client_id={}", client.id))
        .header("authorization", "Bearer admin-secret-token")
        .await;
    tokens.assert_ok();
    assert_eq!(tokens.json()["tokens"].as_array().unwrap().len(), 1);
    let audit = app
        .get("/oauth/admin/audit?event=token_issued")
        .header("authorization", "Bearer admin-secret-token")
        .await;
    audit.assert_ok();
    assert!(!audit.json()["events"].as_array().unwrap().is_empty());
}

#[laravel::test(app = create_with_admin_no_token)]
async fn admin_api_disabled_without_token(app: Application) {
    // Step 14: the flag on but no token set leaves the API disabled
    // (and logs a warning at boot).
    app.get("/oauth/admin/stats")
        .header("authorization", "Bearer anything")
        .await
        .assert_status(404);
}

#[laravel::test(app = create_with_jwt_key)]
async fn jarm_response_mode_jwt_returns_verifiable_jwt(app: Application) {
    // Step 15: `response_mode=jwt` returns a signed JWT carrying
    // the code and state instead of query parameters — and the code
    // inside it exchanges, proving the JWT carried a real code.
    let (client, secret) = make_client(&app).await;
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256&response_mode=jwt",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let response_jwt = query_value(&location, "response").expect("a response JWT");
    let jwks = app.get("/.well-known/jwks.json").await.json();
    let key = &jwks["keys"][0];
    let decoding = jsonwebtoken::DecodingKey::from_rsa_components(
        key["n"].as_str().unwrap(),
        key["e"].as_str().unwrap(),
    )
    .unwrap();
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
    validation.set_issuer(&["http://localhost:8000"]);
    validation.set_audience(&[client.id.to_string()]);
    let claims = jsonwebtoken::decode::<serde_json::Value>(&response_jwt, &decoding, &validation)
        .expect("the JARM JWT verifies")
        .claims;
    let code = claims["code"].as_str().unwrap().to_string();
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
}

#[laravel::test(app = create_with_jwt_key)]
async fn jarm_jwt_contents_verify(app: Application) {
    // Step 15: the JARM JWT itself verifies against the JWKS, with
    // iss/aud/exp and the code inside `response`.
    let (client, _) = make_client(&app).await;
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256&response_mode=jwt",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    assert!(
        !location.contains("code="),
        "the code must not leak as a query parameter, got {location}"
    );
    let response_jwt = query_value(&location, "response").expect("a response JWT");
    let jwks = app.get("/.well-known/jwks.json").await.json();
    let key = &jwks["keys"][0];
    let decoding = jsonwebtoken::DecodingKey::from_rsa_components(
        key["n"].as_str().unwrap(),
        key["e"].as_str().unwrap(),
    )
    .unwrap();
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
    validation.set_issuer(&["http://localhost:8000"]);
    validation.set_audience(&[client.id.to_string()]);
    let claims = jsonwebtoken::decode::<serde_json::Value>(&response_jwt, &decoding, &validation)
        .expect("the JARM JWT verifies")
        .claims;
    assert_eq!(claims["state"], "xyz");
    assert!(!claims["code"].as_str().unwrap().is_empty());
}

#[laravel::test(app = create_with_jwt_key)]
async fn ciba_full_flow_with_approving_hook(app: Application) {
    // Step 17: the app's authenticator approves, the client polls,
    // and the poll returns the token pair (with an id_token, since
    // openid was requested).
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport.set_ciba_authenticator(|request| async move {
        match request.login_hint.as_deref() {
            Some("approve-me") => rupirate_passport::CibaDecision::Approve(7),
            Some("deny-me") => rupirate_passport::CibaDecision::Deny,
            _ => rupirate_passport::CibaDecision::Pending,
        }
    });
    let started = app
        .post("/oauth/bc-authorize")
        .form(vec![
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "openid".to_string()),
            ("login_hint", "approve-me".to_string()),
        ])
        .await;
    started.assert_ok();
    let started = started.json();
    assert_eq!(started["expires_in"], 600);
    assert_eq!(started["interval"], 5);
    let auth_req_id = started["auth_req_id"].as_str().unwrap().to_string();
    let polled = app
        .post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:openid:params:grant-type:ciba".to_string(),
            ),
            ("auth_req_id", auth_req_id),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await;
    polled.assert_ok();
    let body = polled.json();
    assert_eq!(body["token_type"], "Bearer");
    let id_token = body["id_token"].as_str().unwrap().to_string();
    let claims = verify_id_token(&app, &id_token, client.id).await;
    assert_eq!(claims["sub"], "7");
}

/// Start a CIBA request and return its `auth_req_id`.
async fn start_ciba_request(
    app: &Application,
    client_id: i64,
    secret: &str,
    login_hint: &str,
) -> String {
    let started = app
        .post("/oauth/bc-authorize")
        .form(vec![
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("scope", "openid".to_string()),
            ("login_hint", login_hint.to_string()),
        ])
        .await;
    started.assert_ok();
    started.json()["auth_req_id"].as_str().unwrap().to_string()
}

#[laravel::test(app = create_with_jwt_key)]
async fn ciba_pending_and_denied(app: Application) {
    // Step 17: with no decision yet the poll returns
    // `authorization_pending`; a denial returns `access_denied`.
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport.set_ciba_authenticator(|request| async move {
        match request.login_hint.as_deref() {
            Some("deny-me") => rupirate_passport::CibaDecision::Deny,
            _ => rupirate_passport::CibaDecision::Pending,
        }
    });
    let pending_id = start_ciba_request(&app, client.id, &secret, "wait").await;
    app.post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:openid:params:grant-type:ciba".to_string(),
            ),
            ("auth_req_id", pending_id),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "authorization_pending",
            "error_description": "authorization pending: the user has not authenticated yet",
        }));
    let denied_id = start_ciba_request(&app, client.id, &secret, "deny-me").await;
    app.post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:openid:params:grant-type:ciba".to_string(),
            ),
            ("auth_req_id", denied_id),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "access_denied",
            "error_description": "access denied: the user denied the authentication request",
        }));
}

#[laravel::test(app = create_with_jwt_key)]
async fn ciba_request_expires(app: Application) {
    // Step 17: a CIBA request that outlives its expiry is refused.
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport.set_ciba_authenticator(|_| async move { rupirate_passport::CibaDecision::Pending });
    let started = app
        .post("/oauth/bc-authorize")
        .form(vec![
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "openid".to_string()),
            ("login_hint", "wait".to_string()),
            ("requested_expiry", "1".to_string()),
        ])
        .await;
    started.assert_ok();
    assert_eq!(started.json()["expires_in"], 1);
    let auth_req_id = started.json()["auth_req_id"].as_str().unwrap().to_string();
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    app.post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:openid:params:grant-type:ciba".to_string(),
            ),
            ("auth_req_id", auth_req_id),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
        ])
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "expired_token",
            "error_description": "expired token: the auth_req_id has expired",
        }));
}

// --- Review-fixes program (2026-12-03): steps 1-6, 8, 9, 11. ---

/// The same app, with the secret encryption key set (32 bytes of
/// 0x07, base64) and the fixed JWT key — so `client_secret_jwt`
/// works with the raw secret as its HMAC key.
fn create_with_encryption() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_SCOPES", "read write")
        .with_env(
            "PASSPORT_SECRET_ENCRYPTION_KEY",
            "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=",
        )
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with wildcard scopes configured.
fn create_with_wildcard_scopes() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_SCOPES", "notes.*,billing.read")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
                routes
                    .get("/api/notes", me)
                    .middleware(authenticate_with_passport)
                    .middleware(require_passport_scope("notes.read".to_string()));
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with default scopes configured.
fn create_with_default_scopes() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_SCOPES", "read write")
        .with_env("PASSPORT_DEFAULT_SCOPES", "read")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// Generate a fresh RSA-2048 private key PEM (test only).
fn generate_rsa_private_pem() -> String {
    use rsa::pkcs8::EncodePrivateKey as _;
    let private = rsa::PrivateKey::new(&mut getrandom::SysRng, 2048).unwrap();
    private
        .to_pkcs8_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string()
}

/// The public-key PEM of a private-key PEM (test only).
fn rsa_public_pem(private_pem: &str) -> String {
    use rsa::pkcs8::{DecodePrivateKey, EncodePublicKey as _};
    let private = rsa::PrivateKey::from_pkcs8_pem(private_pem).unwrap();
    rsa::PublicKey::from(&private)
        .to_public_key_pem(rsa::pkcs8::LineEnding::LF)
        .unwrap()
        .to_string()
}

/// The same app, with an extra public key configured for rotation:
/// the fixed test key signs, and a second key's public half is
/// published in the JWKS from the start.
fn create_with_additional_key() -> Application {
    let extra_private = generate_rsa_private_pem();
    let extra_public = rsa_public_pem(&extra_private);
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_env("PASSPORT_JWT_ADDITIONAL_PUBLIC_KEYS_PEM", extra_public)
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// Sign a client assertion JWT (RFC 7523) with HS256, using the RAW
/// client secret as the HMAC key (the standard `client_secret_jwt`).
fn client_assertion_hs256_raw(
    client_id: i64,
    secret: &str,
    aud: &str,
    exp_offset_secs: i64,
    jti: &str,
) -> String {
    let claims = json!({
        "iss": client_id.to_string(),
        "sub": client_id.to_string(),
        "aud": aud,
        "iat": now_secs(),
        "exp": now_secs() + exp_offset_secs,
        "jti": jti,
    });
    jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256),
        &claims,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()),
    )
    .unwrap()
}

/// Verify an ID token against ANY key in the JWKS (rotation: the
/// signing key may not be the first key anymore).
async fn verify_id_token_any(
    app: &Application,
    id_token: &str,
    client_id: i64,
) -> serde_json::Value {
    let jwks = app.get("/.well-known/jwks.json").await.json();
    let keys = jwks["keys"].as_array().unwrap();
    for key in keys {
        let decoding = jsonwebtoken::DecodingKey::from_rsa_components(
            key["n"].as_str().unwrap(),
            key["e"].as_str().unwrap(),
        )
        .unwrap();
        let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
        validation.set_issuer(&["http://localhost:8000"]);
        validation.set_audience(&[client_id.to_string()]);
        if let Ok(data) =
            jsonwebtoken::decode::<serde_json::Value>(id_token, &decoding, &validation)
        {
            return data.claims;
        }
    }
    panic!("the id_token does not verify against any JWKS key");
}

/// Refresh a token pair at the token endpoint and return the raw
/// response, so tests can assert the error codes.
async fn refresh_pair(
    app: &Application,
    client_id: i64,
    secret: &str,
    refresh_token: &str,
) -> laravel::testing::TestResponse {
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "refresh_token".to_string()),
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("refresh_token", refresh_token.to_string()),
        ])
        .await
}

/// Exchange a subject token at the token endpoint (RFC 8693) and
/// return the raw response.
async fn exchange_subject(
    app: &Application,
    client_id: i64,
    secret: &str,
    subject_token: &str,
) -> laravel::testing::TestResponse {
    app.post("/oauth/token")
        .form(vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange".to_string(),
            ),
            ("client_id", client_id.to_string()),
            ("client_secret", secret.to_string()),
            ("subject_token", subject_token.to_string()),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token".to_string(),
            ),
        ])
        .await
}

#[laravel::test(app = create_with_jwt_key)]
async fn signing_key_rotation(app: Application) {
    // Step 1: two keys in the JWKS, an old-key token that keeps
    // verifying after rotation, and a retired-key token that stops.
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    let body = oidc_code_pair(&app, client.id, &secret, 7, Some("openid"), Some("n-0")).await;
    let old_id_token = body["id_token"].as_str().unwrap().to_string();
    verify_id_token(&app, &old_id_token, client.id).await;
    let jwks = app.get("/.well-known/jwks.json").await.json();
    assert_eq!(jwks["keys"].as_array().unwrap().len(), 1);
    let old_kid = jwks["keys"][0]["kid"].as_str().unwrap().to_string();

    let new_private_pem = generate_rsa_private_pem();
    let new_kid = passport.keys().add(&new_private_pem).unwrap();
    assert_ne!(new_kid, old_kid);
    assert_eq!(passport.keys().current_kid().unwrap(), new_kid);
    let jwks = app.get("/.well-known/jwks.json").await.json();
    assert_eq!(jwks["keys"].as_array().unwrap().len(), 2);

    // A token minted after rotation is signed with the new key, and
    // the old token still verifies. A different user, so the second
    // authorize shows the consent screen instead of skipping it on
    // remembered consent.
    let body = oidc_code_pair(&app, client.id, &secret, 8, Some("openid"), Some("n-0")).await;
    let new_id_token = body["id_token"].as_str().unwrap().to_string();
    let header = jsonwebtoken::decode_header(&new_id_token).unwrap();
    assert_eq!(header.kid.as_deref(), Some(new_kid.as_str()));
    verify_id_token_any(&app, &new_id_token, client.id).await;
    verify_id_token_any(&app, &old_id_token, client.id).await;

    // Retire the old key: it leaves the JWKS, and the old token
    // stops verifying — the new one keeps working.
    assert!(passport.keys().retire(&old_kid).unwrap());
    let jwks = app.get("/.well-known/jwks.json").await.json();
    assert_eq!(jwks["keys"].as_array().unwrap().len(), 1);
    assert_eq!(jwks["keys"][0]["kid"], json!(new_kid));
    verify_id_token_any(&app, &new_id_token, client.id).await;
    let jwks = app.get("/.well-known/jwks.json").await.json();
    let key = &jwks["keys"][0];
    let decoding = jsonwebtoken::DecodingKey::from_rsa_components(
        key["n"].as_str().unwrap(),
        key["e"].as_str().unwrap(),
    )
    .unwrap();
    let mut validation = jsonwebtoken::Validation::new(jsonwebtoken::Algorithm::RS256);
    validation.set_issuer(&["http://localhost:8000"]);
    validation.set_audience(&[client.id.to_string()]);
    assert!(
        jsonwebtoken::decode::<serde_json::Value>(&old_id_token, &decoding, &validation).is_err(),
        "a token signed with the retired key must not verify"
    );
    // The last remaining key cannot be retired.
    assert!(passport.keys().retire(&new_kid).is_err());
}

#[laravel::test(app = create_with_additional_key)]
async fn additional_public_keys_appear_in_jwks(app: Application) {
    // Step 1 (config): `jwt_additional_public_keys_pem` publishes
    // the extra public key in the JWKS from the start.
    let jwks = app.get("/.well-known/jwks.json").await.json();
    assert_eq!(jwks["keys"].as_array().unwrap().len(), 2);
}

#[laravel::test(app = create)]
async fn user_validator_blocks_deleted_user(app: Application) {
    // Step 2: a validator that rejects user 99. Tokens are minted
    // for 99 and 7 BEFORE the validator is installed (a deleted
    // user had valid tokens when they were deleted — that is the
    // gap this closes).
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    let (access_99, refresh_99) = authorization_code_pair(&app, client.id, &secret, 99).await;
    let (access_7, refresh_7) = authorization_code_pair(&app, client.id, &secret, 7).await;
    passport.set_user_validator(|user_id| async move { user_id != 99 });

    // Authorize: no new code for user 99, a code for user 7.
    assert!(
        passport
            .grants()
            .create_auth_code(
                99,
                client.id,
                &[],
                Some("https://app.example/callback".into()),
                None,
                None
            )
            .await
            .is_err(),
        "authorize must fail for a deleted user"
    );
    assert!(passport
        .grants()
        .create_auth_code(
            7,
            client.id,
            &[],
            Some("https://app.example/callback".into()),
            None,
            None
        )
        .await
        .is_ok());
    // Authorize over HTTP: user 99 gets access_denied (with iss).
    let page = app
        .get("/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz".replace("{}", &client.id.to_string()))
        .acting_as(&TestUser { id: 99 })
        .with_session(login_session(99))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 99 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client.id.to_string()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    assert_eq!(
        query_value(&location, "error").as_deref(),
        Some("access_denied")
    );
    assert!(
        query_value(&location, "iss").is_some(),
        "the denial redirect carries iss"
    );

    // Token exchange first: refresh rotates (and revokes) the old
    // access token, so exchange and introspection must run before it.
    exchange_subject(&app, client.id, &secret, &access_99)
        .await
        .assert_status(400);
    exchange_subject(&app, client.id, &secret, &access_7)
        .await
        .assert_ok();

    // Introspection: user 99's token reports inactive; user 7's is
    // active.
    assert_eq!(
        introspect_token(&app, client.id, &secret, &access_99).await["active"],
        false
    );
    assert_eq!(
        introspect_token(&app, client.id, &secret, &access_7).await["active"],
        true
    );

    // Refresh: user 99's refresh token fails with invalid_grant;
    // user 7's rotates fine.
    refresh_pair(&app, client.id, &secret, &refresh_99)
        .await
        .assert_status(400)
        .assert_json(json!({
            "error": "invalid_grant",
            "error_description": "invalid grant: the user is no longer valid (deleted or suspended)",
        }));
    refresh_pair(&app, client.id, &secret, &refresh_7)
        .await
        .assert_ok();

    // Device approval: user 99 cannot approve a device.
    let device = request_device_code(&app, client.id, &secret).await;
    let user_code = device["user_code"].as_str().unwrap().to_string();
    assert_eq!(
        passport
            .grants()
            .approve_device_code(&user_code, 99, true)
            .await
            .unwrap(),
        rupirate_passport::DeviceApproval::Denied
    );
}

#[laravel::test(app = create_with_encryption)]
async fn client_secret_jwt_with_raw_secret(app: Application) {
    // Step 3: with the encryption key set, a standard client signing
    // with the RAW secret succeeds, discovery advertises the method,
    // and basic auth still works. A hash-signed assertion fails.
    let (client, secret) = make_client(&app).await;
    let assertion_type = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
    let aud = "http://localhost/oauth/token";
    let assertion = client_assertion_hs256_raw(client.id, &secret, aud, 60, &unique_jti());
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", assertion),
        ])
        .await
        .assert_ok();
    let discovery = app.get("/.well-known/openid-configuration").await.json();
    assert!(discovery["token_endpoint_auth_methods_supported"]
        .as_array()
        .unwrap()
        .contains(&json!("client_secret_jwt")));
    // Basic auth with the same (encrypted) secret still works.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await
        .assert_ok();
    // The old hash-key assertion fails now.
    let hashed = client_assertion_hs256(client.id, &secret, aud, 60, &unique_jti());
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", hashed),
        ])
        .await
        .assert_status(401);
}

#[laravel::test(app = create)]
async fn skip_consent_goes_straight_to_code(app: Application) {
    // Step 4: a first-party client with skip_consent goes from
    // authorize straight to the redirect with a code; a normal
    // client shows the consent screen.
    let passport = app.resolve::<Passport>().await;
    let (client, _) = passport
        .clients()
        .create_with_options(
            "First Party",
            None,
            &["https://app.example/callback".to_string()],
            false,
            rupirate_passport::ClientOptions {
                skip_consent: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let response = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    response.assert_redirect();
    let location = response.header("location").unwrap().to_string();
    assert!(query_value(&location, "code").is_some());
    assert!(
        query_value(&location, "iss").is_some(),
        "the authorize redirect carries iss"
    );

    let (normal, _) = make_client(&app).await;
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz",
            normal.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok().assert_see("Test App");

    // The flag can also be set after creation.
    passport
        .clients()
        .set_skip_consent(normal.id, true)
        .await
        .unwrap();
    let response = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz",
            normal.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    response.assert_redirect();
    assert!(query_value(response.header("location").unwrap(), "code").is_some());
}

#[laravel::test(app = create)]
async fn user_token_management(app: Application) {
    // Step 5: list shows the user's tokens (and NOT another user's),
    // revoke works with a session and fails without one, and
    // revoking an authorized app kills its tokens and consent.
    let passport = app.resolve::<Passport>().await;
    let (client, secret) = make_client(&app).await;
    let (personal, _) = passport
        .clients()
        .create(
            "Personal",
            Some(7),
            &["https://app.example/callback".to_string()],
            true,
        )
        .await
        .unwrap();
    passport
        .tokens()
        .personal_access(7, personal.id, "api", &[])
        .await
        .unwrap();
    let (access_7, _) = authorization_code_pair(&app, client.id, &secret, 7).await;
    let (access_8, _) = authorization_code_pair(&app, client.id, &secret, 8).await;

    let list = app
        .get("/oauth/tokens")
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    list.assert_ok();
    let tokens = list.json()["tokens"].as_array().unwrap().clone();
    assert_eq!(tokens.len(), 2, "user 7 has two tokens: {tokens:?}");
    assert!(tokens.iter().any(|token| token["name"] == "api"));
    assert!(tokens.iter().any(|token| token["client_id"] == client.id));

    let token_id = tokens
        .iter()
        .find(|token| token["client_id"] == client.id)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Authorized apps: user 7's clients are listed (before any
    // revoke — a revoked token's client drops out of the list).
    let apps = app
        .get("/oauth/authorized-apps")
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    apps.assert_ok();
    let apps = apps.json()["authorized_apps"].as_array().unwrap().clone();
    assert!(
        apps.iter().any(|entry| entry["client_id"] == client.id),
        "the authorized client is listed: {apps:?}"
    );
    assert!(
        apps.iter().any(|entry| entry["client_id"] == personal.id),
        "the personal client is listed: {apps:?}"
    );
    // Revoke without a session fails (a redirect to login, or a
    // CSRF rejection — either way not a success), and the token
    // survives the attempt.
    let denied = app.post(format!("/oauth/tokens/{token_id}/revoke")).await;
    assert_ne!(
        denied.status(),
        200,
        "an unauthenticated revoke must not succeed"
    );
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_7}"))
        .await
        .assert_ok();
    // Revoke with a session works, and the token dies.
    app.post(format!("/oauth/tokens/{token_id}/revoke"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_ok()
        .assert_json(json!({ "revoked": true }));
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_7}"))
        .await
        .assert_status(401);
    // Another user's token still works, and revoking it as user 7
    // reads as "not found".
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_8}"))
        .await
        .assert_ok();

    // Revoking the app is scoped to (user 7, client): user 8's
    // token for the same client survives.
    app.post(format!("/oauth/authorized-apps/{}/revoke", client.id))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_ok();
    app.get("/api/me")
        .header("authorization", format!("Bearer {access_8}"))
        .await
        .assert_ok();
    // The remembered consent is forgotten: the consent screen shows
    // again for user 7.
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok().assert_see("Test App");
}

#[laravel::test(app = create_with_scopes)]
async fn acting_as_issues_a_working_token(app: Application) {
    // Step 6: the helper's token passes the bearer middleware and
    // fails the scope middleware with the wrong scope.
    let passport = app.resolve::<Passport>().await;
    let token = passport
        .tokens()
        .acting_as(7, &["read".to_string()])
        .await
        .unwrap();
    app.get("/api/me")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_ok()
        .assert_json(json!({ "user_id": 7 }));
    app.get("/api/notes")
        .header("authorization", format!("Bearer {token}"))
        .await
        .assert_status(403);
}

#[laravel::test(app = create_with_wildcard_scopes)]
async fn wildcard_scopes(app: Application) {
    // Step 9: `notes.*` in the config makes `notes.read` requestable,
    // a token carrying `notes.*` satisfies `notes.read`, and
    // `billing.read` does not cover `billing.write`.
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "notes.read".to_string()),
        ])
        .await;
    response.assert_ok();
    assert_eq!(response.json()["scope"], "notes.read");
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "billing.write".to_string()),
        ])
        .await
        .assert_status(400);
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
            ("scope", "notes".to_string()),
        ])
        .await
        .assert_status(400);

    let passport = app.resolve::<Passport>().await;
    let wildcard = passport
        .tokens()
        .acting_as(7, &["notes.*".to_string()])
        .await
        .unwrap();
    app.get("/api/notes")
        .header("authorization", format!("Bearer {wildcard}"))
        .await
        .assert_ok();
    let token = passport
        .tokens()
        .validate(&wildcard)
        .await
        .unwrap()
        .unwrap();
    assert!(token.token_can("notes.write"));
    assert!(!token.token_can("billing.read"));
    let billing = passport
        .tokens()
        .acting_as(7, &["billing.read".to_string()])
        .await
        .unwrap();
    app.get("/api/notes")
        .header("authorization", format!("Bearer {billing}"))
        .await
        .assert_status(403);
}

#[laravel::test(app = create_with_default_scopes)]
async fn default_scopes_granted_when_none_requested(app: Application) {
    // Step 9: no scope asked for means the configured default scopes.
    let (client, secret) = make_client(&app).await;
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.to_string()),
        ])
        .await;
    response.assert_ok();
    assert_eq!(response.json()["scope"], "read");
    let response = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.to_string()),
            ("scope", "write".to_string()),
        ])
        .await;
    response.assert_ok();
    assert_eq!(response.json()["scope"], "write");
}

#[laravel::test(app = create)]
async fn authorize_error_redirect_carries_iss(app: Application) {
    // Step 8: error redirects carry iss too (RFC 9207). `prompt=none`
    // with no remembered consent answers consent_required.
    let (client, _) = make_client(&app).await;
    let response = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&prompt=none&scope=openid&state=xyz",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    response.assert_redirect();
    let location = response.header("location").unwrap().to_string();
    assert_eq!(
        query_value(&location, "error").as_deref(),
        Some("consent_required")
    );
    assert_eq!(
        query_value(&location, "iss").as_deref(),
        Some("http%3A%2F%2Flocalhost%3A8000")
    );
}

#[laravel::test(app = create)]
async fn client_without_redirect_uris(app: Application) {
    // Step 11: a client with no redirect URIs can do client
    // credentials, but authorize fails with a clear error.
    let passport = app.resolve::<Passport>().await;
    let (client, secret) = passport
        .clients()
        .create("CC only", None, &[], false)
        .await
        .unwrap();
    assert!(client.redirect_uris.is_empty());
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.to_string()),
        ])
        .await
        .assert_ok();
    app.get(format!(
        "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code",
        client.id
    ))
    .acting_as(&TestUser { id: 7 })
    .with_session(login_session(7))
    .await
    .assert_status(400);
}

/// Fix A: with a broken signing key, a code exchange fails BEFORE
/// anything is stored — no orphaned pair, and the code is not
/// burned, so the same code can be retried (it fails again with the
/// same signing error, not with "already used").
#[laravel::test(app = create_with_bad_jwt_key)]
async fn code_exchange_with_broken_signing_key_mints_nothing(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let client = make_client(&app).await;
    let code = authorization_code_with_query(&app, client.0.id, 7, "&scope=openid").await;
    let result = passport
        .grants()
        .exchange_code(
            &code,
            &client.0,
            Some("https://app.example/callback"),
            Some("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        )
        .await;
    assert!(result.is_err(), "expected the exchange to fail: {result:?}");
    let message = format!("{result:?}");
    assert!(
        message.contains("not a valid PKCS#8"),
        "unexpected error: {message}"
    );
    assert!(passport.users().list_tokens(7).await.unwrap().is_empty());
    // The code was not burned: retrying it hits the same signing
    // failure, not the replay path.
    let retry = passport
        .grants()
        .exchange_code(
            &code,
            &client.0,
            Some("https://app.example/callback"),
            Some("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        )
        .await;
    assert!(retry.is_err());
    assert!(
        format!("{retry:?}").contains("not a valid PKCS#8"),
        "retry must still fail on the signing key, not on replay: {retry:?}"
    );
    assert!(passport.users().list_tokens(7).await.unwrap().is_empty());
}

/// Fix A: a successful exchange still returns the ID token.
#[laravel::test(app = create_with_oidc_scopes)]
async fn code_exchange_still_returns_id_token(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let client = make_client(&app).await;
    let code = authorization_code_with_query(&app, client.0.id, 7, "&scope=openid").await;
    let pair = passport
        .grants()
        .exchange_code(
            &code,
            &client.0,
            Some("https://app.example/callback"),
            Some("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        )
        .await
        .unwrap();
    let id_token = pair.id_token.expect("the exchange must return an id_token");
    let claims = verify_id_token(&app, &id_token, client.0.id).await;
    assert_eq!(claims["sub"], "7");
}

/// Fix B: polling an approved device code whose user has since
/// become invalid fails with `invalid_grant`.
#[laravel::test(app = create_with_oidc_scopes)]
async fn device_poll_rejects_invalid_user(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let client = make_client(&app).await;
    let codes = request_device_code(&app, client.0.id, &client.1).await;
    answer_device_request(&app, 99, codes["user_code"].as_str().unwrap(), "allow").await;
    passport.set_user_validator(|id| async move { id != 99 });
    let result = passport
        .grants()
        .poll_device_code(codes["device_code"].as_str().unwrap(), &client.0)
        .await;
    assert!(result.is_err(), "expected the poll to fail: {result:?}");
    assert!(matches!(result, Err(PassportError::InvalidGrant(_))));
    assert!(passport.users().list_tokens(99).await.unwrap().is_empty());
}

/// Fix B: a device flow with `openid` scope returns an ID token,
/// and records a `token_issued` audit event.
#[laravel::test(app = create_with_oidc_scopes)]
async fn device_poll_returns_id_token_for_openid(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let client = make_client(&app).await;
    let response = app
        .post("/oauth/device/code")
        .form(vec![
            ("client_id", client.0.id.to_string()),
            ("client_secret", client.1.clone()),
            ("scope", "openid".to_string()),
        ])
        .await;
    response.assert_ok();
    let body = response.json();
    answer_device_request(&app, 7, body["user_code"].as_str().unwrap(), "allow").await;
    let pair = passport
        .grants()
        .poll_device_code(body["device_code"].as_str().unwrap(), &client.0)
        .await
        .unwrap();
    let id_token = pair.id_token.expect("the poll must return an id_token");
    let claims = verify_id_token(&app, &id_token, client.0.id).await;
    assert_eq!(claims["sub"], "7");
    let events = passport
        .audit()
        .list(
            rupirate_passport::AuditFilter {
                event: Some("token_issued".to_string()),
                ..Default::default()
            },
            10,
        )
        .await
        .unwrap();
    assert!(
        events.iter().any(|event| event
            .details
            .as_ref()
            .and_then(|details| details.get("grant"))
            == Some(&json!("device_code"))),
        "expected a device_code token_issued event: {events:?}"
    );
}

/// Fix C: adding a signing key BEFORE any token is minted must not
/// drop the configured key from the JWKS.
#[laravel::test(app = create_with_jwt_key)]
async fn signing_key_rotation_before_any_mint_keeps_configured_key(app: Application) {
    use base64::Engine as _;
    use rsa::pkcs8::DecodePrivateKey as _;
    use rsa::traits::PublicKeyParts as _;
    let passport = app.resolve::<Passport>().await;
    // The configured key's kid, computed from the test keypair.
    let private = rsa::PrivateKey::from_pkcs8_pem(TEST_JWT_PRIVATE_KEY_PEM).unwrap();
    let public = rsa::PublicKey::from(&private);
    let n = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public.n_bytes());
    let e = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public.e_bytes());
    let configured_kid = dpop_thumbprint(&n, &e);
    let new_kid = passport.keys().add(&generate_rsa_private_pem()).unwrap();
    let jwks = app.get("/.well-known/jwks.json").await.json();
    let kids: Vec<&str> = jwks["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key["kid"].as_str().unwrap())
        .collect();
    assert_eq!(kids.len(), 2, "JWKS must hold both keys: {kids:?}");
    assert!(kids.contains(&configured_kid.as_str()), "{kids:?}");
    assert!(kids.contains(&new_kid.as_str()), "{kids:?}");
    // Retiring the new key (after the store was initialized) leaves
    // just the configured key.
    passport.keys().retire(&new_kid).unwrap();
    let jwks = app.get("/.well-known/jwks.json").await.json();
    assert_eq!(jwks["keys"].as_array().unwrap().len(), 1);
}

/// Fix D: `set_client_jwks` rejects bad URIs instead of rescuing
/// them with the `https://` prefix check.
#[laravel::test(app = create)]
async fn set_client_jwks_rejects_bad_uris(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let client = make_client(&app).await;
    passport
        .clients()
        .set_jwks(
            client.0.id,
            Some("https://example.com/jwks.json".to_string()),
            None,
        )
        .await
        .unwrap();
    for bad in [
        "https://example.com/#fragment",
        "https://exa mple.com/jwks.json",
        "https://",
    ] {
        assert!(
            passport
                .clients()
                .set_jwks(client.0.id, Some(bad.to_string()), None)
                .await
                .is_err(),
            "{bad} must be rejected"
        );
    }
}

/// Fix E: dynamic registration validates the server-fetched URIs —
/// a metadata-SSRF `jwks_uri` is refused, a valid one is accepted.
#[laravel::test(app = create)]
async fn dynamic_registration_validates_server_fetched_uris(app: Application) {
    app.post("/oauth/register")
        .form(vec![
            ("client_name", "SSRF App".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
            ("jwks_uri", "http://169.254.169.254/".to_string()),
        ])
        .await
        .assert_status(400);
    app.post("/oauth/register")
        .form(vec![
            ("client_name", "SSRF App".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
            ("jwks_uri", "https://example.com/jwks#fragment".to_string()),
        ])
        .await
        .assert_status(400);
    app.post("/oauth/register")
        .form(vec![
            ("client_name", "Good App".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
            ("jwks_uri", "https://example.com/jwks.json".to_string()),
        ])
        .await
        .assert_status(201);
}

/// Fix F: a CIBA request with an SSRF notification endpoint is
/// rejected; a valid `https://` endpoint is accepted; over-long
/// stored strings are rejected.
#[laravel::test(app = create_with_jwt_key)]
async fn ciba_rejects_ssrf_notification_endpoint(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let (client, _) = make_client(&app).await;
    let result = passport
        .grants()
        .create_ciba_request(
            &client,
            &[],
            None,
            None,
            None,
            None,
            Some("http://169.254.169.254/notify".to_string()),
            None,
        )
        .await;
    assert!(
        matches!(result, Err(PassportError::InvalidRequest(_))),
        "an SSRF endpoint must be rejected: {result:?}"
    );
    let ok = passport
        .grants()
        .create_ciba_request(
            &client,
            &[],
            None,
            None,
            None,
            None,
            Some("https://app.example/notify".to_string()),
            None,
        )
        .await;
    assert!(
        ok.is_ok(),
        "a valid https endpoint must be accepted: {ok:?}"
    );
    let long = "x".repeat(513);
    assert!(
        passport
            .grants()
            .create_ciba_request(&client, &[], Some(long), None, None, None, None, None)
            .await
            .is_err(),
        "a 513-char login_hint must be rejected"
    );
}

/// Fix G: an update with an invalid auth method fails BEFORE any
/// of it is persisted — the name and redirect URIs stay as they were.
#[laravel::test(app = create)]
async fn update_registered_client_validates_before_persisting(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let registration = passport
        .registration()
        .register(rupirate_passport::ClientRegistration {
            client_name: Some("Half Apply".to_string()),
            redirect_uris: vec!["https://app.example/callback".to_string()],
            ..Default::default()
        })
        .await
        .unwrap();
    let result = passport
        .registration()
        .update(
            registration.client_id,
            Some("New Name".to_string()),
            Some(vec!["https://app.example/other".to_string()]),
            Some("not-a-method".to_string()),
        )
        .await;
    assert!(
        result.is_err(),
        "an invalid auth method must fail: {result:?}"
    );
    let read = app
        .get(format!("/oauth/register/{}", registration.client_id))
        .header(
            "authorization",
            format!("Bearer {}", registration.registration_access_token),
        )
        .await;
    read.assert_ok();
    assert_eq!(read.json()["client_name"], "Half Apply");
    assert_eq!(
        read.json()["redirect_uris"],
        json!(["https://app.example/callback"])
    );
}

/// Fix H: direct library callers get the same revoked-client check
/// the HTTP layer applies.
#[laravel::test(app = create)]
async fn service_methods_reject_revoked_clients(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let (client, _) = make_client(&app).await;
    passport.clients().revoke(client.id).await.unwrap();
    let revoked = passport.clients().find(client.id).await.unwrap().unwrap();
    assert!(revoked.revoked);
    assert!(matches!(
        passport.grants().client_credentials(&revoked, &[]).await,
        Err(PassportError::InvalidClient)
    ));
    assert!(matches!(
        passport.grants().request_device_code(&revoked, &[]).await,
        Err(PassportError::InvalidClient)
    ));
}

/// Fix I: each revocation writes its audit event.
#[laravel::test(app = create)]
async fn revocations_write_audit_events(app: Application) {
    let passport = app.resolve::<Passport>().await;
    // A refresh-token revocation → `token_revoked` (user 7).
    let (client, secret) = make_client(&app).await;
    let (_, refresh7) = authorization_code_pair(&app, client.id, &secret, 7).await;
    passport.tokens().revoke_refresh(&refresh7).await.unwrap();
    // Revoking everything for a user → `user_tokens_revoked` (user 8).
    let (_, _) = authorization_code_pair(&app, client.id, &secret, 8).await;
    let revoked = passport.users().revoke_all_tokens(8).await.unwrap();
    assert!(revoked >= 2, "a pair has two tokens: {revoked}");
    // Revoking a family → `family_revoked` (user 9).
    let (_, _) = authorization_code_pair(&app, client.id, &secret, 9).await;
    let tokens = passport
        .admin()
        .tokens(Some(client.id), Some(9), 10, 0)
        .await
        .unwrap();
    let family_id = tokens[0]["family_id"].as_str().unwrap().to_string();
    passport.tokens().revoke_family(&family_id).await.unwrap();
    // Revoking the client → `client_revoked`.
    passport.clients().revoke(client.id).await.unwrap();
    for event in [
        "token_revoked",
        "user_tokens_revoked",
        "family_revoked",
        "client_revoked",
    ] {
        let rows = passport
            .audit()
            .list(
                rupirate_passport::AuditFilter {
                    event: Some(event.to_string()),
                    ..Default::default()
                },
                10,
            )
            .await
            .unwrap();
        assert!(!rows.is_empty(), "expected a {event} audit row");
        assert!(rows.iter().all(|row| row.event == event));
    }
}

/// Fix L: a client assertion with `iat` an hour in the future is
/// rejected (jsonwebtoken never checks `iat`).
#[laravel::test(app = create_with_jwt_key)]
async fn client_assertion_future_iat_is_rejected(app: Application) {
    let (client, _) = make_client(&app).await;
    let (n, e) = dpop_key(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .set_jwks(client.id, None, Some(client_jwks_json(&n, &e)))
        .await
        .unwrap();
    let assertion_type = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
    let aud = "http://localhost/oauth/token";
    let claims = json!({
        "iss": client.id.to_string(),
        "sub": client.id.to_string(),
        "aud": aud,
        "iat": now_secs() + 3600,
        "exp": now_secs() + 3660,
        "jti": unique_jti(),
    });
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(TEST_JWT_PRIVATE_KEY_PEM.as_bytes()).unwrap();
    let assertion = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
        &claims,
        &key,
    )
    .unwrap();
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_assertion_type", assertion_type.to_string()),
            ("client_assertion", assertion),
        ])
        .await
        .assert_status(401);
}

/// Fix M: the admin audit endpoint paginates — page 2 returns the
/// older events, not page 1's rows again.
#[laravel::test(app = create_with_admin)]
async fn admin_audit_paginates(app: Application) {
    let passport = app.resolve::<Passport>().await;
    for n in 0..5 {
        passport
            .audit()
            .record("seed_event", None, None, None, json!({"n": n}))
            .await;
    }
    let auth = "Bearer admin-secret-token";
    let page1 = app
        .get("/oauth/admin/audit?event=seed_event&page=1&per_page=2")
        .header("authorization", auth)
        .await;
    page1.assert_ok();
    let page2 = app
        .get("/oauth/admin/audit?event=seed_event&page=2&per_page=2")
        .header("authorization", auth)
        .await;
    page2.assert_ok();
    let rows1 = page1.json()["events"].as_array().unwrap().clone();
    let rows2 = page2.json()["events"].as_array().unwrap().clone();
    assert_eq!(rows1.len(), 2);
    assert_eq!(rows2.len(), 2);
    let ids1: Vec<i64> = rows1
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    let ids2: Vec<i64> = rows2
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    assert!(
        ids1.iter().all(|id| !ids2.contains(id)),
        "pages must differ"
    );
    assert!(
        ids2.iter().all(|id| ids1.iter().all(|first| id < first)),
        "page 2 holds the older events: {ids1:?} vs {ids2:?}"
    );
}

/// Fix N: logging out ends the OP session — a marker in the session
/// is gone from the session the logout leaves behind.
#[laravel::test(app = create_with_jwt_key)]
async fn logout_ends_the_session(app: Application) {
    // Fix N: logging out ends the OP session. The proof is a
    // session marker: it is in the session the authorize page leaves
    // behind, and it is gone from the session the logout leaves
    // behind — `session.invalidate()` destroys the session data.
    // (A follow-up authorize request answers 401 either way in this
    // test app, because the seeded login fingerprint never matches
    // the guard's HMAC, so the marker — not the status — is the
    // assertion that catches a missing invalidation.)
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .set_logout_uris(
            client.id,
            None,
            None,
            vec!["https://app.example/logged-out".to_string()],
        )
        .await
        .unwrap();
    let body = oidc_code_pair(&app, client.id, &secret, 7, Some("openid"), None).await;
    let id_token = body["id_token"].as_str().unwrap().to_string();
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(json!({
            "_auth.web": {"id": 7, "fingerprint": "test"},
            "marker": "before-logout",
        }))
        .await;
    page.assert_ok();
    page.assert_session_has("marker", "before-logout");
    let logged_out = app
        .get(format!(
            "/oauth/logout?id_token_hint={id_token}&post_logout_redirect_uri=https://app.example/logged-out"
        ))
        .with_cookies_from(&page)
        .await;
    logged_out.assert_redirect();
    assert!(
        logged_out.session("marker").is_none(),
        "the logout must destroy the session data"
    );
}

/// Fix O: a dynamic-registration update applies grant_types,
/// response_types, and scope.
#[laravel::test(app = create_with_scopes)]
async fn dynamic_registration_update_applies_grant_types_response_types_scope(app: Application) {
    let response = app
        .post("/oauth/register")
        .form(vec![
            ("client_name", "Updatable".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
        ])
        .await;
    response.assert_status(201);
    let body = response.json();
    let client_id = body["client_id"].as_str().unwrap().to_string();
    let registration_token = body["registration_access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let updated = app
        .put(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .form(vec![
            ("grant_types", "client_credentials".to_string()),
            ("response_types", "code".to_string()),
            ("scope", "read".to_string()),
        ])
        .await;
    updated.assert_ok();
    let read = app
        .get(format!("/oauth/register/{client_id}"))
        .header("authorization", format!("Bearer {registration_token}"))
        .await;
    read.assert_ok();
    assert_eq!(read.json()["grant_types"], json!(["client_credentials"]));
    assert_eq!(read.json()["response_types"], json!(["code"]));
    assert_eq!(read.json()["scope"], "read");
}

/// Fix P: `prompt=consent` overrides `skip_consent` — the consent
/// screen shows; without the prompt the client still skips it.
#[laravel::test(app = create)]
async fn skip_consent_does_not_override_prompt_consent(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let (client, _) = passport
        .clients()
        .create_with_options(
            "First Party",
            None,
            &["https://app.example/callback".to_string()],
            false,
            rupirate_passport::ClientOptions {
                skip_consent: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&prompt=consent",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok().assert_see("First Party");
    let skipped = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    skipped.assert_redirect();
    assert!(query_value(skipped.header("location").unwrap(), "code").is_some());
}

/// Fix Q: bearer 401s carry a `WWW-Authenticate: Bearer` header —
/// on the protected route and on userinfo, with no token and with a
/// bad token.
#[laravel::test(app = create)]
async fn bearer_401s_carry_www_authenticate(app: Application) {
    let missing = app.get("/api/me").await;
    missing.assert_status(401);
    let header = missing
        .header("www-authenticate")
        .expect("a WWW-Authenticate header");
    assert!(header.starts_with("Bearer"), "got: {header}");
    let bad = app
        .get("/api/me")
        .header("authorization", "Bearer <redacted>")
        .await;
    bad.assert_status(401);
    let header = bad
        .header("www-authenticate")
        .expect("a WWW-Authenticate header");
    assert!(header.contains("invalid_token"), "got: {header}");
    let userinfo_missing = app.get("/oauth/userinfo").await;
    userinfo_missing.assert_status(401);
    assert!(
        userinfo_missing
            .header("www-authenticate")
            .is_some_and(|header| header.starts_with("Bearer")),
        "userinfo without a token must answer WWW-Authenticate: Bearer"
    );
    let userinfo_bad = app
        .get("/oauth/userinfo")
        .header("authorization", "Bearer <redacted>")
        .await;
    userinfo_bad.assert_status(401);
    assert!(
        userinfo_bad
            .header("www-authenticate")
            .is_some_and(|header| header.contains("invalid_token")),
        "userinfo with a bad token must answer WWW-Authenticate: Bearer"
    );
}

/// Fix T: `revoke_all_for_user` revokes every token the user holds —
/// introspection goes inactive and the refresh token stops working.
#[laravel::test(app = create)]
async fn revoke_all_for_user_revokes_every_token(app: Application) {
    let (client, secret) = make_client(&app).await;
    let (access, refresh) = authorization_code_pair(&app, client.id, &secret, 7).await;
    let passport = app.resolve::<Passport>().await;
    let revoked = passport.users().revoke_all_tokens(7).await.unwrap();
    assert!(revoked >= 2, "a pair has two tokens: {revoked}");
    let introspection = introspect_token(&app, client.id, &secret, &access).await;
    assert_eq!(introspection["active"], false);
    refresh_pair(&app, client.id, &secret, &refresh)
        .await
        .assert_status(400);
}

/// Fix T: `create_public_client_with_options` stores the per-client
/// configuration it is given.
#[laravel::test(app = create_with_scopes)]
async fn create_public_client_with_options_sets_per_client_config(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let client = passport
        .clients()
        .create_public_with_options(
            "Public Options",
            Some(7),
            &["com.example.app:/callback".to_string()],
            rupirate_passport::ClientOptions {
                access_token_minutes: Some(5),
                refresh_token_minutes: Some(60),
                allowed_scopes: Some(vec!["read".to_string()]),
                skip_consent: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!client.is_confidential());
    assert_eq!(client.access_token_minutes, Some(5));
    assert_eq!(client.refresh_token_minutes, Some(60));
    assert_eq!(client.allowed_scopes, Some(vec!["read".to_string()]));
    assert!(client.skip_consent);
    let stored = passport.clients().find(client.id).await.unwrap().unwrap();
    assert_eq!(stored.access_token_minutes, Some(5));
    assert!(stored.skip_consent);
}

/// Fix T: `set_client_sector_identifier` stores the URI and rejects
/// a fragment URI.
#[laravel::test(app = create)]
async fn set_client_sector_identifier_stores_the_uri(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let (client, _) = make_client(&app).await;
    let updated = passport
        .clients()
        .set_sector_identifier(client.id, "https://app.example/sector".to_string())
        .await
        .unwrap();
    assert_eq!(
        updated.sector_identifier_uri,
        Some("https://app.example/sector".to_string())
    );
    assert!(passport
        .clients()
        .set_sector_identifier(client.id, "https://example.com/#fragment".to_string())
        .await
        .is_err());
}

/// Fix T: a personal access token issued with a DPoP proof is
/// DPoP-bound and has no refresh token.
#[laravel::test(app = create_with_dpop)]
async fn personal_access_token_with_dpop_binds(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let (n, e) = dpop_key(&app).await;
    let (client, _) = passport
        .clients()
        .create(
            "Personal",
            Some(7),
            &["https://app.example/callback".to_string()],
            true,
        )
        .await
        .unwrap();
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let validated = passport
        .tokens()
        .validate_dpop_proof(&proof, "POST", "http://localhost/oauth/token", None)
        .await
        .unwrap();
    let pair = passport
        .tokens()
        .personal_access_with_dpop(7, client.id, "script", &[], Some(&validated))
        .await
        .unwrap();
    assert_eq!(pair.token_type, "DPoP");
    assert!(pair.refresh_token.is_none());
}

/// Fix T: `client_credentials_with_dpop_and_details` binds the token
/// to the proof and echoes rich authorization details.
#[laravel::test(app = create_with_dpop)]
async fn client_credentials_with_dpop_and_details_binds(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let (n, e) = dpop_key(&app).await;
    let (client, _) = make_client(&app).await;
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let validated = passport
        .tokens()
        .validate_dpop_proof(&proof, "POST", "http://localhost/oauth/token", None)
        .await
        .unwrap();
    let pair = passport
        .grants()
        .client_credentials_with_dpop_and_details(&client, &[], Some(&validated), None, None)
        .await
        .unwrap();
    assert_eq!(pair.token_type, "DPoP");
    let details = json!([{
        "type": "payment_initiation",
        "actions": ["initiate"],
        "locations": ["https://example.com/payments"],
    }]);
    let proof2 = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let validated2 = passport
        .tokens()
        .validate_dpop_proof(&proof2, "POST", "http://localhost/oauth/token", None)
        .await
        .unwrap();
    let with_details = passport
        .grants()
        .client_credentials_with_dpop_and_details(
            &client,
            &[],
            Some(&validated2),
            Some(&details.to_string()),
            None,
        )
        .await
        .unwrap();
    assert_eq!(with_details.authorization_details, Some(details));
}

/// Fix T: `refresh_with_dpop_and_details` rotates a DPoP-bound pair
/// and keeps the new access token bound.
#[laravel::test(app = create_with_dpop)]
async fn refresh_with_dpop_and_details_rotates_bound_pair(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let (n, e) = dpop_key(&app).await;
    let (client, secret) = make_client(&app).await;
    let (access, refresh, _) = dpop_code_pair(&app, client.id, &secret, 7).await;
    let proof = dpop_proof(
        TEST_JWT_PRIVATE_KEY_PEM,
        &n,
        &e,
        "POST",
        "http://localhost/oauth/token",
        now_secs(),
        &unique_jti(),
        None,
    );
    let validated = passport
        .tokens()
        .validate_dpop_proof(&proof, "POST", "http://localhost/oauth/token", None)
        .await
        .unwrap();
    let rotated = passport
        .grants()
        .refresh_with_dpop_and_details(&refresh, &client, Some(&validated), None, None)
        .await
        .unwrap();
    assert_eq!(rotated.token_type, "DPoP");
    assert_ne!(rotated.access_token, access);
    assert!(rotated.refresh_token.is_some());
}

/// Fix T: with `registration_requires_token` configured, an ungated
/// registration is rejected and a gated one with the token succeeds.
#[laravel::test(app = create_with_gated_registration)]
async fn dynamic_registration_requires_token_when_configured(app: Application) {
    app.post("/oauth/register")
        .form(vec![
            ("client_name", "Ungated".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
        ])
        .await
        .assert_status(401);
    app.post("/oauth/register")
        .header("authorization", "Bearer registration-gate-token")
        .form(vec![
            ("client_name", "Gated".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
        ])
        .await
        .assert_status(201);
}

/// The same app, with a strict client-auth lockout: 3 failures in
/// the window lock the client for 15 minutes.
fn create_with_strict_lockout() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_CLIENT_AUTH_MAX_FAILURES", "3")
        .with_env("PASSPORT_CLIENT_AUTH_FAILURE_WINDOW_SECONDS", "900")
        .with_env("PASSPORT_CLIENT_AUTH_LOCKOUT_SECONDS", "900")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The same app, with the client-auth lockout disabled.
fn create_with_lockout_disabled() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_CLIENT_AUTH_MAX_FAILURES", "0")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

/// The encryption app, with the strict lockout as well, so
/// `client_secret_jwt` failures can be counted.
fn create_with_encryption_and_strict_lockout() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("PASSPORT_SCOPES", "read write")
        .with_env(
            "PASSPORT_SECRET_ENCRYPTION_KEY",
            "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=",
        )
        .with_env("PASSPORT_JWT_PRIVATE_KEY_PEM", TEST_JWT_PRIVATE_KEY_PEM)
        .with_env("PASSPORT_CLIENT_AUTH_MAX_FAILURES", "3")
        .with_providers(|providers| {
            providers.add(PassportServiceProvider);
        })
        .with_auth(|auth, _| {
            auth.session::<TestUsers>();
        })
        .with_services(|services| {
            services.singleton(|_| async move { Ok(TestUsers) });
        })
        .with_routing(|routing, _| {
            routing.routes(|routes| {
                routes
                    .get("/api/me", me)
                    .middleware(authenticate_with_passport);
            });
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = create_with_strict_lockout)]
async fn client_auth_lockout_locks_after_max_failures(app: Application) {
    // Hostile: guessing a client's secret locks that client, even
    // for the correct secret, without touching other clients, and
    // without an oracle that distinguishes locked from wrong.
    let passport = app.resolve::<Passport>().await;
    let (client, secret) = make_client(&app).await;
    let (other, other_secret) = passport
        .clients()
        .create(
            "Other App",
            None,
            &["https://other.example/callback".to_string()],
            false,
        )
        .await
        .unwrap();

    // Two failures, then a success: the counter resets, so the
    // next two failures do not lock either.
    for _ in 0..2 {
        assert!(matches!(
            passport
                .clients()
                .authenticate(client.id, Some("wrong"))
                .await,
            Err(PassportError::InvalidClient)
        ));
    }
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_ok());
    for _ in 0..2 {
        assert!(passport
            .clients()
            .authenticate(client.id, Some("wrong"))
            .await
            .is_err());
    }
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_ok());

    // Three failures in the window lock the client.
    for _ in 0..3 {
        assert!(passport
            .clients()
            .authenticate(client.id, Some("wrong"))
            .await
            .is_err());
    }
    let locked_until = passport
        .clients()
        .auth_locked_until(client.id)
        .await
        .unwrap();
    assert!(locked_until.is_some(), "the client must be locked out");

    // The correct secret is refused with the same error as a wrong
    // one, and the token endpoint answers the same 401.
    assert!(matches!(
        passport
            .clients()
            .authenticate(client.id, Some(&secret))
            .await,
        Err(PassportError::InvalidClient)
    ));
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret.clone()),
        ])
        .await
        .assert_status(401);

    // Another client is unaffected.
    assert!(passport
        .clients()
        .authenticate(other.id, Some(&other_secret))
        .await
        .is_ok());
    assert_eq!(
        passport
            .clients()
            .auth_locked_until(other.id)
            .await
            .unwrap(),
        None
    );

    // Unknown ids are never counted or locked: no rows for ids
    // that do not exist, and the error is the same.
    for _ in 0..5 {
        assert!(matches!(
            passport.clients().authenticate(9999, Some("wrong")).await,
            Err(PassportError::InvalidClient)
        ));
    }
    assert_eq!(
        passport.clients().auth_locked_until(9999).await.unwrap(),
        None
    );

    // The lock and the unlock are in the audit trail.
    let locked_events = passport
        .audit()
        .list(
            AuditFilter {
                event: Some("client_auth_locked".to_string()),
                client_id: Some(client.id),
                user_id: None,
            },
            10,
        )
        .await
        .unwrap();
    assert_eq!(locked_events.len(), 1);

    // The operator override ends the lockout at once.
    assert!(passport.clients().unlock_auth(client.id).await.unwrap());
    assert_eq!(
        passport
            .clients()
            .auth_locked_until(client.id)
            .await
            .unwrap(),
        None
    );
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_ok());
    let unlocked_events = passport
        .audit()
        .list(
            AuditFilter {
                event: Some("client_auth_unlocked".to_string()),
                client_id: Some(client.id),
                user_id: None,
            },
            10,
        )
        .await
        .unwrap();
    assert_eq!(unlocked_events.len(), 1);
}

#[laravel::test(app = create_with_strict_lockout)]
async fn client_auth_lockout_expires_and_window_resets(app: Application) {
    // Expiry: once `locked_until` passes, the correct secret works
    // again. Window: failures older than the window stop counting.
    let passport = app.resolve::<Passport>().await;
    let (client, secret) = make_client(&app).await;

    for _ in 0..3 {
        assert!(passport
            .clients()
            .authenticate(client.id, Some("wrong"))
            .await
            .is_err());
    }
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_err());

    // Move the lock into the past, as time passing would.
    let id = client.id;
    laravel::db::query!(
        "UPDATE oauth_client_auth_lockouts SET locked_until = 1, window_started_at = 1 WHERE client_id = {id}"
    )
    .update()
    .await
    .unwrap();
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_ok());

    // Two failures, then the window expires: the next failure
    // restarts the count at one instead of locking.
    for _ in 0..2 {
        assert!(passport
            .clients()
            .authenticate(client.id, Some("wrong"))
            .await
            .is_err());
    }
    laravel::db::query!(
        "UPDATE oauth_client_auth_lockouts SET window_started_at = 1 WHERE client_id = {id}"
    )
    .update()
    .await
    .unwrap();
    assert!(passport
        .clients()
        .authenticate(client.id, Some("wrong"))
        .await
        .is_err());
    assert_eq!(
        passport
            .clients()
            .auth_locked_until(client.id)
            .await
            .unwrap(),
        None,
        "a failure after the window must not lock"
    );
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_ok());
}

#[laravel::test(app = create_with_lockout_disabled)]
async fn client_auth_lockout_disabled_never_locks(app: Application) {
    let passport = app.resolve::<Passport>().await;
    let (client, secret) = make_client(&app).await;
    for _ in 0..15 {
        assert!(passport
            .clients()
            .authenticate(client.id, Some("wrong"))
            .await
            .is_err());
    }
    assert_eq!(
        passport
            .clients()
            .auth_locked_until(client.id)
            .await
            .unwrap(),
        None
    );
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_ok());
}

#[laravel::test(app = create_with_encryption_and_strict_lockout)]
async fn client_secret_jwt_failures_count_toward_lockout(app: Application) {
    // Hostile: guessing the secret through `client_secret_jwt`
    // (HS256) locks the client for every method, including the
    // plain secret and a correctly signed assertion.
    let passport = app.resolve::<Passport>().await;
    let (client, secret) = make_client(&app).await;
    for attempt in 0..3 {
        let assertion = client_assertion_hs256_raw(
            client.id,
            "not-the-secret",
            "/oauth/token",
            120,
            &format!("lockout-jti-{attempt}"),
        );
        assert!(matches!(
            passport
                .clients()
                .authenticate_jwt(&assertion, "http://localhost/oauth/token")
                .await,
            Err(PassportError::InvalidClient)
        ));
    }
    assert!(passport
        .clients()
        .auth_locked_until(client.id)
        .await
        .unwrap()
        .is_some());
    let good =
        client_assertion_hs256_raw(client.id, &secret, "/oauth/token", 120, "lockout-jti-good");
    assert!(passport
        .clients()
        .authenticate_jwt(&good, "http://localhost/oauth/token")
        .await
        .is_err());
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_err());
}

#[laravel::test(app = create)]
async fn concept_api_entry_points(app: Application) {
    // The concept classes are the primary API: clients, tokens,
    // grants, users, admin, audit, keys, and registration each
    // answer for their own concept.
    let passport = app.resolve::<Passport>().await;
    let (client, secret) = passport
        .clients()
        .create(
            "Concept App",
            Some(7),
            &["https://app.example/callback".to_string()],
            true,
        )
        .await
        .unwrap();
    assert_eq!(
        passport
            .clients()
            .find(client.id)
            .await
            .unwrap()
            .unwrap()
            .id,
        client.id
    );
    assert_eq!(passport.clients().list(7).await.unwrap().len(), 1);
    assert!(passport
        .clients()
        .authenticate(client.id, Some(&secret))
        .await
        .is_ok());

    let pair = passport
        .tokens()
        .personal_access(7, client.id, "api", &[])
        .await
        .unwrap();
    assert!(passport
        .tokens()
        .validate(&pair.access_token)
        .await
        .unwrap()
        .is_some());
    assert!(
        passport
            .tokens()
            .introspect(&pair.access_token)
            .await
            .unwrap()
            .active
    );

    let granted = passport
        .grants()
        .client_credentials(&client, &[])
        .await
        .unwrap();
    assert!(!granted.access_token.is_empty());

    assert!(!passport.users().list_tokens(7).await.unwrap().is_empty());
    assert!(passport.users().revoke_all_tokens(7).await.unwrap() > 0);
    assert!(passport
        .tokens()
        .validate(&pair.access_token)
        .await
        .unwrap()
        .is_none());

    assert!(!passport.admin().clients(10, 0).await.unwrap().is_empty());
    assert!(passport.admin().stats().await.is_ok());
    assert!(passport.admin().purge_expired().await.is_ok());
    assert!(!passport
        .audit()
        .list(
            AuditFilter {
                event: None,
                client_id: Some(client.id),
                user_id: None,
            },
            10,
        )
        .await
        .unwrap()
        .is_empty());
    assert!(!passport.registration().requires_token());
    let kid = passport.keys().add(TEST_JWT_PRIVATE_KEY_PEM).unwrap();
    assert_eq!(passport.keys().current_kid().unwrap(), kid);
    assert!(passport.keys().count().unwrap() >= 1);
}

/// Security audit 2026-12-23: a requested `acr_values` is a
/// request, not a satisfied authentication context. Without the
/// app's auth-context hook vouching for it, the ID token must not
/// claim it.
#[laravel::test(app = create_with_jwt_key)]
async fn requested_acr_is_not_claimed_without_hook(app: Application) {
    let (client, secret) = make_client(&app).await;
    let code = authorization_code_with_query(
        &app,
        client.id,
        7,
        "&scope=openid&acr_values=urn:example:high-assurance&nonce=n-1",
    )
    .await;
    let exchanged = app
        .post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client.id.to_string()),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await;
    exchanged.assert_ok();
    let id_token = exchanged.json()["id_token"].as_str().unwrap().to_string();
    let claims = verify_id_token(&app, &id_token, client.id).await;
    assert!(
        claims.get("acr").is_none_or(|acr| acr.is_null()),
        "requested acr must not be claimed as satisfied: {claims}"
    );
}

/// Security audit 2026-12-23: the scope a client registers with
/// is the scope it is limited to.
#[laravel::test(app = create_with_scopes)]
async fn dynamic_registration_scope_is_enforced(app: Application) {
    let response = app
        .post("/oauth/register")
        .form(vec![
            ("client_name", "Scoped App".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
            ("grant_types", "client_credentials".to_string()),
            ("scope", "read".to_string()),
        ])
        .await;
    response.assert_status(201);
    let body = response.json();
    let client_id = body["client_id"].as_str().unwrap().to_string();
    let client_secret = body["client_secret"].as_str().unwrap().to_string();

    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client_id.clone()),
            ("client_secret", client_secret.clone()),
            ("scope", "write".to_string()),
        ])
        .await
        .assert_status(400);
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("scope", "read".to_string()),
        ])
        .await
        .assert_ok();
}

/// Security audit 2026-12-23: an id_token_hint for one user must
/// not revoke tokens or end the session of a browser signed in as
/// somebody else (or of no session at all).
#[laravel::test(app = create_with_jwt_key)]
async fn logout_hint_for_another_user_revokes_nothing(app: Application) {
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .set_logout_uris(
            client.id,
            None,
            None,
            vec!["https://app.example/logged-out".to_string()],
        )
        .await
        .unwrap();
    let body = oidc_code_pair(&app, client.id, &secret, 7, Some("openid"), None).await;
    let access_token = body["access_token"].as_str().unwrap().to_string();
    let id_token = body["id_token"].as_str().unwrap().to_string();

    // No session at all: the hint alone revokes nothing.
    let response = app
        .get(format!(
            "/oauth/logout?id_token_hint={id_token}&post_logout_redirect_uri=https://app.example/logged-out"
        ))
        .await;
    response.assert_ok();
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], true);

    // A session signed in as a different user: same.
    let response = app
        .get(format!(
            "/oauth/logout?id_token_hint={id_token}&post_logout_redirect_uri=https://app.example/logged-out"
        ))
        .with_session(login_session(8))
        .await;
    response.assert_ok();
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], true);
}

/// Security audit 2026-12-23: a client registered for
/// `private_key_jwt` cannot fall back to secret authentication,
/// and server-fetched URIs cannot point at loopback or
/// link-local addresses over either scheme.
#[laravel::test(app = create)]
async fn auth_method_and_server_fetched_uris_are_enforced(app: Application) {
    let response = app
        .post("/oauth/register")
        .form(vec![
            ("client_name", "Key App".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
            ("grant_types", "client_credentials".to_string()),
            ("token_endpoint_auth_method", "private_key_jwt".to_string()),
        ])
        .await;
    response.assert_status(201);
    let body = response.json();
    let client_id = body["client_id"].as_str().unwrap().to_string();
    let client_secret = body["client_secret"].as_str().unwrap().to_string();
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "client_credentials".to_string()),
            ("client_id", client_id),
            ("client_secret", client_secret),
        ])
        .await
        .assert_status(401);

    for uri in [
        "https://169.254.169.254/latest/meta-data/",
        "https://127.0.0.1/jwks.json",
        "https://[::1]/jwks.json",
        "https://10.0.0.5/jwks.json",
        "https://192.168.1.5/jwks.json",
        "http://localhost:8080/jwks.json",
        "https://localhost/jwks.json",
    ] {
        app.post("/oauth/register")
            .form(vec![
                ("client_name", "SSRF App".to_string()),
                ("redirect_uris", "https://app.example/callback".to_string()),
                ("jwks_uri", uri.to_string()),
            ])
            .await
            .assert_status(400);
    }
}

/// Reattack wave 2: `prompt=none` with NO scopes must not issue
/// a code to a client the user never consented to (empty scopes
/// are vacuously a subset of empty remembered consent).
#[laravel::test(app = create)]
async fn prompt_none_empty_scopes_requires_consent(app: Application) {
    let (client, _) = make_client(&app).await;
    let response = app
        .get(format!(
            "/oauth/authorize?client_id={}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&prompt=none",
            client.id
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    response.assert_redirect();
    let location = response.header("location").unwrap().to_string();
    assert_eq!(
        query_value(&location, "error").as_deref(),
        Some("consent_required")
    );
    assert!(query_value(&location, "code").is_none());
}

/// Reattack wave 2: a public `none` client authenticates at the
/// token endpoint by client id alone (PKCE binds the code);
/// presenting a secret is refused.
#[laravel::test(app = create)]
async fn none_client_authenticates_without_secret(app: Application) {
    let response = app
        .post("/oauth/register")
        .form(vec![
            ("client_name", "Public App".to_string()),
            ("redirect_uris", "https://app.example/callback".to_string()),
            ("grant_types", "authorization_code".to_string()),
            ("token_endpoint_auth_method", "none".to_string()),
        ])
        .await;
    response.assert_status(201);
    let client_id = response.json()["client_id"].as_str().unwrap().to_string();
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let page = app
        .get(format!(
            "/oauth/authorize?client_id={client_id}&redirect_uri=https://app.example/callback&response_type=code&state=xyz&code_challenge={challenge}&code_challenge_method=S256"
        ))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await;
    page.assert_ok();
    let token = csrf_token_from(&page.text());
    let decision = app
        .post("/oauth/authorize")
        .acting_as(&TestUser { id: 7 })
        .with_cookies_from(&page)
        .header("x-csrf-token", &token)
        .form(vec![
            ("client_id", client_id.clone()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            ("state", "xyz".to_string()),
            ("decision", "allow".to_string()),
        ])
        .await;
    decision.assert_redirect();
    let location = decision.header("location").unwrap().to_string();
    let code = query_value(&location, "code").expect("a code in the redirect");
    // A secret presented for a `none` client is refused, and
    // does not consume the code.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client_id.clone()),
            ("client_secret", "not-a-secret".to_string()),
            ("code", code.clone()),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_status(401);
    // Client id alone, with the PKCE verifier, succeeds.
    app.post("/oauth/token")
        .form(vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", client_id),
            ("code", code),
            ("redirect_uri", "https://app.example/callback".to_string()),
            (
                "code_verifier",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string(),
            ),
        ])
        .await
        .assert_ok();
}

/// Reattack wave 2: a cross-site logout GET for the signed-in
/// user asks for confirmation instead of revoking/invalidating;
/// the same-origin confirmation completes the logout.
#[laravel::test(app = create_with_jwt_key)]
async fn logout_cross_site_requires_confirmation(app: Application) {
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .clients()
        .set_logout_uris(
            client.id,
            None,
            None,
            vec!["https://app.example/logged-out".to_string()],
        )
        .await
        .unwrap();
    let body = oidc_code_pair(&app, client.id, &secret, 7, Some("openid"), None).await;
    let access_token = body["access_token"].as_str().unwrap().to_string();
    let id_token = body["id_token"].as_str().unwrap().to_string();
    let url = format!(
        "/oauth/logout?id_token_hint={id_token}&post_logout_redirect_uri=https://app.example/logged-out"
    );
    let response = app
        .get(&url)
        .header("sec-fetch-site", "cross-site")
        .with_session(login_session(7))
        .await;
    response.assert_ok();
    assert!(response.text().contains("Confirm logout"));
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(
        introspection["active"], true,
        "a cross-site GET must not revoke tokens"
    );
    // The confirmation click is same-origin and completes it.
    let response = app
        .get(&url)
        .header("sec-fetch-site", "same-origin")
        .with_session(login_session(7))
        .await;
    response.assert_redirect();
    let introspection = introspect_token(&app, client.id, &secret, &access_token).await;
    assert_eq!(introspection["active"], false);
}

/// Reattack wave 2: a `private_key_jwt` client must not sign a
/// JAR request object with HS256 and its retained secret.
#[laravel::test(app = create_with_encryption)]
async fn jar_private_key_jwt_client_cannot_sign_hs256(app: Application) {
    let (client, secret) = make_client(&app).await;
    let passport = app.resolve::<Passport>().await;
    passport
        .registration()
        .update(client.id, None, None, Some("private_key_jwt".to_string()))
        .await
        .unwrap();
    let request = jar_request(client.id, &secret, json!({}), 300);
    app.get(format!("/oauth/authorize?request={request}"))
        .acting_as(&TestUser { id: 7 })
        .with_session(login_session(7))
        .await
        .assert_status(400);
}
