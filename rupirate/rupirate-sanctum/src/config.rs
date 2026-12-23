use laravel::config::Section;

/// Configuration for the sanctum package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Debug, Section)]
pub struct SanctumConfig {
    /// How long new tokens live, in minutes. `0` means tokens never
    /// expire unless an explicit expiry is passed to `create_token`.
    #[env("SANCTUM_EXPIRATION", default = 0)]
    pub expiration_minutes: u64,

    /// Whether a successful authentication refreshes the token's
    /// `last_used_at`. On by default (upstream Laravel behaviour),
    /// but every authentication then performs a database write —
    /// turn it off on read-heavy APIs or on SQLite, where concurrent
    /// requests serialize on the token row's write lock.
    #[env("SANCTUM_REFRESH_LAST_USED_AT", default = true)]
    pub refresh_last_used_at: bool,

    /// First-party origins that may use cookie (SPA) authentication,
    /// as a comma-separated list of `host` or `host:port` values.
    /// A request counts as first-party when the host of its
    /// `Origin` header, else its `Referer` header, matches one of
    /// these (`*` is a wildcard, so `*.example.com` covers every
    /// subdomain). Only the host is matched, never the path. The default is upstream Laravel's list
    /// (localhost and loopback, for local development). Add the
    /// production domain here, e.g.
    /// `SANCTUM_STATEFUL_DOMAINS=localhost,localhost:3000,app.example`.
    /// An empty list disables SPA mode entirely: the guard then only
    /// accepts bearer tokens, never a session.
    #[env("SANCTUM_STATEFUL_DOMAINS", separator = ",", default = vec![
        "localhost".to_owned(),
        "localhost:3000".to_owned(),
        "127.0.0.1".to_owned(),
        "127.0.0.1:8000".to_owned(),
        "::1".to_owned(),
    ])]
    pub stateful_domains: Vec<String>,

    /// A prefix added to every new token secret, before the random
    /// part (upstream Laravel's `token_prefix`). Empty by default.
    /// The prefix is part of the secret that gets hashed, so it is
    /// not a secret itself — it is a label, useful when one
    /// application issues tokens for several services and an
    /// operator wants to tell them apart at a glance. Changing it
    /// does not invalidate tokens already issued.
    #[env("SANCTUM_TOKEN_PREFIX", default = "")]
    pub token_prefix: String,

    /// Whether the provider registers the `GET /{prefix}/csrf-cookie`
    /// endpoint. Turn it off (`false`) when the application registers
    /// the route itself, or when the API has no SPA at all.
    #[env("SANCTUM_ROUTES", default = true)]
    pub routes: bool,

    /// The URL prefix for the csrf-cookie endpoint
    /// (`/{prefix}/csrf-cookie`). Upstream Laravel uses `sanctum`.
    #[env("SANCTUM_PREFIX", default = "sanctum")]
    pub prefix: String,

    /// The application's own URL, from `APP_URL` (empty when the
    /// application does not set one). Used by
    /// [`crate::Sanctum::current_application_url_with_port`], and
    /// available for the `__SANCTUM_CURRENT_REQUEST_HOST__`
    /// placeholder in stateful domains. The app URL is NOT added to
    /// the stateful list automatically — add the production domain
    /// to `SANCTUM_STATEFUL_DOMAINS` explicitly.
    #[env("APP_URL", default = "")]
    pub app_url: String,
}
