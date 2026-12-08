//! Inspect `X-Robots-Tag` response headers, including user-agent-specific
//! directives.
//!
//! Header names and directive values are case-insensitive. User-agent keys
//! are case-sensitive, and the last header for an agent replaces earlier
//! headers. A specific agent's directives replace the global directives.

use std::collections::HashMap;

use crate::Error;

/// Whether one header value forbids indexing, following, or both.
#[derive(Debug, Clone, Copy, Default)]
struct Directives {
    noindex: bool,
    nofollow: bool,
    none: bool,
}

/// Inspect `X-Robots-Tag` response headers.
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct RobotsHeaders {
    directives: HashMap<String, Directives>,
}

impl RobotsHeaders {
    /// Parse raw header lines such as `X-Robots-Tag: google: noindex,
    /// nofollow`.
    pub fn create(headers: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let mut directives = HashMap::new();
        for header in headers {
            let header = header.as_ref();
            if !header.to_ascii_lowercase().starts_with("x-robots-tag") {
                continue;
            }
            let parts: Vec<_> = header.split(':').collect();
            let agent = if parts.len() == 3 {
                parts[1].trim()
            } else {
                "*"
            };
            let options = parts
                .last()
                .copied()
                .unwrap_or_default()
                .to_ascii_lowercase();
            directives.insert(
                agent.to_owned(),
                Directives {
                    noindex: options.contains("noindex"),
                    nofollow: options.contains("nofollow"),
                    none: options.contains("none"),
                },
            );
        }
        Self { directives }
    }

    /// Parse HTTP header name/value pairs, including repeated names.
    pub fn from_pairs<K: AsRef<str>, V: AsRef<str>>(
        headers: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        Self::create(
            headers
                .into_iter()
                .map(|(name, value)| format!("{}: {}", name.as_ref(), value.as_ref())),
        )
    }

    /// Read response headers from an HTTP(S) URL. Local files have no
    /// headers.
    ///
    /// # Errors
    ///
    /// Returns an error if the source cannot be read.
    pub fn read_from(source: &str) -> Result<Self, Error> {
        Ok(Self::create(
            crate::read_source(source, "rupirate-robots-txt")?.1,
        ))
    }

    fn for_agent(&self, agent: &str) -> Directives {
        self.directives
            .get(agent)
            .or_else(|| self.directives.get("*"))
            .copied()
            .unwrap_or_default()
    }

    /// Whether global headers permit indexing.
    pub fn may_index(&self) -> bool {
        self.may_index_for("*")
    }

    /// Whether this agent's headers permit indexing.
    pub fn may_index_for(&self, agent: &str) -> bool {
        !self.none_for(agent) && !self.noindex_for(agent)
    }

    /// Whether global headers permit following links.
    pub fn may_follow(&self) -> bool {
        self.may_follow_for("*")
    }

    /// Whether this agent's headers permit following links.
    pub fn may_follow_for(&self, agent: &str) -> bool {
        !self.none_for(agent) && !self.nofollow_for(agent)
    }

    /// Whether global headers contain `noindex`.
    pub fn noindex(&self) -> bool {
        self.noindex_for("*")
    }

    /// Whether this agent's headers contain `noindex`, falling back to
    /// global headers.
    pub fn noindex_for(&self, agent: &str) -> bool {
        self.for_agent(agent).noindex
    }

    /// Whether global headers contain `nofollow`.
    pub fn nofollow(&self) -> bool {
        self.nofollow_for("*")
    }

    /// Whether this agent's headers contain `nofollow`, falling back to
    /// global headers.
    pub fn nofollow_for(&self, agent: &str) -> bool {
        self.for_agent(agent).nofollow
    }

    /// Whether global headers contain `none`.
    pub fn none(&self) -> bool {
        self.none_for("*")
    }

    /// Whether this agent's headers contain `none`, falling back to
    /// global headers.
    pub fn none_for(&self, agent: &str) -> bool {
        self.for_agent(agent).none
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_nofollow_blocks_following_only() {
        let headers = RobotsHeaders::create(["X-custom: test", "X-Robots-Tag: nofollow"]);
        assert!(headers.may_index());
        assert!(!headers.may_follow());
        assert!(!headers.noindex());
        assert!(headers.nofollow());
    }

    #[test]
    fn agent_specific_directives_replace_global_ones() {
        let headers = RobotsHeaders::create([
            "X-Robots-Tag: nofollow",
            "X-Robots-Tag: google: noindex, nofollow",
        ]);
        assert!(!headers.may_index_for("google"));
        assert!(!headers.may_follow_for("google"));
        assert!(headers.may_index_for("bing"));
        assert!(!headers.may_follow_for("bing"));
        // An agent header with only noindex does not inherit the global
        // nofollow: specific directives replace global ones entirely.
        let headers =
            RobotsHeaders::create(["X-Robots-Tag: nofollow", "X-Robots-Tag: google: noindex"]);
        assert!(!headers.may_index_for("google"));
        assert!(headers.may_follow_for("google"));
    }

    #[test]
    fn none_disables_both() {
        let headers = RobotsHeaders::create(["X-Robots-Tag: none"]);
        assert!(!headers.may_index());
        assert!(!headers.may_follow());
        assert!(headers.none());
    }

    #[test]
    fn last_header_for_an_agent_wins() {
        let headers =
            RobotsHeaders::create(["X-Robots-Tag: noindex", "X-Robots-Tag: index, follow"]);
        assert!(headers.may_index());
        assert!(headers.may_follow());
    }

    #[test]
    fn names_and_directives_are_case_insensitive_agent_keys_are_not() {
        let headers = RobotsHeaders::create(["x-robots-tag: Google: NOINDEX"]);
        assert!(!headers.may_index_for("Google"));
        assert!(headers.may_index_for("google"));
    }

    #[test]
    fn from_pairs_handles_repeated_names() {
        let headers = RobotsHeaders::from_pairs([
            ("X-Robots-Tag", "nofollow"),
            ("X-Robots-Tag", "google: noindex"),
            ("Content-Type", "text/html"),
        ]);
        assert!(!headers.may_follow());
        assert!(!headers.may_index_for("google"));
        assert!(headers.may_index());
    }

    #[test]
    fn empty_headers_allow_everything() {
        let headers = RobotsHeaders::create(Vec::<String>::new());
        assert!(headers.may_index());
        assert!(headers.may_follow());
    }
}
