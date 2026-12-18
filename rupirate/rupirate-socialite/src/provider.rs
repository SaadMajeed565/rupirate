use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
#[cfg(feature = "routes")]
use laravel::http::middleware::Throttle;

use crate::config::SocialiteConfig;
use crate::socialite::Socialite;

/// Entry point for the socialite package.
///
/// Install it in an application with:
///
/// ```no_run
/// # use laravel::Application;
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_socialite::SocialiteServiceProvider);
/// });
/// ```
///
/// Then set a provider's credentials (`{PROVIDER}_CLIENT_ID`,
/// `{PROVIDER}_CLIENT_SECRET`, `{PROVIDER}_REDIRECT_URI`) and send users
/// to `/auth/{provider}`. The provider:
///
/// - discovers the [`SocialiteConfig`] section from the environment
///   (`SOCIALITE_ROUTES`, `SOCIALITE_PREFIX`,
///   `FACEBOOK_GRAPH_VERSION`, `GITLAB_URL`),
/// - registers the [`Socialite`] service as a singleton,
/// - registers every enabled driver on top of the framework's Google,
///   GitHub, and Microsoft drivers: Facebook (Graph version from
///   `FACEBOOK_GRAPH_VERSION`, `v27.0` by default) and, per enabled
///   feature, Discord, GitLab (self-hosted address from `GITLAB_URL`),
///   LinkedIn, Spotify, Twitch, and Bitbucket,
/// - registers the redirect and callback routes when the `routes`
///   feature is compiled in and `SOCIALITE_ROUTES` is not turned off,
/// - and validates the section at boot, so a bad Graph version,
///   GitLab URL, or route prefix fails startup instead of the first
///   login. It also refuses to boot when the build enabled neither
///   the routes nor any driver, because it would register nothing
///   beyond the service, leaving every login route to answer `404`.
///
/// The login routes are throttled (60 requests a minute per client IP,
/// their own bucket): each visit creates a session entry, so a flood
/// would grow session storage. Over-limit requests get a 429.
pub struct SocialiteServiceProvider;

/// Why boot must refuse, when this build enabled neither the routes
/// nor any driver. With routes or any driver enabled the provider is
/// useful (the framework's Google, GitHub, and Microsoft always
/// exist), so the refusal is scoped to a build that can do nothing:
/// `default-features = false` with no driver named.
fn nothing_enabled_error() -> Option<String> {
    #[cfg(not(any(
        feature = "routes",
        feature = "facebook",
        feature = "discord",
        feature = "gitlab",
        feature = "linkedin",
        feature = "spotify",
        feature = "twitch",
        feature = "bitbucket"
    )))]
    {
        Some(
            "rupirate-socialite has no routes or provider feature enabled: \
             enable at least one of routes, facebook, discord, gitlab, \
             linkedin, spotify, twitch, bitbucket"
                .to_owned(),
        )
    }
    #[cfg(any(
        feature = "routes",
        feature = "facebook",
        feature = "discord",
        feature = "gitlab",
        feature = "linkedin",
        feature = "spotify",
        feature = "twitch",
        feature = "bitbucket"
    ))]
    {
        None
    }
}

impl ServiceProvider for SocialiteServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(Socialite::new(
                app.config().section::<SocialiteConfig>().clone(),
            ))
        });

        // Every enabled driver, under its provider name. A later
        // registration under the same name replaces an earlier one,
        // which is how an app overrides a driver with its own scopes.
        #[cfg(feature = "facebook")]
        app.social().extend(
            crate::FacebookDriver::NAME,
            crate::FacebookDriver::from_config,
        );
        #[cfg(feature = "discord")]
        app.social().extend(crate::DiscordDriver::NAME, |_config| {
            crate::DiscordDriver::new()
        });
        #[cfg(feature = "gitlab")]
        app.social()
            .extend(crate::GitLabDriver::NAME, crate::GitLabDriver::from_config);
        #[cfg(feature = "linkedin")]
        app.social().extend(crate::LinkedInDriver::NAME, |_config| {
            crate::LinkedInDriver::new()
        });
        #[cfg(feature = "spotify")]
        app.social().extend(crate::SpotifyDriver::NAME, |_config| {
            crate::SpotifyDriver::new()
        });
        #[cfg(feature = "twitch")]
        app.social().extend(crate::TwitchDriver::NAME, |_config| {
            crate::TwitchDriver::new()
        });
        #[cfg(feature = "bitbucket")]
        app.social()
            .extend(crate::BitbucketDriver::NAME, |_config| {
                crate::BitbucketDriver::new()
            });

        #[cfg(feature = "routes")]
        if app.config().section::<SocialiteConfig>().routes {
            let prefix = app
                .config()
                .section::<SocialiteConfig>()
                .normalized_prefix();
            app.routing().web(move |route| {
                route
                    .middleware(Throttle::per_minute(60).bucket("socialite-login"))
                    .group(|route| {
                        route.get(&format!("{prefix}/{{provider}}"), crate::http::redirect);
                        route.get(
                            &format!("{prefix}/{{provider}}/callback"),
                            crate::http::callback,
                        );
                    });
            });
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        if let Some(error) = nothing_enabled_error() {
            return Err(laravel::Error::msg(error));
        }
        if let Some(section) = app.config().get::<SocialiteConfig>() {
            // The Graph version is validated even when the package
            // routes are off: the Facebook driver is registered
            // either way, and a bad version interpolated into its
            // URLs must fail startup, not the first login.
            #[cfg(feature = "facebook")]
            section.facebook_version().map_err(laravel::Error::msg)?;
            // Likewise the GitLab URL: access tokens are sent to
            // that host, so a bad URL fails startup when the driver
            // is enabled.
            #[cfg(feature = "gitlab")]
            section.gitlab_base_url().map_err(laravel::Error::msg)?;
            // A bad prefix fails startup instead of registering
            // routes nobody can reach, or that swallow other
            // paths.
            #[cfg(feature = "routes")]
            if section.routes {
                if let Some(error) = section.prefix_error() {
                    return Err(laravel::Error::msg(error));
                }
            }
            let _ = section;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_refuses_only_when_nothing_is_enabled() {
        #[cfg(not(any(
            feature = "routes",
            feature = "facebook",
            feature = "discord",
            feature = "gitlab",
            feature = "linkedin",
            feature = "spotify",
            feature = "twitch",
            feature = "bitbucket"
        )))]
        {
            let error = nothing_enabled_error().expect("nothing enabled must refuse to boot");
            assert!(
                error.contains("no routes or provider feature enabled"),
                "{error}"
            );
            for feature in [
                "routes",
                "facebook",
                "discord",
                "gitlab",
                "linkedin",
                "spotify",
                "twitch",
                "bitbucket",
            ] {
                assert!(error.contains(feature), "{error} must name {feature}");
            }
        }
        #[cfg(any(
            feature = "routes",
            feature = "facebook",
            feature = "discord",
            feature = "gitlab",
            feature = "linkedin",
            feature = "spotify",
            feature = "twitch",
            feature = "bitbucket"
        ))]
        assert!(nothing_enabled_error().is_none());
    }
}
