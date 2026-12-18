//! `AllowedInclude`: one relation an endpoint lets clients load.

use std::sync::Arc;

use laravel::db::Builder;
use laravel::model::{IntoCount, IntoEager, Model, Relation};

use crate::error::{QueryBuilderError, QueryBuilderResult};

type ApplyInclude<M> = dyn Fn(Builder<M>, &[String]) -> Builder<M> + Send + Sync;
type ValidateInclude = dyn Fn(&str, &[String]) -> QueryBuilderResult<()> + Send + Sync;

/// One include an endpoint allows: the public name a client sends in
/// `include=name`, and the relation it loads.
///
/// ```ignore
/// AllowedInclude::relation("author", Post::author)
/// AllowedInclude::count("comments_count", Post::comments)
/// AllowedInclude::nested("author", Post::author, [
///     AllowedInclude::relation("posts", User::posts),
/// ])
/// ```
///
/// Nested paths are allow-listed level by level: `include=author.posts`
/// works only when `posts` is a declared child of `author`, and a
/// path deeper than the declared tree is refused. A client can
/// therefore never eager-load a relation the endpoint did not offer,
/// however deep it asks.
pub struct AllowedInclude<M: Model> {
    name: String,
    apply: Arc<ApplyInclude<M>>,
    validate: Arc<ValidateInclude>,
    child_names: Vec<String>,
    definition_error: Option<String>,
}

impl<M: Model> Clone for AllowedInclude<M> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            apply: Arc::clone(&self.apply),
            validate: Arc::clone(&self.validate),
            child_names: self.child_names.clone(),
            definition_error: self.definition_error.clone(),
        }
    }
}

impl<M: Model> AllowedInclude<M> {
    /// The public name a client sends for this include.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The nested include names allowed under this one.
    #[must_use]
    pub fn child_names(&self) -> &[String] {
        &self.child_names
    }

    fn leaf(
        name: impl Into<String>,
        apply: impl Fn(Builder<M>) -> Builder<M> + Send + Sync + 'static,
    ) -> Self {
        let name = name.into();
        let validate_name = name.clone();
        let definition_error = name_error(&name);
        Self {
            name,
            apply: Arc::new(move |query, _rest| apply(query)),
            validate: Arc::new(move |path, rest| {
                if rest.is_empty() {
                    Ok(())
                } else {
                    Err(QueryBuilderError::InvalidInclude {
                        include: path.to_string(),
                        allowed: vec![validate_name.clone()],
                    })
                }
            }),
            child_names: Vec::new(),
            definition_error,
        }
    }

    /// Load a relation into every returned model.
    pub fn relation<R: Relation<M> + IntoEager<M>>(name: impl Into<String>, relation: R) -> Self {
        Self::leaf(name, move |query| query.with(relation))
    }

    /// Load a relation and the declared nested includes under it.
    /// `include=author` loads the author; `include=author.posts`
    /// also loads each author's posts. Children may themselves be
    /// nested, to whatever depth you declare - and no deeper.
    pub fn nested<R: Relation<M> + IntoEager<M>>(
        name: impl Into<String>,
        relation: R,
        children: impl IntoIterator<Item = AllowedInclude<R::Related>>,
    ) -> Self {
        let name = name.into();
        let children: Vec<AllowedInclude<R::Related>> = children.into_iter().collect();
        let child_names: Vec<String> = children.iter().map(|child| child.name.clone()).collect();
        let definition_error = name_error(&name)
            .or_else(|| {
                let mut seen = std::collections::HashSet::new();
                child_names
                    .iter()
                    .find(|child| !seen.insert(*child))
                    .map(|child| {
                        format!("include `{child}` is allowed more than once under `{name}`")
                    })
            })
            .or_else(|| {
                children
                    .iter()
                    .find_map(|child| child.definition_error.clone())
            });

        let validate_children = children.clone();
        let validate = move |path: &str, rest: &[String]| -> QueryBuilderResult<()> {
            if rest.is_empty() {
                return Ok(());
            }
            match validate_children.iter().find(|child| child.name == rest[0]) {
                Some(child) => (child.validate)(path, &rest[1..]),
                None => Err(QueryBuilderError::InvalidInclude {
                    include: path.to_string(),
                    allowed: validate_children
                        .iter()
                        .map(|child| child.name.clone())
                        .collect(),
                }),
            }
        };

        let apply = move |query: Builder<M>, rest: &[String]| -> Builder<M> {
            if rest.is_empty() {
                return query.with(relation);
            }
            let child = children
                .iter()
                .find(|child| child.name == rest[0])
                .expect("include paths are validated before they are applied");
            let child_apply = Arc::clone(&child.apply);
            let rest: Vec<String> = rest[1..].to_vec();
            query.with(relation.query(move |related| child_apply(related, &rest)))
        };

        Self {
            name,
            apply: Arc::new(apply),
            validate: Arc::new(validate),
            child_names,
            definition_error,
        }
    }

    /// Count a relation without loading it: `include=comments_count`
    /// makes each model's `comments.count()` available. Upstream's
    /// `postsCount` include, with the name chosen by you.
    pub fn count<R: Relation<M> + IntoCount<M>>(name: impl Into<String>, relation: R) -> Self {
        Self::leaf(name, move |query| query.with_count(relation))
    }

    /// Check whether a relation has any rows, without loading them:
    /// `include=comments_exists` makes `comments.exists()`
    /// available.
    pub fn exists<R: Relation<M> + IntoCount<M>>(name: impl Into<String>, relation: R) -> Self {
        Self::leaf(name, move |query| query.with_exists(relation))
    }

    /// An include of your own: the closure receives the query and
    /// returns it with its eager loads added, for a relation loaded
    /// with clauses, such as only published comments. Upstream's
    /// callback include.
    pub fn callback(
        name: impl Into<String>,
        callback: impl Fn(Builder<M>) -> Builder<M> + Send + Sync + 'static,
    ) -> Self {
        Self::leaf(name, callback)
    }

    /// A definition problem found when this include was declared,
    /// such as a duplicated nested name, for the builder's
    /// validation to report.
    pub(crate) fn definition_error(&self) -> Option<&str> {
        self.definition_error.as_deref()
    }

    /// Validate one requested path's remaining segments against this
    /// include's declared tree. `path` is the full path, for the
    /// error message.
    pub(crate) fn validate_path(&self, path: &str, rest: &[String]) -> QueryBuilderResult<()> {
        (self.validate)(path, rest)
    }

    /// Apply a validated path.
    pub(crate) fn apply_path(&self, query: Builder<M>, rest: &[String]) -> Builder<M> {
        (self.apply)(query, rest)
    }
}

fn name_error(name: &str) -> Option<String> {
    if name.contains('.') {
        // A dot separates nested path segments, so a name carrying
        // one could never be addressed as declared.
        return Some(format!(
            "include name `{name}` contains a `.`, which separates nested include paths"
        ));
    }
    match crate::filter::validate_public_name("include", name) {
        Ok(()) => None,
        Err(QueryBuilderError::InvalidDefinition(message)) => Some(message),
        Err(_) => Some(format!("include name `{name}` is invalid")),
    }
}
