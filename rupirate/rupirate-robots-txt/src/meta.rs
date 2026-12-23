//! Inspect robots meta tags of an HTML page.
//!
//! Attributes may appear in any order, quoted or unquoted, in any case.
//! Directives are tokenized exactly from the `content` attribute:
//! `noindexfoo` does not block indexing, and `none` means both
//! `noindex` and `nofollow` (upstream substring matching did the
//! opposite on both counts). Agent-specific tags such as
//! `<meta name="googlebot" content="noindex">` are recorded alongside
//! the global `robots` tag; repeated tags for one name merge
//! most-restrictive-wins. Tags inside HTML comments and raw-text
//! elements (`<script>`, `<title>`, ...) are ignored.

use std::collections::HashMap;

use crate::{Error, RobotsDirectives};

/// Inspect the robots meta tags of a page.
#[derive(Debug, Clone, Default)]
#[must_use]
pub struct RobotsMeta {
    global: RobotsDirectives,
    agents: HashMap<String, RobotsDirectives>,
}

/// Raw-text elements whose content is not markup: a `<meta>` string
/// inside a script or title is text, not a directive.
const RAW_TEXT_TAGS: &[&[u8]] = &[b"<script", b"<style", b"<title", b"<textarea", b"<template"];

/// Standard meta names that are never a crawler agent.
const STANDARD_META_NAMES: &[&str] = &[
    "viewport",
    "description",
    "keywords",
    "author",
    "generator",
    "theme-color",
    "referrer",
    "color-scheme",
    "application-name",
    "creator",
    "publisher",
    "rating",
    "distribution",
    "revisit-after",
    "format-detection",
    "mobile-web-app-capable",
    "apple-mobile-web-app-capable",
    "apple-mobile-web-app-status-bar-style",
    "apple-mobile-web-app-title",
    "msapplication-tilecolor",
    "msapplication-config",
    "og:title",
    "twitter:card",
];

/// Find `<meta ...>` tags in order as (lowercased name, directives).
fn meta_tags(html: &str) -> Vec<(String, RobotsDirectives)> {
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut tags = Vec::new();
    let mut pos = 0;
    // Single pass over '<' positions: searching the whole tail for
    // each of comment/meta/raw-text needles on every iteration is
    // quadratic when most needles are absent.
    while pos < bytes.len() {
        let Some(rel) = bytes[pos..].iter().position(|b| *b == b'<') else {
            break;
        };
        let at = pos + rel;
        let tail = &bytes[at..];
        if tail.starts_with(b"<!--") {
            match find_subslice(&bytes[at + 4..], b"-->") {
                Some(end) => pos = at + 4 + end + 3,
                None => break,
            }
            continue;
        }
        // Raw-text element, with a tag-name boundary: `<scriptx>`
        // is not a script and must not swallow following meta tags.
        let raw = RAW_TEXT_TAGS.iter().find(|tag| {
            tail.starts_with(tag)
                && tail
                    .get(tag.len())
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
        });
        if let Some(tag) = raw {
            let close = format!("</{}", String::from_utf8_lossy(&tag[1..]));
            // Close tag also needs a name boundary (`</scriptx>`
            // does not close a script).
            let mut search = at + tag.len();
            let mut closed = None;
            while let Some(end) = find_subslice(&bytes[search..], close.as_bytes()) {
                let close_at = search + end;
                if bytes
                    .get(close_at + close.len())
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
                {
                    closed = Some(close_at + close.len());
                    break;
                }
                search = close_at + close.len();
            }
            match closed {
                Some(end) => pos = end,
                None => break,
            }
            continue;
        }
        if !tail.starts_with(b"<meta")
            || !tail
                .get(5)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
        {
            pos = at + 1;
            continue;
        }
        let start = at;
        let after = start + 5;
        // Tag runs to the first `>` outside quotes.
        let mut i = after;
        let mut quote = None;
        while i < bytes.len() {
            match (quote, bytes[i]) {
                (Some(q), b) if b == q => quote = None,
                (None, b'"' | b'\'') => quote = Some(bytes[i]),
                (None, b'>') => break,
                _ => {}
            }
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let attrs = parse_attributes(&lower[after..i]);
        if let Some(name) = attrs.get("name") {
            let name = decode_entities(name);
            if !STANDARD_META_NAMES.contains(&name.as_str()) {
                let directives = attrs
                    .get("content")
                    .map(|content| RobotsDirectives::parse(&decode_entities(content)))
                    .unwrap_or_default();
                tags.push((name, directives));
            }
        }
        pos = i + 1;
    }
    tags
}

/// Decode the HTML entities that can appear in an attribute value
/// (`&amp;`, `&#44;`, `&#x2c;`, ...), as a browser would before the
/// value is read. Unknown entities stay as written.
fn decode_entities(value: &str) -> String {
    if !value.contains('&') {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(semi) = tail[..tail.len().min(12)].find(';') else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| {
                    entity
                        .strip_prefix('#')
                        .and_then(|dec| dec.parse::<u32>().ok())
                })
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse `name=value` attributes (quoted or unquoted) from a tag body.
fn parse_attributes(body: &str) -> HashMap<String, String> {
    let bytes = body.as_bytes();
    let mut attrs = HashMap::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if name_start == i {
            break;
        }
        let name = &body[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = "";
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let value_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                value = &body[value_start..i];
                i = (i + 1).min(bytes.len());
            } else {
                let value_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = &body[value_start..i];
            }
        }
        attrs
            .entry(name.to_string())
            .or_insert_with(|| value.to_string());
    }
    attrs
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    // Haystack is lowercased HTML (valid UTF-8) and needles are
    // ASCII; str::find avoids the naive windows scan.
    let haystack = std::str::from_utf8(haystack).ok()?;
    let needle = std::str::from_utf8(needle).ok()?;
    haystack.find(needle)
}

