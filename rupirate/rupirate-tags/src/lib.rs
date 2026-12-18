//! Tags - typed, ordered tags for any model.
//!
//! A [`Subject`] names what is tagged (a morph type and id, built
//! from server-side data, never from request input). [`Tags`]
//! attaches, detaches, syncs, and toggles tags by name;
//! [`TagTypes`] manages the type namespaces tags live in;
//! [`TaggedQuery`] finds subject ids by tag. A model can also
//! implement [`Taggable`] for the same operations without naming
//! its subject each time.
//!
//! A tag's identity is its slug within its type, so `Rust Lang`
//! and `rust-lang` are one tag in a type, while a `category`
//! named `rust` and a `skill` named `rust` are two. In the shape
//! of Spatie's `laravel-tags`, rebuilt on Laravel Rust's database
//! primitives. Tag names are plain text in this port; per-locale
//! tag names belong to a translatable field on your own model.

pub mod config;
pub mod error;
pub mod provider;
pub mod query;
mod store;
pub mod tag;
pub mod taggable;
pub mod tags;
pub mod types;

pub use config::TagsConfig;
pub use error::{TagsError, TagsResult};
pub use provider::TagsServiceProvider;
pub use query::{TaggedQuery, MAX_TAGGED_IDS};
pub use tag::{
    normalize_name, normalize_type, parse_tag_list, slugify, Subject, Tag, MAX_SUBJECT_TYPE_CHARS,
    MAX_TYPE_CHARS,
};
pub use taggable::Taggable;
pub use tags::Tags;
pub use types::{TagTypeSummary, TagTypes};
