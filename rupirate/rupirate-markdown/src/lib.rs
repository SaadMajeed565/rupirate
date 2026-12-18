//! Markdown — Markdown to safe HTML for Laravel Rust.
//!
//! The framework has no Markdown renderer; its view engine docs
//! show a stub the application must supply. This package supplies
//! it, in the shape of `spatie/laravel-markdown`: register
//! [`MarkdownServiceProvider`], then inject [`Markdown`] in a
//! handler, use the `markdown` MiniJinja filter, or drop an
//! `about.md` in your views directory.
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(rupirate::markdown::MarkdownServiceProvider);
//! })
//! ```
//!
//! The pieces, one concept per type:
//!
//! - [`MarkdownServiceProvider`] — wires the package into an
//!   application: renderer service, `.md` view engine, template
//!   filter.
//! - [`Markdown`] — the renderer; [`Document`] and [`Heading`] are
//!   what it returns.
//! - [`MarkdownOptions`] — every extension toggle, GitHub-flavored
//!   by default; [`Sanitizer`] is the raw-HTML policy.
//! - [`FrontMatter`] — the parsed `---` block of a document.
//! - [`MarkdownConfig`] — the `MARKDOWN_*` environment section.
//! - [`MarkdownEngine`] — the `.md` view engine.
//! - [`MarkdownError`] — size-cap and front-matter failures.
//!
//! Safe by default for untrusted input: raw HTML is escaped, link
//! and image URLs are restricted to safe schemes (including
//! entity- and whitespace-obfuscated spellings), and the generated
//! HTML passes through an allowlist sanitizer as defense in depth.
//! Trusted authors can keep allowlisted raw HTML, and fully trusted
//! documents can opt out entirely, explicitly.

pub mod config;
pub mod engine;
pub mod error;
pub mod front_matter;
pub mod markdown;
pub mod options;
pub mod provider;

mod autolink;
mod render;
mod sanitizer;

pub use config::MarkdownConfig;
pub use engine::MarkdownEngine;
pub use error::MarkdownError;
pub use front_matter::FrontMatter;
pub use markdown::{Document, Heading, Markdown};
pub use options::{MarkdownOptions, Sanitizer};
pub use provider::MarkdownServiceProvider;