impl RobotsMeta {
    /// Inspect HTML without loading a source.
    pub fn parse(html: &str) -> Self {
        let mut meta = RobotsMeta::default();
        // Repeated tags for one name merge most-restrictive-wins, as
        // search engines combine them: a later `index` tag must not
        // silently cancel an earlier `noindex`.
        for (name, directives) in meta_tags(html) {
            if name == "robots" {
                meta.global.merge(directives);
            } else {
                meta.agents.entry(name).or_default().merge(directives);
            }
        }
        meta
    }

    /// Inspect HTML without loading a source.
    #[deprecated(since = "0.2.0", note = "use RobotsMeta::parse")]
    pub fn create(html: &str) -> Self {
        Self::parse(html)
    }

    /// Inspect HTML read from a file or HTTP(S) URL.
    ///
    /// # Errors
    /// Returns an error if the source cannot be read.
    pub fn read_from(source: &str) -> Result<Self, Error> {
        Ok(Self::parse(
            &crate::read_source(source, "rupirate-robots-txt")?.0,
        ))
    }

    /// Inspect HTML read from an HTTP(S) URL only, refusing local paths.
    ///
    /// # Errors
    /// Returns [`Error::UnsupportedScheme`] for non-HTTP(S) sources.
    pub fn read_from_url(source: &str) -> Result<Self, Error> {
        crate::require_public_http_url(source)?;
        Ok(Self::parse(
            &crate::read_public_url_source(
                source,
                "rupirate-robots-txt",
                std::time::Duration::from_secs(60),
            )?
            .0,
        ))
    }

    /// The global `robots` directives.
    pub fn directives(&self) -> &RobotsDirectives {
        &self.global
    }

    /// Directives for `agent`, falling back to the global tag.
    pub fn directives_for(&self, agent: &str) -> &RobotsDirectives {
        let agent = agent.trim().to_ascii_lowercase();
        self.agents.get(&agent).unwrap_or(&self.global)
    }

    /// Agent names with their own tag, lowercased.
    pub fn agents(&self) -> Vec<&str> {
        self.agents.keys().map(String::as_str).collect()
    }

    /// Whether the global tag permits indexing.
    pub fn may_index(&self) -> bool {
        self.global.may_index()
    }

    /// Whether the global tag permits following links.
    pub fn may_follow(&self) -> bool {
        self.global.may_follow()
    }

    /// Whether the tag for `agent` permits indexing, falling back to the
    /// global tag.
    pub fn may_index_for(&self, agent: &str) -> bool {
        self.directives_for(agent).may_index()
    }

    /// Whether the tag for `agent` permits following links.
    pub fn may_follow_for(&self, agent: &str) -> bool {
        self.directives_for(agent).may_follow()
    }

