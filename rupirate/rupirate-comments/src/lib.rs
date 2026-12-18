//! Comments - polymorphic comments on any model.
//!
//! A [`Subject`] names what is commented on (a morph type and id)
//! and an [`Author`] names who wrote it, both built from
//! server-side data, never from request input. [`Comments`] posts,
//! replies, lists, threads, edits, and soft-deletes;
//! [`Moderation`] runs the pending queue and the status state
//! machine (`pending`, `approved`, `rejected`, `spam`);
//! [`Reactions`] toggles `like`-style reactions. A [`SpamGate`]
//! hook judges every new comment before it stores, and a
//! [`CommentPolicy`] decides who may edit or delete.
//!
//! Bodies are stored raw and escaped on render
//! ([`Comment::body_html`]): escaping at write time would corrupt
//! every non-HTML use and double-escape in HTML. In the shape of
//! Spatie's `laravel-comments`, rebuilt headless on Laravel Rust's
//! database primitives. There is no Livewire-style component and
//! no bundled route: the application owns its endpoints and its
//! authorization.

pub mod comment;
pub mod comments;
pub mod config;
pub mod error;
pub mod moderation;
pub mod policy;
pub mod provider;
pub mod reactions;
pub mod rendering;
mod store;

pub use comment::{Author, Comment, CommentNode, CommentStatus, Subject, MAX_NAME_CHARS};
pub use comments::{Comments, MAX_THREAD_ROWS};
pub use config::CommentsConfig;
pub use error::{CommentsError, CommentsResult};
pub use moderation::Moderation;
pub use policy::{AllowAllGate, CommentPolicy, GateVerdict, NewComment, OwnerOnlyPolicy, SpamGate};
pub use provider::CommentsServiceProvider;
pub use reactions::{
    ReactionOutcome, ReactionSummary, Reactions, MAX_REACTIONS_PER_AUTHOR, MAX_REACTION_CHARS,
};
pub use rendering::escape_html;
