//! Inspect the first robots meta tag of an HTML page.
//!
//! The tag must start with `<meta name="robots"` (single quotes, mixed
//! case, and line breaks inside the tag work; attributes in a different
//! order do not match). Only the `noindex` and `nofollow` substrings are
//! tested; `none` is not expanded in meta tags, matching upstream.
//!
//! As an extension beyond upstream, agent-specific tags such as
//! `<meta name="googlebot" content="noindex">` are also recorded, so
//! [`RobotsMeta::may_index_for`] answers for one crawler while
//! [`RobotsMeta::may_index`] keeps the global `robots` tag behaviour.

use std::collections::HashMap;

use crate::Error;

/// Whether a meta tag forbids indexing, following, or both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Flags {
    noindex: bool,
    nofollow: bool,
}

/// Inspect the first robots meta tag.
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct RobotsMeta {
    /// The `robots` tag, if any.
    global: Flags,
    /// Agent-specific tags, keyed by lowercased agent name.
    agents: HashMap<String, Flags>,
}

/// Find `<meta name="..." ...>` tags in order. For each tag, the name
/// value (lowercased) and the whole tag text (lowercased) are returned.
/// The name must be the first attribute, matching upstream; whitespace
/// around the `=` is tolerated.
fn meta_tags(html: &str) -> Vec<(String, String)> {
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut tags = Vec::new();
    let mut pos = 0;
    while let Some(start) = find_subslice(&bytes[pos..], b"<meta") {
        let mut i = pos + start + 5;
        // Skip whitespace between `<meta` and the first attribute.
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let Some(_) = bytes[i..].strip_prefix(b"name") else {
            pos = i;
            continue;
        };
        let mut j = i + 4;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'=' {
            pos = j;
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || (bytes[j] != b'"' && bytes[j] != b'\'') {
            pos = j;
            continue;
        }
        let quote = bytes[j];
        let value_start = j + 1;
        let Some(value_end) = bytes[value_start..]
            .iter()
            .position(|&b| b == quote)
            .map(|p| value_start + p)
        else {
            break;
        };
        let name_value = lower[value_start..value_end].to_string();
        // The tag runs to the first `>` after the name value.
        let Some(tag_end) = bytes[value_end..]
            .iter()
            .position(|&b| b == b'>')
            .map(|p| value_end + p)
        else {
            break;
        };
        tags.push((name_value, lower[pos + start..=tag_end].to_string()));
        pos = tag_end + 1;
    }
    tags
}

/// Case-sensitive search of `needle` in `haystack`, returning the offset.
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

impl RobotsMeta {
    /// Inspect HTML without loading a source.
    pub fn create(html: &str) -> Self {
        let mut meta = RobotsMeta::default();
        let mut seen_global = false;
        for (name, tag) in meta_tags(html) {
            let flags = Flags {
                noindex: tag.contains("noindex"),
                nofollow: tag.contains("nofollow"),
            };
            if name == "robots" {
                // The first `robots` tag wins, matching upstream.
                if !seen_global {
                    meta.global = flags;
                    seen_global = true;
                }
            } else {
                // The first tag for an agent wins.
                meta.agents.entry(name).or_insert(flags);
            }
        }
        meta
    }

    /// Inspect HTML read from a file or HTTP(S) URL.
    ///
    /// # Errors
    ///
    /// Returns an error if the source cannot be read.
    pub fn read_from(source: &str) -> Result<Self, Error> {
        Ok(Self::create(
            &crate::read_source(source, "rupirate-robots-txt")?.0,
        ))
    }

    /// Whether the tag permits indexing (also true when no matching tag
    /// exists).
    pub fn may_index(&self) -> bool {
        !self.global.noindex
    }

    /// Whether the tag permits following links.
    pub fn may_follow(&self) -> bool {
        !self.global.nofollow
    }

    /// Whether the tag for `agent` permits indexing, falling back to the
    /// global `robots` tag when the agent has no tag of its own.
    pub fn may_index_for(&self, agent: &str) -> bool {
        !self.flags_for(agent).noindex
    }

    /// Whether the tag for `agent` permits following links, falling back
    /// to the global `robots` tag.
    pub fn may_follow_for(&self, agent: &str) -> bool {
        !self.flags_for(agent).nofollow
    }

    /// Whether the matching tag contains `noindex`.
    pub fn noindex(&self) -> bool {
        self.global.noindex
    }

    /// Whether the matching tag contains `nofollow`.
    pub fn nofollow(&self) -> bool {
        self.global.nofollow
    }

    /// Whether the tag for `agent` contains `noindex`, falling back to
    /// the global `robots` tag.
    pub fn noindex_for(&self, agent: &str) -> bool {
        self.flags_for(agent).noindex
    }

    /// Whether the tag for `agent` contains `nofollow`, falling back to
    /// the global `robots` tag.
    pub fn nofollow_for(&self, agent: &str) -> bool {
        self.flags_for(agent).nofollow
    }

    fn flags_for(&self, agent: &str) -> Flags {
        let agent = agent.trim().to_ascii_lowercase();
        self.agents.get(&agent).copied().unwrap_or(self.global)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_tag_blocks_index_and_follow() {
        let meta = RobotsMeta::create(
            "<html><head><meta name=\"robots\" content=\"noindex, nofollow\"></head></html>",
        );
        assert!(!meta.may_index());
        assert!(!meta.may_follow());
        assert!(meta.noindex());
        assert!(meta.nofollow());
    }

    #[test]
    fn no_tag_means_allowed() {
        let meta = RobotsMeta::create("<html><head><title>Hi</title></head></html>");
        assert!(meta.may_index());
        assert!(meta.may_follow());
    }

    #[test]
    fn single_quotes_mixed_case_and_multiline_tags_work() {
        let meta = RobotsMeta::create("<META NAME='ROBOTS'\n content='NOINDEX'>");
        assert!(!meta.may_index());
        assert!(meta.may_follow());
    }

    #[test]
    fn none_is_not_expanded_in_meta_tags() {
        // Upstream behaviour: only the noindex/nofollow substrings count.
        let meta = RobotsMeta::create("<meta name=\"robots\" content=\"none\">");
        assert!(meta.may_index());
        assert!(meta.may_follow());
    }

    #[test]
    fn attributes_in_a_different_order_do_not_match() {
        let meta = RobotsMeta::create("<meta content=\"noindex\" name=\"robots\">");
        assert!(meta.may_index());
    }

    #[test]
    fn only_the_first_robots_tag_counts() {
        let meta = RobotsMeta::create(
            "<meta name=\"robots\" content=\"index, follow\"><meta name=\"robots\" content=\"noindex\">",
        );
        assert!(meta.may_index());
    }

    #[test]
    fn agent_specific_tags_fall_back_to_global() {
        let meta = RobotsMeta::create(
            "<meta name=\"googlebot\" content=\"noindex\"><meta name=\"robots\" content=\"nofollow\">",
        );
        assert!(!meta.may_index_for("googlebot"));
        assert!(meta.may_follow_for("googlebot"));
        assert!(meta.may_index_for("bingbot"));
        assert!(!meta.may_follow_for("bingbot"));
        assert!(meta.may_index());
        assert!(!meta.may_follow());
    }

    #[test]
    fn read_from_local_file() {
        let dir = std::env::temp_dir();
        let path = dir.join("rupirate-robots-txt-meta-test.html");
        std::fs::write(&path, "<meta name=\"robots\" content=\"noindex\">").unwrap();
        let meta = RobotsMeta::read_from(path.to_str().unwrap()).unwrap();
        assert!(!meta.may_index());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn read_from_missing_file_errors() {
        assert!(RobotsMeta::read_from("/no/such/file/robots-meta.html").is_err());
    }
}
