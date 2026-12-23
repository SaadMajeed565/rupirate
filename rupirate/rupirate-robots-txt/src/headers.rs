//! Inspect `X-Robots-Tag` response headers, including user-agent-specific
//! directives.
//!
//! The header name must match exactly (`X-Robots-Tag-Extra` is a
//! different header), directive tokens match exactly, agent keys are
//! case-insensitive, and repeated headers merge most-restrictive-wins
//! instead of the last one silently replacing an earlier `noindex`.
//! Parameterized directives (`max-snippet:5`,
//! `unavailable_after: <date>`) do not swallow the directives before
//! them.

use std::collections::HashMap;

use crate::{Error, RobotsDirectives};

/// Directive names that may carry a `:` parameter, so a colon after one
/// is not an agent prefix.
/// Directive names that are never an agent prefix: `noindex: ...`
/// is a (malformed) global directive, not directives for an agent
/// called `noindex`.
const DIRECTIVES: &[&str] = &[
    "noindex",
    "nofollow",
    "index",
    "follow",
    "none",
    "all",
    "noarchive",
    "nosnippet",
    "noimageindex",
    "notranslate",
    "nositelinkssearchbox",
    "nopagereadaloud",
];

const PARAMETERIZED: &[&str] = &[
    "max-snippet",
    "max-image-preview",
    "max-video-preview",
    "unavailable_after",
];

/// Inspect `X-Robots-Tag` response headers.
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct RobotsHeaders {
    directives: HashMap<String, RobotsDirectives>,
}

impl RobotsHeaders {
    /// Parse raw header lines such as `X-Robots-Tag: google: noindex,
    /// nofollow`. Lines for other headers are ignored.
    pub fn parse(headers: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let mut directives: HashMap<String, RobotsDirectives> = HashMap::new();
        for header in headers {
            let header = header.as_ref();
            let Some((name, value)) = header.split_once(':') else {
                continue;
            };
            if !name.trim().eq_ignore_ascii_case("x-robots-tag") {
                continue;
            }
            let value = value.trim();
            // Optional agent prefix: `googlebot: noindex`. A head with a
            // space or comma, or a known parameterized directive, means
            // the whole value is global directives.
            let (agent, options) = match value.split_once(':') {
                Some((head, rest))
                    if !head.trim().is_empty()
                        && !head.contains([' ', '\t', ','])
                        && !PARAMETERIZED.contains(&head.trim().to_ascii_lowercase().as_str())
                        && !DIRECTIVES.contains(&head.trim().to_ascii_lowercase().as_str()) =>
                {
                    (head.trim().to_ascii_lowercase(), rest.trim())
                }
                _ => ("*".to_string(), value),
            };
            directives
                .entry(agent)
                .or_default()
                .merge(RobotsDirectives::parse(options));
        }
        Self { directives }
    }

    /// Parse raw header lines.
    #[deprecated(since = "0.2.0", note = "use RobotsHeaders::parse")]
    pub fn create(headers: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        Self::parse(headers)
    }

    /// Parse HTTP header name/value pairs, including repeated names.
    pub fn from_pairs<K: AsRef<str>, V: AsRef<str>>(
        headers: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        Self::parse(
            headers
                .into_iter()
                .map(|(name, value)| format!("{}: {}", name.as_ref(), value.as_ref())),
        )
    }

    /// Read response headers from an HTTP(S) URL. Local files have no
    /// headers and are refused, so a caller-supplied path is never read.
    ///
    /// # Errors
    /// Returns [`Error::UnsupportedScheme`] for non-HTTP(S) sources, or a
    /// read error.
    pub fn read_from(source: &str) -> Result<Self, Error> {
        crate::require_public_http_url(source)?;
        Ok(Self::parse(
            crate::read_public_url_source(
                source,
                "rupirate-robots-txt",
                std::time::Duration::from_secs(60),
            )?
            .1,
        ))
    }

    /// Directives for `agent` (case-insensitive), falling back to the
    /// global directives. An agent-specific set replaces the global set.
    pub fn directives_for(&self, agent: &str) -> RobotsDirectives {
        let agent = agent.trim().to_ascii_lowercase();
        self.directives
            .get(&agent)
            .or_else(|| self.directives.get("*"))
            .cloned()
            .unwrap_or_default()
    }

    /// The global directives.
    pub fn directives(&self) -> RobotsDirectives {
        self.directives_for("*")
    }

    /// Agent keys present, lowercased (`"*"` for global).
    pub fn agents(&self) -> Vec<&str> {
        self.directives.keys().map(String::as_str).collect()
    }

