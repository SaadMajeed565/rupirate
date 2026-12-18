//! The `Sluggable` trait a model implements to get slugs.

use laravel::db::col;
use laravel::model::{Changes, Draft, Model};

use crate::options::{SlugDestination, SlugOptions};

/// A model that generates a unique slug when it is saved.
///
/// Implement `slug_options` with the model's rules, then call the
/// options from the model's `Hooks`. The framework runs `Hooks` on
/// every single-model create and update, which is where slug
/// generation belongs:
///
/// ```ignore
/// #[model(hooks)]
/// pub struct Post {
///     pub id: i64,
///     pub title: String,
///     pub slug: String,
/// }
///
/// impl Sluggable for Post {
///     type Destination = Column<Post, String>;
///
///     fn slug_options() -> SlugOptions<Self, Self::Destination> {
///         SlugOptions::create(Post::slug)
///             .generate_slugs_from(Post::title)
///     }
/// }
///
/// impl Hooks for Post {
///     async fn creating(post: &mut Draft<Self>) -> laravel::Result<()> {
///         Post::slug_creating(post).await
///     }
///
///     async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
///         self.slug_updating(changes).await
///     }
/// }
/// ```
///
/// Writes through a query (`Post::query().filter(..).update(..)`,
/// `insert`, `upsert`) run no hooks in Laravel Rust, so they generate
/// no slugs either. Generate those slugs yourself with the
/// [`Slugs`](crate::Slugs) service.
pub trait Sluggable: Model {
    /// The destination column type: `Column<Self, String>` or
    /// `Column<Self, Option<String>>`.
    type Destination: SlugDestination<Self>;

    /// The model's slug rules.
    fn slug_options() -> SlugOptions<Self, Self::Destination>;

    /// Generate the slug for a create. Call from `Hooks::creating`.
    ///
    /// # Errors
    ///
    /// Fails when slug generation fails; the error stops the insert.
    fn slug_creating(
        draft: &mut Draft<Self>,
    ) -> impl std::future::Future<Output = laravel::Result<()>> + Send + '_ {
        async move { Self::slug_options().creating(draft).await }
    }

    /// Maintain the slug for an update. Call from `Hooks::updating`.
    ///
    /// # Errors
    ///
    /// Fails when slug generation fails; the error stops the update.
    fn slug_updating<'a>(
        &'a mut self,
        changes: &'a Changes<Self>,
    ) -> impl std::future::Future<Output = laravel::Result<()>> + Send + 'a {
        async move { Self::slug_options().updating(self, changes).await }
    }

    /// Force a fresh slug from the source onto this model, bypassing
    /// the create/update switches and `prevent_overwrite`. The model
    /// is not saved; persist it with the normal update API. Returns
    /// the slug that was set.
    ///
    /// # Errors
    ///
    /// Fails when slug generation fails.
    fn generate_slug(
        &mut self,
    ) -> impl std::future::Future<Output = laravel::Result<String>> + Send + '_ {
        async move { Self::slug_options().generate_slug(self).await }
    }

    /// The slug currently on the model, if it has one.
    fn current_slug(&self) -> Option<&str> {
        Self::slug_options().destination().get(self)
    }

    /// Find a model by its slug, or `None`. Route model binding
    /// already does this for routes (`{post:slug}`); use this
    /// everywhere else.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    fn find_by_slug(
        slug: &str,
    ) -> impl std::future::Future<Output = laravel::Result<Option<Self>>> + Send {
        let column = Self::slug_options().destination_column();
        let slug = slug.to_owned();
        async move {
            // `__query` is the framework's generic model query, the
            // same one `Post::query()` wraps. A generic package
            // cannot name the inherent method, so it uses this.
            laravel::model::__query::<Self>()
                .filter(col(column).eq(slug))
                .first()
                .await
        }
    }

    /// Find a model by its slug, failing with a 404-style error when
    /// there is none.
    ///
    /// # Errors
    ///
    /// Fails when no model has the slug, or when the query fails.
    fn find_by_slug_or_fail(
        slug: &str,
    ) -> impl std::future::Future<Output = laravel::Result<Self>> + Send {
        let column = Self::slug_options().destination_column();
        let slug = slug.to_owned();
        async move {
            laravel::model::__query::<Self>()
                .filter(col(column).eq(slug))
                .first_or_fail()
                .await
        }
    }
}
