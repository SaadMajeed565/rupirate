//! The `Tree` defaults service.

use laravel::model::{Column, Model};

use crate::config::NestedSetConfig;
use crate::options::NestedSetOptions;

/// The most nodes one scoped tree may hold for a structural write
/// or an integrity check. A move reads and rewrites its whole
/// tree, so one request must not start an unbounded transaction;
/// scope the tree (one per tenant or menu) instead of growing one
/// tree past this. Range queries (ancestors, descendants) are not
/// capped: they read only the rows they return.
pub const MAX_TREE_NODES: usize = 10_000;

/// Tree defaults as a service, for code that builds
/// [`NestedSetOptions`] at runtime instead of declaring them on a
/// model: an admin screen managing several trees the same way, an
/// import placing rows as it creates them.
///
/// The provider registers one `Tree` built from
/// [`NestedSetConfig`]; inject it where you need it. Models do not
/// use this service: their options carry their own settings, so
/// two models can nest to different depths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tree {
    max_depth: i64,
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            max_depth: crate::options::DEFAULT_MAX_DEPTH,
        }
    }
}

impl Tree {
    /// A service with the given defaults.
    #[must_use]
    pub fn new(max_depth: i64) -> Self {
        Self { max_depth }
    }

    /// A service built from the package configuration.
    #[must_use]
    pub fn from_config(config: &NestedSetConfig) -> Self {
        Self::new(config.max_depth)
    }

    /// The deepest level a node may sit at in options this service
    /// builds. Roots are depth `0`.
    #[must_use]
    pub fn max_depth(&self) -> i64 {
        self.max_depth
    }

    /// Options for nesting model `M` over the given columns,
    /// carrying this service's defaults. Chain `.within(..)` on
    /// the result to scope the tree.
    #[must_use]
    pub fn options<M: Model>(
        &self,
        parent_column: Column<M, Option<M::Key>>,
        left_column: Column<M, i64>,
        right_column: Column<M, i64>,
        depth_column: Column<M, i64>,
    ) -> NestedSetOptions<M> {
        NestedSetOptions::create(parent_column, left_column, right_column, depth_column)
            .max_depth(self.max_depth)
    }
}