    /// Whether global headers permit indexing.
    pub fn may_index(&self) -> bool {
        self.may_index_for("*")
    }

    /// Whether this agent's headers permit indexing.
    pub fn may_index_for(&self, agent: &str) -> bool {
        self.directives_for(agent).may_index()
    }

    /// Whether global headers permit following links.
    pub fn may_follow(&self) -> bool {
        self.may_follow_for("*")
    }

    /// Whether this agent's headers permit following links.
    pub fn may_follow_for(&self, agent: &str) -> bool {
        self.directives_for(agent).may_follow()
    }

    /// Whether global headers contain `noindex` (or `none`).
    pub fn noindex(&self) -> bool {
        self.noindex_for("*")
    }

    /// Whether this agent's headers contain `noindex`.
    pub fn noindex_for(&self, agent: &str) -> bool {
        self.directives_for(agent).noindex
    }

    /// Whether global headers contain `nofollow` (or `none`).
    pub fn nofollow(&self) -> bool {
        self.nofollow_for("*")
    }

    /// Whether this agent's headers contain `nofollow`.
    pub fn nofollow_for(&self, agent: &str) -> bool {
        self.directives_for(agent).nofollow
    }

    /// Whether global headers contain `none`.
    pub fn none(&self) -> bool {
        self.none_for("*")
    }

    /// Whether this agent's headers contain `none`.
    pub fn none_for(&self, agent: &str) -> bool {
        self.directives_for(agent).none
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_nofollow_blocks_following_only() {
        let headers = RobotsHeaders::parse(["X-custom: test", "X-Robots-Tag: nofollow"]);
        assert!(headers.may_index());
        assert!(!headers.may_follow());
        assert!(!headers.noindex());
        assert!(headers.nofollow());
    }

    #[test]
    fn lookalike_header_names_are_ignored() {
        let headers =
            RobotsHeaders::parse(["X-Robots-Tag-Extra: noindex", "X-Robots-Tag2: nofollow"]);
        assert!(headers.may_index());
        assert!(headers.may_follow());
    }

    #[test]
    fn parameterized_directives_do_not_swallow_noindex() {
        let headers = RobotsHeaders::parse([
            "X-Robots-Tag: noindex, unavailable_after: 25 Jun 2030 15:00:00 PST",
        ]);
        assert!(!headers.may_index());
        let headers = RobotsHeaders::parse(["X-Robots-Tag: max-snippet:5, nofollow"]);
        assert!(!headers.may_follow());
        assert_eq!(headers.directives().parameter("max-snippet"), Some("5"));
    }

    #[test]
    fn agent_specific_directives_replace_global_ones() {
        let headers = RobotsHeaders::parse([
            "X-Robots-Tag: nofollow",
            "X-Robots-Tag: google: noindex, nofollow",
        ]);
        assert!(!headers.may_index_for("google"));
        assert!(!headers.may_follow_for("google"));
        assert!(headers.may_index_for("bing"));
        assert!(!headers.may_follow_for("bing"));
        let headers =
            RobotsHeaders::parse(["X-Robots-Tag: nofollow", "X-Robots-Tag: google: noindex"]);
        assert!(!headers.may_index_for("google"));
        assert!(headers.may_follow_for("google"));
    }

    #[test]
    fn none_disables_both_and_substrings_do_not() {
        let headers = RobotsHeaders::parse(["X-Robots-Tag: none"]);
        assert!(!headers.may_index());
        assert!(!headers.may_follow());
        assert!(headers.none());
        let headers = RobotsHeaders::parse(["X-Robots-Tag: nonexistent, noindexfoo"]);
        assert!(headers.may_index());
        assert!(headers.may_follow());
    }

    #[test]
    fn repeated_headers_merge_most_restrictive() {
        let headers =
            RobotsHeaders::parse(["X-Robots-Tag: noindex", "X-Robots-Tag: index, follow"]);
        assert!(!headers.may_index());
    }

    #[test]
    fn agent_keys_are_case_insensitive() {
        let headers = RobotsHeaders::parse(["x-robots-tag: Google: NOINDEX"]);
        assert!(!headers.may_index_for("Google"));
        assert!(!headers.may_index_for("google"));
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
        let headers = RobotsHeaders::parse(Vec::<String>::new());
        assert!(headers.may_index());
        assert!(headers.may_follow());
    }

    #[test]
    fn read_from_refuses_local_paths() {
        assert!(RobotsHeaders::read_from("/etc/passwd").is_err());
    }
}
