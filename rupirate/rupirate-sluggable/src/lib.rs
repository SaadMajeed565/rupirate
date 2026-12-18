//! Sluggable — unique URL slugs generated from model fields on save.
//!
//! A model implements [`Sluggable`] with its [`SlugOptions`] (source
//! columns, destination column, separator, reserved words, scope)
//! and calls the options from its `Hooks`, so every create gets a
//! unique slug (`hello-world`, `hello-world-2`, ...) and updates
//! keep the URL stable unless regeneration is switched on. The
//! [`Slugs`] service slugifies and uniquifies outside a model save.
//! In the shape of Spatie's `laravel-sluggable`, rebuilt on Laravel
//! Rust's model hooks and `Str::slug`.

pub mod config;
pub mod options;
pub mod provider;
pub mod reserved;
pub mod scope;
pub mod sluggable;
pub mod slugifier;
pub mod slugs;

pub use config::SluggableConfig;
pub use options::{SlugDestination, SlugOptions, SlugSource, SourceFields};
pub use provider::SluggableServiceProvider;
pub use reserved::ReservedWords;
pub use scope::{ScopeColumnValue, ScopeValue, SlugScope};
pub use sluggable::Sluggable;
pub use slugifier::{Slugifier, DEFAULT_MAX_LENGTH};
pub use slugs::{Slugs, MAX_UNIQUE_ATTEMPTS};
