//! Deprecated: use `rupirate-socialite` instead.
//!
//! The extra social-login drivers (Discord, GitLab, LinkedIn,
//! Spotify, Twitch, Bitbucket) merged into
//! [`rupirate-socialite`](https://crates.io/crates/rupirate-socialite)
//! 0.4.0 as per-driver features. This final 0.2.0 release is a
//! re-export shim: the same feature names forward to the survivor,
//! and the driver types are the survivor's own types. The old
//! `Providers` registry type did not survive the merge (the
//! survivor registers drivers through `SocialiteServiceProvider`);
//! `SocialiteProvidersConfig` and `SocialiteProvidersServiceProvider`
//! are deprecated aliases of the survivor's names.
//!
//! Migrate by changing the dependency; feature names are unchanged:
//!
//! ```toml
//! # Before
//! rupirate-socialite-providers = { version = "0.2", features = ["discord"] }
//!
//! # After (add `routes`/`facebook` only if you want them; they are
//! # the survivor's defaults, off in this shim)
//! rupirate-socialite = { version = "0.4", default-features = false, features = ["discord"] }
//! ```
//!
//! Through the facade: `socialite_discord` replaces
//! `socialite_providers_discord`, and likewise for every driver.

#[deprecated(
    since = "0.2.0",
    note = "rupirate-socialite-providers merged into rupirate-socialite 0.4.0; enable the driver feature there (e.g. features = [\"discord\"])"
)]
pub use rupirate_socialite::SocialiteConfig as SocialiteProvidersConfig;

#[deprecated(
    since = "0.2.0",
    note = "rupirate-socialite-providers merged into rupirate-socialite 0.4.0; register SocialiteServiceProvider instead"
)]
pub use rupirate_socialite::SocialiteServiceProvider as SocialiteProvidersServiceProvider;

#[cfg(feature = "bitbucket")]
#[deprecated(since = "0.2.0", note = "use rupirate_socialite::BitbucketDriver")]
pub use rupirate_socialite::BitbucketDriver;
#[cfg(feature = "discord")]
#[deprecated(since = "0.2.0", note = "use rupirate_socialite::DiscordDriver")]
pub use rupirate_socialite::DiscordDriver;
#[cfg(feature = "gitlab")]
#[deprecated(since = "0.2.0", note = "use rupirate_socialite::GitLabDriver")]
pub use rupirate_socialite::GitLabDriver;
#[cfg(feature = "linkedin")]
#[deprecated(since = "0.2.0", note = "use rupirate_socialite::LinkedInDriver")]
pub use rupirate_socialite::LinkedInDriver;
#[cfg(feature = "spotify")]
#[deprecated(since = "0.2.0", note = "use rupirate_socialite::SpotifyDriver")]
pub use rupirate_socialite::SpotifyDriver;
#[cfg(feature = "twitch")]
#[deprecated(since = "0.2.0", note = "use rupirate_socialite::TwitchDriver")]
pub use rupirate_socialite::TwitchDriver;
