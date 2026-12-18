//! A registry of named feeds, served at `GET /feed/{name}`.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::RwLock;

use crate::feed::{Feed, Feedable};

/// A feed builder: a function that builds the feed on each request.
/// The builder runs once per request, so a feed can query the database
/// or any other source each time it is served.
pub type FeedBuilder =
    Box<dyn Fn() -> Pin<Box<dyn Future<Output = laravel::Result<Feed>> + Send>> + Send + Sync>;

/// Named feeds. Register builders, then the provider's `GET /feed/{name}`
/// route renders them (RSS by default, `?format=atom` or `?format=json`).
/// A builder that fails keeps its error status; a rendering failure
/// becomes a 500.
#[derive(Default)]
pub struct FeedRegistry {
    builders: RwLock<HashMap<String, FeedBuilder>>,
}

impl FeedRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a feed built synchronously on each request.
    /// Registering a name twice replaces the earlier builder.
    pub fn register(
        &self,
        name: impl Into<String>,
        builder: impl Fn() -> Feed + Send + Sync + 'static,
    ) {
        let builder = std::sync::Arc::new(builder);
        self.register_fallible(name, move || {
            let builder = std::sync::Arc::clone(&builder);
            async move { Ok(builder()) }
        });
    }

    /// Register a feed built asynchronously on each request.
    pub fn register_async<Fut>(
        &self,
        name: impl Into<String>,
        builder: impl Fn() -> Fut + Send + Sync + 'static,
    ) where
        Fut: Future<Output = Feed> + Send + 'static,
    {
        let builder = std::sync::Arc::new(builder);
        self.register_fallible(name, move || {
            let builder = std::sync::Arc::clone(&builder);
            async move { Ok(builder().await) }
        });
    }

    /// Register a feed built asynchronously on each request, where the
    /// builder can fail. The error keeps its framework status.
    pub fn register_fallible<Fut>(
        &self,
        name: impl Into<String>,
        builder: impl Fn() -> Fut + Send + Sync + 'static,
    ) where
        Fut: Future<Output = laravel::Result<Feed>> + Send + 'static,
    {
        let name = name.into();
        // The route is /feed/{name}, one path segment: a name with a
        // slash (or an empty name) could never be reached, so fail at
        // registration (boot) instead of silently serving 404s.
        assert!(
            !name.is_empty()
                && name != "."
                && name != ".."
                && !name.contains('/')
                && !name.contains('\\')
                && !name.contains('?')
                && !name.contains('#')
                && !name.chars().any(|c| c.is_control() || c.is_whitespace()),
            "feed name {name:?} must be one non-empty path segment"
        );
        // The registry calls the builder on every request, so it lives
        // in an Arc and each call clones the handle.
        let builder = std::sync::Arc::new(builder);
        self.builders
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                name,
                Box::new(move || {
                    let builder = std::sync::Arc::clone(&builder);
                    Box::pin(async move { builder().await })
                }),
            );
    }

    /// Register a feed from fixed metadata plus a loader that returns
    /// items (or models implementing [`Feedable`]) on each request.
    /// The loader runs once per request.
    pub fn register_items<T, F, Fut>(&self, name: impl Into<String>, feed: Feed, loader: F)
    where
        T: Feedable + Send + 'static,
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Vec<T>>> + Send + 'static,
    {
        let loader = std::sync::Arc::new(loader);
        self.register_fallible(name, move || {
            let feed = feed.clone();
            let loader = std::sync::Arc::clone(&loader);
            async move {
                let items = loader().await?;
                Ok(feed.items_from(items))
            }
        });
    }

    /// Build the named feed, or `None` when the name isn't registered.
    /// The inner `Result` is the builder's own outcome.
    pub async fn build(&self, name: &str) -> Option<laravel::Result<Feed>> {
        let future = self
            .builders
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .map(|b| b())?;
        Some(future.await)
    }

    /// Whether a feed is registered under this name.
    pub fn has(&self, name: &str) -> bool {
        self.builders
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(name)
    }

    /// Remove a registered feed. Returns whether one was registered.
    pub fn unregister(&self, name: &str) -> bool {
        self.builders
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name)
            .is_some()
    }

    /// Registered feed names, sorted.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .builders
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    }
}
