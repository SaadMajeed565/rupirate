//! OAuth drivers: one per provider, each behind its own Cargo
//! feature. The framework already ships Google, GitHub, and
//! Microsoft; this package adds Facebook, Discord, GitLab, LinkedIn,
//! Spotify, Twitch, and Bitbucket. A driver knows only its provider:
//! where to send the user, where the framework exchanges the code,
//! which scopes to ask for, and how to map the provider's profile.
//! State, PKCE, the session, and the token exchange belong to the
//! framework.

#[cfg(feature = "bitbucket")]
pub mod bitbucket;
#[cfg(feature = "discord")]
pub mod discord;
#[cfg(feature = "facebook")]
pub mod facebook;
#[cfg(feature = "gitlab")]
pub mod gitlab;
#[cfg(feature = "linkedin")]
pub mod linkedin;
#[cfg(feature = "spotify")]
pub mod spotify;
#[cfg(feature = "twitch")]
pub mod twitch;

#[cfg(feature = "bitbucket")]
pub use bitbucket::BitbucketDriver;
#[cfg(feature = "discord")]
pub use discord::DiscordDriver;
#[cfg(feature = "facebook")]
#[allow(deprecated)]
pub use facebook::{Facebook, FacebookDriver};
#[cfg(feature = "gitlab")]
pub use gitlab::GitLabDriver;
#[cfg(feature = "linkedin")]
pub use linkedin::LinkedInDriver;
#[cfg(feature = "spotify")]
pub use spotify::SpotifyDriver;
#[cfg(feature = "twitch")]
pub use twitch::TwitchDriver;
