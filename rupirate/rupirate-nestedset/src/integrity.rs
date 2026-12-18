//! Verifying a tree and repairing its stored values.

use std::collections::HashSet;
use std::fmt;

use laravel::db::Condition;
use laravel::model::Model;

use crate::engine;
use crate::error::{NestedSetError, NestedSetResult};
use crate::options::NestedSetOptions;

/// One thing wrong with a tree's stored values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeProblem {
    /// The parent column cannot describe a tree: a parent outside
    /// the scope, a node that is its own parent, or a parent
    /// cycle. This is the one problem `fix_tree` cannot repair,
    /// because it cannot invent the missing parent.
    BrokenStructure(String),
    /// The left value is not the dense value the structure
    /// assigns.
    WrongLeft {
        /// The stored left value.
        stored: i64,
        /// The value the structure assigns.
        expected: i64,
    },
    /// The right value is not the dense value the structure
    /// assigns.
    WrongRight {
        /// The stored right value.
        stored: i64,
        /// The value the structure assigns.
        expected: i64,
    },
    /// The depth is not the node's nesting level.
    WrongDepth {
        /// The stored depth.
        stored: i64,
        /// The nesting level the structure assigns.
        expected: i64,
    },
    /// The node sits deeper than the options allow. Existing
    /// nodes are reported, not moved; moves that would deepen a
    /// subtree past the limit are refused.
    DepthExceeded {
        /// The node's nesting level.
        depth: i64,
        /// The maximum depth the options allow.
        max: i64,
    },
}

impl fmt::Display for TreeProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BrokenStructure(message) => write!(formatter, "{message}"),
            Self::WrongLeft { stored, expected } => {
                write!(formatter, "left value is {stored}, expected {expected}")
            }
            Self::WrongRight { stored, expected } => {
                write!(formatter, "right value is {stored}, expected {expected}")
            }
            Self::WrongDepth { stored, expected } => {
                write!(formatter, "depth is {stored}, expected {expected}")
            }
            Self::DepthExceeded { depth, max } => {
                write!(formatter, "depth {depth} is past the maximum of {max}")
            }
        }
    }
}

/// One problem, on one node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeIssue {
    /// The node's key, as text. Empty when the problem is about
    /// the tree as a whole, such as a parent cycle.
    pub key: String,
    /// What is wrong.
    pub problem: TreeProblem,
}

impl fmt::Display for TreeIssue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.key.is_empty() {
            write!(formatter, "{}", self.problem)
        } else {
            write!(formatter, "node `{}`: {}", self.key, self.problem)
        }
    }
}

/// What a verification found, and what a repair rewrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeReport {
    /// How many nodes the scoped tree holds.
    pub nodes: usize,
    /// Every problem found, in left order. Empty means the tree
    /// is dense and consistent.
    pub issues: Vec<TreeIssue>,
    /// How many rows `fix_tree` rewrote. Always `0` from a
    /// verification.
    pub rewritten: usize,
}

impl TreeReport {
    /// Whether the tree is dense and consistent.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.issues.is_empty()
    }
}

/// Integrity check and repair for one scoped tree.
///
/// The parent column is the source of truth for structure, and
/// sibling order comes from the stored left values, so repair is
/// deterministic: `fix_tree` renumbers the tree densely from the
/// parents, preserving the visible order, and reports what was
/// wrong. It refuses, writing nothing, when the parent column
/// itself is broken (a missing parent or a cycle), because no
/// renumbering can invent the missing parent. Fix the parent
/// column by hand, then run `fix_tree` again.
///
/// Most code calls `verify_tree` and `fix_tree` on a model in the
/// tree; these functions are the same operations with the options
/// and scope conditions spelled out, for code that builds options
/// at runtime.
pub struct TreeIntegrity;

impl TreeIntegrity {
    /// Check the tree `conditions` scope, without writing.
    ///
    /// # Errors
    ///
    /// Fails when the options are invalid, the tree is larger
    /// than [`MAX_TREE_NODES`](crate::MAX_TREE_NODES), or the
    /// query fails. A corrupt tree is a report, not an error.
    pub async fn check<M: Model>(
        options: &NestedSetOptions<M>,
        conditions: &[Condition],
    ) -> NestedSetResult<TreeReport> {
        options.validate()?;
        let models = engine::fetch_scope::<M>(options, conditions, false).await?;
        let rows = engine::rows_of(options, &models);
        Ok(analyze(options, &rows))
    }

