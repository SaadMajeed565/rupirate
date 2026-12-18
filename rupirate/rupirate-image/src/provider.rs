use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::{ImageConfig, ImageManager};

/// Entry point for the image package in a Laravel Rust app. Only
/// available with the `laravel` feature; a plain install is
/// framework-free and uses [`crate::Image`] / [`crate::ImageManager`]
/// directly.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate_image::ImageServiceProvider);
/// })
/// ```
pub struct ImageServiceProvider;

impl ServiceProvider for ImageServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(|app| async move {
            Ok(ImageManager::new(
                app.config().section::<ImageConfig>().clone(),
            ))
        });
    }
}
