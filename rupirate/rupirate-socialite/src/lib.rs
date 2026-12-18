//! Socialite, OAuth login for Laravel Rust, in the Socialite style.
//!
//! The laravel/socialite idea, in Rust: send users to a provider to log
//! in, and get their verified profile back. Built on the framework's own
//! social login (`laravel::auth::social`), which already ships Google,
//! GitHub, and Microsoft drivers, this package adds the Socialite-style
//! API, ready-made routes, and one driver per extra provider, each
//! behind its own Cargo feature: Facebook, Discord, GitLab, LinkedIn,
//! Spotify, Twitch, and Bitbucket. The framework owns the login itself
//! (state, PKCE, session check, code exchange); a driver here only says
//! where to send the user, where the code is exchanged, which scopes to
//! ask for, and how the provider's profile maps to the framework
//! profile. It is not affiliated with Laravel or SocialiteProviders.
//!
//! The default features are `routes` and `facebook`, the plain-install
//! behaviour. Every other provider is opt-in: name the providers you
//! offer. A driver-only install turns the defaults off
//! (`default-features = false, features = ["discord"]`) and compiles no
//! routes. Facebook's Graph API version is configurable through
//! `FACEBOOK_GRAPH_VERSION` and defaults to `v27.0`; a self-hosted
//! GitLab is configured through `GITLAB_URL`.
//!
//! ```no_run
//! # use laravel::Application;
//! // src/app.rs
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate_socialite::SocialiteServiceProvider);
//! });
//! ```
//!
//! Set a provider's credentials in the environment, e.g.
//! `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `GOOGLE_REDIRECT_URI`,
//! then send users to `/auth/google`. The callback at
//! `/auth/google/callback` returns the profile as JSON by default.
//! For a real app, turn the package routes off (`SOCIALITE_ROUTES=false`)
//! and write your own callback that finds or creates the user:
//!
//! ```no_run
//! use laravel::auth::social::Provider;
//! use laravel::http::Redirect;
//! use laravel::routing::Params;
//! use rupirate_socialite::Socialite;
//!
//! pub async fn callback(
//!     Params(provider): Params<Provider>,
//!     socialite: laravel::container::Inject<Socialite>,
//! ) -> laravel::Result<Redirect> {
//!     let profile = socialite.user(provider).await?;
//!     // Find or create the user by `profile.provider` + `profile.id`,
//!     // then log them in.
//!     Ok(Redirect::to("/dashboard"))
//! }
//! ```
//!
//! An email is marked verified only when the provider states it
//! verified the address, because `User::verified_email` links existing
//! accounts by that address. Facebook and Spotify do not state it, so
//! their emails arrive unverified. Access tokens are sent in the
//! `Authorization` header, never in a URL, and profile errors name the
//! provider and the HTTP status without echoing the response body.

pub mod config;
pub mod drivers;
#[cfg(feature = "routes")]
pub mod http;
pub mod provider;
pub mod socialite;

// Which helpers a build uses depends on the enabled driver features;
// with no driver enabled the whole module is unused.
#[cfg(any(
    feature = "facebook",
    feature = "discord",
    feature = "gitlab",
    feature = "linkedin",
    feature = "spotify",
    feature = "twitch",
    feature = "bitbucket"
))]
mod profile;

pub use config::SocialiteConfig;
pub use provider::SocialiteServiceProvider;
#[cfg(feature = "routes")]
pub use socialite::ProfileResponse;
pub use socialite::Socialite;

#[cfg(feature = "bitbucket")]
pub use drivers::bitbucket::BitbucketDriver;
#[cfg(feature = "discord")]
pub use drivers::discord::DiscordDriver;
#[cfg(feature = "facebook")]
pub use drivers::facebook::FacebookDriver;
#[cfg(feature = "gitlab")]
pub use drivers::gitlab::GitLabDriver;
#[cfg(feature = "linkedin")]
pub use drivers::linkedin::LinkedInDriver;
#[cfg(feature = "spotify")]
pub use drivers::spotify::SpotifyDriver;
#[cfg(feature = "twitch")]
pub use drivers::twitch::TwitchDriver;

/// The framework's social login types, re-exported for convenience.
pub use laravel::auth::social::{
    Driver, Error as SocialError, Provider, Token, User as SocialUser,
};
