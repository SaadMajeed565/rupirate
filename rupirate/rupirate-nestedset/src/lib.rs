//! Nested set - tree storage on model columns.
//!
//! A model implements [`NestedSet`] with its [`NestedSetOptions`]
//! (parent, left, right, and depth columns, an optional
//! [`TreeScope`], a maximum depth) and calls `tree_creating` from
//! its `Hooks`, so new rows land as roots at the end of their tree.
//! `append_to`, `prepend_to`, `insert_before`, `insert_after`,
//! `make_root`, and the sibling moves then place nodes anywhere in
//! the tree. Every structural write runs in one transaction: it
//! reads the whole scope, validates the move against the tree as it
//! is (a node can never move into its own subtree, and a target in
//! another scope is refused), and rewrites the left, right, and
//! depth values densely, so gaps and duplicates never accumulate
//! and two racing moves cannot corrupt the tree.
//! [`TreeIntegrity`] verifies a tree and repairs it from the parent
//! column when values were written behind the package's back.
//!
//! Ancestors, descendants, children, and siblings are range queries
//! over the left and right values, the point of the nested-set
//! model: one indexed query instead of a recursive walk. In the
//! shape of kalnoy's `laravel-nestedset`, rebuilt on Laravel Rust's
//! model hooks, query builder, and transactions.

pub mod config;
pub(crate) mod engine;
pub mod error;
pub mod integrity;
pub mod nested_set;
pub mod options;
pub mod provider;
pub mod scope;
pub mod tree;

pub use config::NestedSetConfig;
pub use error::{NestedSetError, NestedSetResult};
pub use integrity::{TreeIntegrity, TreeIssue, TreeProblem, TreeReport};
pub use nested_set::NestedSet;
pub use options::NestedSetOptions;
pub use provider::NestedSetServiceProvider;
pub use scope::{ScopeColumnValue, ScopeValue, TreeScope};
pub use tree::{Tree, MAX_TREE_NODES};