    /// Whether the global tag contains `noindex` (or `none`).
    pub fn noindex(&self) -> bool {
        self.global.noindex
    }

    /// Whether the global tag contains `nofollow` (or `none`).
    pub fn nofollow(&self) -> bool {
        self.global.nofollow
    }

    /// Whether the tag for `agent` contains `noindex`.
    pub fn noindex_for(&self, agent: &str) -> bool {
        self.directives_for(agent).noindex
    }

    /// Whether the tag for `agent` contains `nofollow`.
    pub fn nofollow_for(&self, agent: &str) -> bool {
        self.directives_for(agent).nofollow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_tag_blocks_index_and_follow() {
        let meta = RobotsMeta::parse(
            "<html><head><meta name=\"robots\" content=\"noindex, nofollow\"></head></html>",
        );
        assert!(!meta.may_index());
        assert!(!meta.may_follow());
        assert!(meta.noindex());
        assert!(meta.nofollow());
    }

    #[test]
    fn no_tag_means_allowed() {
        let meta = RobotsMeta::parse("<html><head><title>Hi</title></head></html>");
        assert!(meta.may_index());
        assert!(meta.may_follow());
    }

    #[test]
    fn single_quotes_mixed_case_and_multiline_tags_work() {
        let meta = RobotsMeta::parse("<META NAME='ROBOTS'\n content='NOINDEX'>");
        assert!(!meta.may_index());
        assert!(meta.may_follow());
    }

    #[test]
    fn none_expands_to_noindex_and_nofollow() {
        let meta = RobotsMeta::parse("<meta name=\"robots\" content=\"none\">");
        assert!(!meta.may_index());
        assert!(!meta.may_follow());
        assert!(meta.directives().none);
    }

    #[test]
    fn attributes_in_any_order_and_unquoted_match() {
        let meta = RobotsMeta::parse("<meta content=\"noindex\" name=\"robots\">");
        assert!(!meta.may_index());
        let meta = RobotsMeta::parse("<meta name=robots content=nofollow>");
        assert!(!meta.may_follow());
    }

    #[test]
    fn substrings_and_other_attributes_do_not_block() {
        // Exact tokens only: noindexfoo is not noindex, and a data
        // attribute mentioning noindex is not a directive.
        let meta = RobotsMeta::parse(
            "<meta name=\"robots\" data-note=\"noindex\" content=\"noindexfoo, index\">",
        );
        assert!(meta.may_index());
        // The agent name itself is not scanned for directives.
        let meta = RobotsMeta::parse("<meta name=\"noindexbot\" content=\"index\">");
        assert!(meta.may_index_for("noindexbot"));
    }

    #[test]
    fn commented_out_and_metadata_tags_are_ignored() {
        let meta = RobotsMeta::parse(
            "<!-- <meta name=\"robots\" content=\"noindex\"> --><metadata name=\"robots\" content=\"nofollow\">",
        );
        assert!(meta.may_index());
        assert!(meta.may_follow());
    }

    #[test]
    fn parameterized_directives_are_kept() {
        let meta = RobotsMeta::parse("<meta name=\"robots\" content=\"noarchive, max-snippet:5\">");
        assert!(meta.directives().has("noarchive"));
        assert_eq!(meta.directives().parameter("max-snippet"), Some("5"));
        assert!(meta.may_index());
    }

    #[test]
    fn repeated_robots_tags_merge_most_restrictive() {
        let meta = RobotsMeta::parse(
            "<meta name=\"robots\" content=\"index, follow\"><meta name=\"robots\" content=\"noindex\">",
        );
        assert!(!meta.may_index());
        assert!(meta.may_follow());
    }

    #[test]
    fn agent_specific_tags_fall_back_to_global() {
        let meta = RobotsMeta::parse(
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
    fn read_from_local_file_and_url_guard() {
        let dir = std::env::temp_dir();
        let path = dir.join("rupirate-robots-txt-meta-test.html");
        std::fs::write(&path, "<meta name=\"robots\" content=\"noindex\">").unwrap();
        let meta = RobotsMeta::read_from(path.to_str().unwrap()).unwrap();
        assert!(!meta.may_index());
        assert!(RobotsMeta::read_from_url(path.to_str().unwrap()).is_err());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn read_from_missing_file_errors() {
        assert!(RobotsMeta::read_from("/no/such/file/robots-meta.html").is_err());
    }
}
