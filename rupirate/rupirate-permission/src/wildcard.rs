//! Spatie-style wildcard permissions.
//!
//! When enabled (`PERMISSION_ENABLE_WILDCARD`), a granted permission
//! name is a pattern, not just a literal. Parts are separated by dots,
//! subparts by commas, and `*` means ALL (not ANY):
//!
//! - `posts.*` matches `posts.create`, `posts.edit`, `posts.delete`,
//!   and anything else under `posts`. It is the same as granting
//!   `posts`: a granted permission implies everything below it.
//! - `*.create` matches `posts.create`, `users.create`, and any other
//!   `*.create`.
//! - `posts.create,edit` matches `posts.create` and `posts.edit`.
//! - `posts,users.create,update,view` matches those three actions on
//!   both resources.
//!
//! The matching is Spatie's `WildcardPermission` algorithm, ported
//! from the upstream PHP source: a wanted permission is checked part by part against each granted
//! pattern: a part matches when it is one of the granted part's comma
//! subparts or that part holds `*`, and a granted pattern implies
//! everything below it. Matching never expands the comma
//! cross-product, so a name like `a,b.a,b.…` cannot hang the check. A granted permission with an empty part (for example
//! `posts..create` or `posts.`) is malformed and the check errors
//! instead of guessing.

/// The wildcard token: `*` means ALL at that part.
pub const WILDCARD_TOKEN: &str = "*";

/// Parts of a permission name are separated by dots.
pub const PART_DELIMITER: char = '.';

/// Subparts inside one part are separated by commas.
pub const SUBPART_DELIMITER: char = ',';

/// Longest granted/wanted name matched. Stored names are capped at
/// 255 characters by the service; this bound keeps a direct call with
/// a megabyte name from costing a megabyte of matching work.
const MAX_NAME_BYTES: usize = 1024;

/// One granted pattern: dot-separated parts, each a set of comma
/// subparts. Matching compares part by part and never expands the
/// comma cross-product: `a,b.a,b.…` with 26 parts is 26 comparisons,
/// not 2^26 index nodes (the expansion a trie build performs, which
/// a 103-character granted name could use to hang every check).
#[derive(Debug)]
struct Pattern {
    parts: Vec<Vec<String>>,
}

/// The granted permissions, parsed once for matching.
#[derive(Debug, Default)]
pub struct WildcardIndex {
    patterns: Vec<Pattern>,
}

impl WildcardIndex {
    /// Parse the granted permission names. Errors when a granted
    /// permission is malformed (an empty part or subpart, or overlong),
    /// so a bad stored name fails the check instead of matching
    /// silently.
    pub fn build(granted: &[String]) -> laravel::Result<Self> {
        let mut patterns = Vec::with_capacity(granted.len());
        for name in granted {
            if name.len() > MAX_NAME_BYTES {
                return Err(malformed(name));
            }
            let mut parts = Vec::new();
            for part in name.split(PART_DELIMITER) {
                if part.is_empty() {
                    return Err(malformed(name));
                }
                let subparts: Vec<String> =
                    part.split(SUBPART_DELIMITER).map(str::to_owned).collect();
                if subparts.iter().any(|subpart| subpart.is_empty()) {
                    return Err(malformed(name));
                }
                parts.push(subparts);
            }
            patterns.push(Pattern { parts });
        }
        Ok(Self { patterns })
    }

    /// Whether any granted permission implies the wanted permission.
    /// A granted pattern implies everything below it (`posts` implies
    /// `posts.create`), a `*` subpart matches any one part, and a
    /// pattern longer than the wanted name never matches (`posts.*`
    /// does not imply `posts`).
    pub fn implies(&self, wanted: &str) -> bool {
        if wanted.len() > MAX_NAME_BYTES {
            return false;
        }
        let wanted_parts: Vec<&str> = wanted.split(PART_DELIMITER).collect();
        // A malformed wanted name matches nothing — not even
        // `*`: an empty part (`posts..create`, `posts.`, ``) or
        // an empty comma subpart is not a permission anyone was
        // granted, and a `*` part must not be read as covering
        // the empty segment.
        if wanted_parts
            .iter()
            .any(|part| part.is_empty() || part.split(SUBPART_DELIMITER).any(|sub| sub.is_empty()))
        {
            return false;
        }
        self.patterns.iter().any(|pattern| {
            pattern.parts.len() <= wanted_parts.len()
                && pattern
                    .parts
                    .iter()
                    .zip(&wanted_parts)
                    .all(|(subparts, part)| {
                        subparts
                            .iter()
                            .any(|subpart| subpart == part || subpart == WILDCARD_TOKEN)
                    })
        })
    }
}

fn malformed(permission: &str) -> laravel::Error {
    // Bound the name in the error: it may be attacker-length junk and
    // errors land in logs.
    let shown: String = permission.chars().take(80).collect();
    laravel::Error::msg(format!(
        "wildcard permission `{shown}` is not properly formatted"
    ))
}

