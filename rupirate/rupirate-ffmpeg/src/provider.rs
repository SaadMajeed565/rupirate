use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::config::FfmpegConfig;
use crate::ffmpeg::Ffmpeg;

/// Entry point for the FFmpeg package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::ffmpeg::FfmpegServiceProvider);
/// })
/// ```
///
/// The provider discovers the [`FfmpegConfig`] section and registers
/// a ready [`Ffmpeg`] service for handlers and queue jobs to
/// resolve. Invalid settings fail the boot with the setting named.
/// With `FFMPEG_REQUIRE_BINARY=true`, a missing `ffmpeg` or
/// `ffprobe` binary also fails the boot.
pub struct FfmpegServiceProvider;

impl ServiceProvider for FfmpegServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<FfmpegConfig>().clone();
        let settings = config
            .settings()
            .unwrap_or_else(|error| panic!("invalid ffmpeg configuration: {error}"));
        let ffmpeg = Ffmpeg::from_settings(settings)
            .unwrap_or_else(|error| panic!("invalid ffmpeg configuration: {error}"));
        app.instance_as::<Ffmpeg>(Arc::new(ffmpeg));
        app.instance_as::<FfmpegConfig>(Arc::new(config));
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let config = app.config();
        if let Some(section) = config.get::<FfmpegConfig>() {
            if section.require_binary {
                let settings = section
                    .settings()
                    .map_err(|error| error.into_laravel_error())?;
                let ffmpeg = Ffmpeg::from_settings(settings).map_err(|e| e.into_laravel_error())?;
                ffmpeg.version().map_err(|e| e.into_laravel_error())?;
                ffmpeg.probe_version().map_err(|e| e.into_laravel_error())?;
            }
        }
        Ok(())
    }
}