    /// Repair the tree `conditions` scope: renumber it densely
    /// from the parent column and report what was wrong and how
    /// many rows were rewritten.
    ///
    /// # Errors
    ///
    /// Fails with [`CorruptTree`](NestedSetError::CorruptTree),
    /// writing nothing, when the parent column is broken. Also
    /// fails when the options are invalid, the tree is too large,
    /// or the query fails.
    pub async fn fix<M: Model>(
        options: NestedSetOptions<M>,
        conditions: Vec<Condition>,
    ) -> NestedSetResult<TreeReport> {
        options.validate()?;
        engine::transact::<M, _, _, _>(move || {
            let options = options.clone();
            let conditions = conditions.clone();
            async move {
                let models = engine::fetch_scope::<M>(&options, &conditions, true).await?;
                let rows = engine::rows_of(&options, &models);
                let mut report = analyze(&options, &rows);
                let structure = engine::build_structure(&rows)
                    .map_err(|problems| NestedSetError::CorruptTree { problems })?;
                let assignments = engine::assign(&structure);
                report.rewritten =
                    engine::rewrite::<M>(&options, &conditions, &rows, &assignments).await?;
                Ok(report)
            }
        })
        .await
    }
}

/// Compare every stored value against the dense values the parent
/// structure assigns. A gap, a duplicate, a swapped pair, a stale
/// depth, and a value written by hand all show up here, because
/// the expected values are recomputed from the parents alone.
fn analyze<M: Model>(
    options: &NestedSetOptions<M>,
    rows: &[engine::NodeRow<M::Key>],
) -> TreeReport {
    let mut report = TreeReport {
        nodes: rows.len(),
        issues: Vec::new(),
        rewritten: 0,
    };
    let structure = match engine::build_structure(rows) {
        Ok(structure) => structure,
        Err(problems) => {
            // Broken parents: report the structure problems, and
            // still flag values that cannot be right on their own.
            let mut seen: HashSet<i64> = HashSet::new();
            for row in rows {
                let span = row.rgt.checked_sub(row.lft);
                if row.lft < 1 || span.is_none_or(|span| span <= 0 || span % 2 == 0) {
                    report.issues.push(TreeIssue {
                        key: row.key.to_string(),
                        problem: TreeProblem::BrokenStructure(format!(
                            "left {} and right {} cannot bound a subtree",
                            row.lft, row.rgt
                        )),
                    });
                }
                for value in [row.lft, row.rgt] {
                    if !seen.insert(value) {
                        report.issues.push(TreeIssue {
                            key: row.key.to_string(),
                            problem: TreeProblem::BrokenStructure(format!(
                                "value {value} is held by more than one node"
                            )),
                        });
                    }
                }
            }
            for problem in problems {
                report.issues.push(TreeIssue {
                    key: String::new(),
                    problem: TreeProblem::BrokenStructure(problem),
                });
            }
            return report;
        }
    };
    let assignments = engine::assign(&structure);
    for row in rows {
        let Some(expected) = assignments.get(&row.key) else {
            continue;
        };
        if row.lft != expected.lft {
            report.issues.push(TreeIssue {
                key: row.key.to_string(),
                problem: TreeProblem::WrongLeft {
                    stored: row.lft,
                    expected: expected.lft,
                },
            });
        }
        if row.rgt != expected.rgt {
            report.issues.push(TreeIssue {
                key: row.key.to_string(),
                problem: TreeProblem::WrongRight {
                    stored: row.rgt,
                    expected: expected.rgt,
                },
            });
        }
        if row.depth != expected.depth {
            report.issues.push(TreeIssue {
                key: row.key.to_string(),
                problem: TreeProblem::WrongDepth {
                    stored: row.depth,
                    expected: expected.depth,
                },
            });
        }
        if expected.depth > options.maximum_depth() {
            report.issues.push(TreeIssue {
                key: row.key.to_string(),
                problem: TreeProblem::DepthExceeded {
                    depth: expected.depth,
                    max: options.maximum_depth(),
                },
            });
        }
    }
    report
}