/// Whether any of the granted permission names implies the wanted
/// permission, using Spatie's wildcard rules. A malformed granted
/// name errors instead of matching silently.
pub fn wildcard_implies(granted: &[String], wanted: &str) -> laravel::Result<bool> {
    let index = WildcardIndex::build(granted)?;
    Ok(index.implies(wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn granted(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn prefix_wildcard_matches_everything_below() {
        assert!(wildcard_implies(&granted(&["posts.*"]), "posts.create").unwrap());
        assert!(wildcard_implies(&granted(&["posts.*"]), "posts.edit").unwrap());
        assert!(wildcard_implies(&granted(&["posts.*"]), "posts.delete").unwrap());
        assert!(wildcard_implies(&granted(&["posts.*"]), "posts.create.1").unwrap());
        assert!(!wildcard_implies(&granted(&["posts.*"]), "comments.create").unwrap());
        assert!(!wildcard_implies(&granted(&["posts.*"]), "posts").unwrap());
    }

    #[test]
    fn a_plain_prefix_implies_everything_below_it() {
        assert!(wildcard_implies(&granted(&["posts"]), "posts.create").unwrap());
        assert!(wildcard_implies(&granted(&["posts"]), "posts").unwrap());
        assert!(!wildcard_implies(&granted(&["posts"]), "comments.create").unwrap());
    }

    #[test]
    fn star_matches_any_resource_for_one_action() {
        assert!(wildcard_implies(&granted(&["*.create"]), "posts.create").unwrap());
        assert!(wildcard_implies(&granted(&["*.create"]), "users.create").unwrap());
        assert!(!wildcard_implies(&granted(&["*.create"]), "posts.edit").unwrap());
    }

    #[test]
    fn a_bare_star_matches_everything() {
        assert!(wildcard_implies(&granted(&["*"]), "posts.create").unwrap());
        assert!(wildcard_implies(&granted(&["*"]), "anything.at.all").unwrap());
    }

    #[test]
    fn comma_subparts_match_each_listed_action() {
        assert!(wildcard_implies(&granted(&["posts.create,edit"]), "posts.create").unwrap());
        assert!(wildcard_implies(&granted(&["posts.create,edit"]), "posts.edit").unwrap());
        assert!(!wildcard_implies(&granted(&["posts.create,edit"]), "posts.delete").unwrap());
        assert!(
            wildcard_implies(&granted(&["posts,users.create,update,view"]), "users.view").unwrap()
        );
        assert!(!wildcard_implies(
            &granted(&["posts,users.create,update,view"]),
            "users.delete"
        )
        .unwrap());
        assert!(wildcard_implies(&granted(&["posts.*.1,4,6"]), "posts.edit.4").unwrap());
        assert!(!wildcard_implies(&granted(&["posts.*.1,4,6"]), "posts.edit.2").unwrap());
    }

    #[test]
    fn a_non_wildcard_permission_matches_exactly() {
        assert!(wildcard_implies(&granted(&["edit posts"]), "edit posts").unwrap());
        assert!(!wildcard_implies(&granted(&["edit posts"]), "edit articles").unwrap());
        assert!(!wildcard_implies(&granted(&["edit posts"]), "edit").unwrap());
    }

    #[test]
    fn malformed_granted_names_error() {
        assert!(wildcard_implies(&granted(&["posts..create"]), "posts.create").is_err());
        assert!(wildcard_implies(&granted(&["posts."]), "posts.create").is_err());
        assert!(wildcard_implies(&granted(&[".posts"]), "posts.create").is_err());
        assert!(wildcard_implies(&granted(&["posts.create,,edit"]), "posts.create").is_err());
    }

    #[test]
    fn malformed_wanted_names_match_nothing() {
        // SECURITY: `*` used to cover the empty segment of a
        // malformed wanted name.
        for wanted in [
            "",
            ".posts",
            "posts.",
            "posts..create",
            "posts.create,",
            ".",
        ] {
            assert!(
                !wildcard_implies(&granted(&["*"]), wanted).unwrap(),
                "{wanted:?}"
            );
            assert!(
                !wildcard_implies(&granted(&["posts.*"]), wanted).unwrap(),
                "{wanted:?}"
            );
        }
    }

    #[test]
    fn comma_expansion_is_not_exponential() {
        // SECURITY PoC: 26 two-way comma parts materialise 2^26 index
        // nodes in a naive expansion, from a 103-char granted name.
        let granted = vec![vec!["a,b"; 26].join(".")];
        let wanted = vec!["a"; 26].join(".");
        assert!(wildcard_implies(&granted, &wanted).unwrap());
        let denied = vec!["c"; 26].join(".");
        assert!(!wildcard_implies(&granted, &denied).unwrap());
    }
}
