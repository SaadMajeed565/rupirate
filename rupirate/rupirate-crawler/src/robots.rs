//! Robots exclusion: parse `robots.txt` and honour `nofollow`.
//!
//! This is a small parser vendored into the crate so the crawler
//! stays standalone publishable; the same rules live in the
//! workspace sibling `rupirate-robots-txt`, which is not published
//! yet. Semantics follow RFC 9309 as commonly implemented: rules
//! are grouped by user-agent, the most specific matching group
//! wins, the longest matching rule wins, `Allow` beats `Disallow`
//! on a tie, and no matching rule means allowed.

use crate::parser::attr_value;
use regex::Regex;
use std::sync::OnceLock;
use std::time::Duration;

/// One `User-agent:` group and its rules.
#[derive(Debug, Clone, Default)]
struct RobotsGroup {
    agents: Vec<String>,
    rules: Vec<(bool, String)>,
    crawl_delay: Option<f64>,
}

/// A parsed `robots.txt` document.
#[derive(Debug, Clone, Default)]
pub struct RobotsRules {
    groups: Vec<RobotsGroup>,
}

impl RobotsRules {
    /// Parse `robots.txt` text. Parsing is lenient: unknown
    /// directives and malformed lines are ignored, `#` comments are
    /// stripped.
    pub fn parse(text: &str) -> Self {
        let text = if text.len() > 512 * 1024 {
            let mut end = 512 * 1024;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            &text[..end]
        } else {
            text
        };
        let mut robots = RobotsRules::default();
        let mut rule_count = 0usize;
        let mut current: Option<usize> = None;
        let mut saw_rule_in_group = false;

        for raw_line in text.lines() {
            let line = match raw_line.find('#') {
                Some(idx) => &raw_line[..idx],
                None => raw_line,
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = match line.split_once(':') {
                Some((k, v)) => (k.trim().to_ascii_lowercase(), v.trim().to_string()),
                None => continue,
            };
            match key.as_str() {
                "user-agent" => {
                    // A new group starts when the previous group
                    // already has rules; consecutive User-agent lines
                    // before any rule extend the same group.
                    let start_new = match current {
                        Some(idx) => saw_rule_in_group && !robots.groups[idx].agents.is_empty(),
                        None => true,
                    };
                    if start_new {
                        robots.groups.push(RobotsGroup {
                            agents: vec![value],
                            ..Default::default()
                        });
                        current = Some(robots.groups.len() - 1);
                        saw_rule_in_group = false;
                    } else if let Some(idx) = current {
                        robots.groups[idx].agents.push(value);
                    }
                }
                "disallow" | "allow" => {
                    let Some(idx) = current else { continue };
                    if value.is_empty() {
                        // An empty Disallow allows everything; it
                        // adds no restriction, so record nothing.
                        saw_rule_in_group = true;
                        continue;
                    }
                    if rule_count >= 10_000 {
                        continue;
                    }
                    rule_count += 1;
                    robots.groups[idx].rules.push((key == "allow", value));
                    saw_rule_in_group = true;
                }
                "crawl-delay" => {
                    if let Some(idx) = current {
                        // A hostile robots.txt must not panic the
                        // crawler (`Duration::from_secs_f64` panics
                        // on negative / infinite values) or park it
                        // for geological time: only finite,
                        // non-negative delays count, capped at 1h.
                        if let Ok(delay) = value.parse::<f64>() {
                            if delay.is_finite() && delay >= 0.0 {
                                robots.groups[idx].crawl_delay = Some(delay.min(3600.0));
                            }
                        }
                        saw_rule_in_group = true;
                    }
                }
                _ => {}
            }
        }
        robots
    }

    /// Is `user_agent` allowed to fetch `path` (the path + query
    /// part of a URL, e.g. `/search?q=x`)?
    pub fn is_allowed(&self, user_agent: &str, path: &str) -> bool {
        let path = &normalize_robots_path(path);
        let mut best_len: Option<usize> = None;
        let mut best_allow = true;
        for group in self.matching_groups(user_agent) {
            for (allow, pattern) in &group.rules {
                if pattern.is_empty() {
                    continue;
                }
                if robots_pattern_matches(&normalize_robots_path(pattern), path) {
                    let len = pattern.len();
                    match best_len {
                        None => {
                            best_len = Some(len);
                            best_allow = *allow;
                        }
                        Some(best) if len > best => {
                            best_len = Some(len);
                            best_allow = *allow;
                        }
                        Some(best) if len == best && *allow => {
                            best_allow = true;
                        }
                        _ => {}
                    }
                }
            }
        }
        best_allow
    }

    /// The crawl delay for `user_agent`, if one is declared.
    pub fn crawl_delay(&self, user_agent: &str) -> Option<Duration> {
        self.matching_groups(user_agent)
            .into_iter()
            .find_map(|g| g.crawl_delay)
            .map(|secs| Duration::from_secs_f64(secs.clamp(0.0, 3600.0)))
    }

    /// Groups that apply to `user_agent`: groups whose agent token
    /// is a prefix of the user-agent string (case-insensitive), or
    /// the `*` groups when no specific group matches. A token is
    /// the product name, so `rupirate-crawler` matches
    /// `rupirate-crawler/0.1`. Only the most specific groups apply:
    /// a group for `rupirate-crawler` beats the `*` group, and a
    /// group for `rupirate-crawler-beta` beats one for
    /// `rupirate-crawler`.
    fn matching_groups(&self, user_agent: &str) -> Vec<&RobotsGroup> {
        let ua = user_agent.to_ascii_lowercase();
        let mut best = 0usize;
        let mut scored: Vec<(usize, &RobotsGroup)> = Vec::new();
        for group in &self.groups {
            let mut specificity: Option<usize> = None;
            for agent in &group.agents {
                if agent == "*" {
                    specificity = Some(specificity.unwrap_or(0));
                } else if ua.starts_with(&agent.to_ascii_lowercase()) {
                    let len = agent.len();
                    specificity = Some(specificity.map_or(len, |s| s.max(len)));
                }
            }
            if let Some(specificity) = specificity {
                best = best.max(specificity);
                scored.push((specificity, group));
            }
        }
        scored
            .into_iter()
            .filter(|(specificity, _)| *specificity == best)
            .map(|(_, group)| group)
            .collect()
    }
}

/// Normalize a robots path/pattern before matching: percent-decode
/// unreserved characters and `/` (`/%70rivate/` is `/private/` to
/// the origin server), collapse repeated slashes, and resolve dot
/// segments. Without this, encoded or doubled-slash spellings of a
/// disallowed path bypass the rule. `*`/`$` pattern characters and
/// other percent-encodings are left intact.
fn normalize_robots_path(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut decoded = String::with_capacity(path.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    if byte.is_ascii_alphanumeric()
                        || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/')
                    {
                        decoded.push(byte as char);
                        i += 3;
                        continue;
                    }
                }
            }
        }
        // Copy one UTF-8 char.
        let ch_len = path[i..].chars().next().map_or(1, char::len_utf8);
        decoded.push_str(&path[i..i + ch_len]);
        i += ch_len;
    }
    // Collapse slashes and resolve `.`/`..` segments (query kept).
    let (path_part, query) = match decoded.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (decoded, None),
    };
    let trailing_slash = path_part.ends_with('/');
    let mut segments: Vec<&str> = Vec::new();
    for segment in path_part.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    let mut out = String::from("/");
    out.push_str(&segments.join("/"));
    if trailing_slash && !segments.is_empty() {
        out.push('/');
    }
    if let Some(query) = query {
        out.push('?');
        out.push_str(&query);
    }
    out
}

/// Match a robots.txt path pattern against a path. `*` matches any
/// run of characters, a trailing `$` anchors the end.
fn robots_pattern_matches(pattern: &str, path: &str) -> bool {
    let anchored = pattern.ends_with('$');
    let pattern = pattern.strip_suffix('$').unwrap_or(pattern);
    let mut rest = path;
    let mut segments = pattern.split('*').peekable();
    let first = segments.next().unwrap_or("");
    if !first.is_empty() {
        if !rest.starts_with(first) {
            return false;
        }
        rest = &rest[first.len()..];
    }
    while let Some(seg) = segments.next() {
        let last = segments.peek().is_none();
        if seg.is_empty() {
            continue;
        }
        if last && anchored {
            // The final segment must end the path; an earlier
            // occurrence does not count (`/*.pdf$` must match
            // `/x.pdf.pdf` via its second `.pdf`).
            return rest.ends_with(seg);
        }
        match rest.find(seg) {
            Some(idx) => {
                rest = &rest[idx + seg.len()..];
            }
            None => return false,
        }
    }
    true
}

/// Does this page say not to follow its links, via a
/// `<meta name="robots" content="...nofollow...">` tag or an
/// `X-Robots-Tag` header containing `nofollow` or `none`?
pub fn page_disallows_following(html: &str, headers: &[(String, String)]) -> bool {
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("x-robots-tag") {
            let lower = value.to_ascii_lowercase();
            if lower
                .split(',')
                .any(|t| matches!(t.trim(), "nofollow" | "none"))
            {
                return true;
            }
        }
    }
    static META: OnceLock<Regex> = OnceLock::new();
    let meta =
        META.get_or_init(|| Regex::new(r"(?is)<meta\b([^>]*)>").expect("meta regex is valid"));
    for cap in meta.captures_iter(html) {
        let attrs = &cap[1];
        let is_robots = attr_value(attrs, "name")
            .map(|n| n.eq_ignore_ascii_case("robots"))
            .unwrap_or(false);
        if !is_robots {
            continue;
        }
        if let Some(content) = attr_value(attrs, "content") {
            let lower = content.to_ascii_lowercase();
            if lower
                .split(',')
                .any(|t| matches!(t.trim(), "nofollow" | "none"))
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
User-agent: Googlebot
Disallow: /nogooglebot/

User-agent: *
Disallow: /private/
Allow: /private/public/
Crawl-delay: 10
";

    #[test]
    fn wildcard_group_blocks_private_paths() {
        let robots = RobotsRules::parse(SAMPLE);
        assert!(!robots.is_allowed("SomeBot", "/private/file.html"));
        assert!(robots.is_allowed("SomeBot", "/public/file.html"));
    }

    #[test]
    fn allow_beats_disallow_when_more_specific() {
        let robots = RobotsRules::parse(SAMPLE);
        assert!(robots.is_allowed("SomeBot", "/private/public/page.html"));
    }

    #[test]
    fn specific_agent_group_is_exclusive() {
        let robots = RobotsRules::parse(SAMPLE);
        assert!(!robots.is_allowed("Googlebot", "/nogooglebot/page.html"));
        assert!(robots.is_allowed("Googlebot", "/private/file.html"));
        assert!(robots.is_allowed("OtherBot", "/nogooglebot/page.html"));
    }

    #[test]
    fn longest_agent_token_wins() {
        let robots = RobotsRules::parse(
            "User-agent: rupirate\nDisallow: /a/\n\nUser-agent: rupirate-crawler\nDisallow: /b/\n\nUser-agent: *\nDisallow: /c/\n",
        );
        // "rupirate-crawler" (16) beats "rupirate" (8) and "*".
        assert!(robots.is_allowed("rupirate-crawler/0.1", "/a/x"));
        assert!(!robots.is_allowed("rupirate-crawler/0.1", "/b/x"));
        assert!(robots.is_allowed("rupirate-crawler/0.1", "/c/x"));
        // A shorter agent falls back to its own group.
        assert!(!robots.is_allowed("rupirate/1.0", "/a/x"));
        assert!(robots.is_allowed("rupirate/1.0", "/b/x"));
    }

    #[test]
    fn agent_token_is_a_prefix_of_the_user_agent() {
        let robots = RobotsRules::parse("User-agent: rupirate-crawler\nDisallow: /private/\n");
        assert!(!robots.is_allowed("rupirate-crawler/0.1", "/private/x"));
        assert!(robots.is_allowed("other-bot/1.0", "/private/x"));
    }

    #[test]
    fn crawl_delay_is_read_in_seconds() {
        let robots = RobotsRules::parse(SAMPLE);
        assert_eq!(robots.crawl_delay("SomeBot"), Some(Duration::from_secs(10)));
        assert_eq!(robots.crawl_delay("Googlebot"), None);
    }

    #[test]
    fn wildcard_and_end_anchor_patterns() {
        let robots = RobotsRules::parse("User-agent: *\nDisallow: /*.pdf$\nDisallow: /tmp/*\n");
        assert!(!robots.is_allowed("*", "/files/doc.pdf"));
        assert!(robots.is_allowed("*", "/files/doc.pdf?page=1"));
        assert!(!robots.is_allowed("*", "/tmp/anything"));
    }

    #[test]
    fn hostile_crawl_delay_never_panics_or_parks_forever() {
        for text in [
            "User-agent: *\nCrawl-delay: -1\n",
            "User-agent: *\nCrawl-delay: inf\n",
            "User-agent: *\nCrawl-delay: NaN\n",
        ] {
            assert_eq!(RobotsRules::parse(text).crawl_delay("Bot"), None, "{text}");
        }
        let huge = RobotsRules::parse("User-agent: *\nCrawl-delay: 999999999\n");
        assert_eq!(huge.crawl_delay("Bot"), Some(Duration::from_secs(3600)));
    }

    #[test]
    fn anchored_pattern_matches_the_last_occurrence() {
        let robots = RobotsRules::parse("User-agent: *\nDisallow: /*.pdf$\n");
        assert!(!robots.is_allowed("Bot", "/x.pdf.pdf"));
        assert!(robots.is_allowed("Bot", "/x.pdfx"));
    }

    #[test]
    fn meta_robots_nofollow_is_detected() {
        assert!(page_disallows_following(
            "<meta name=\"robots\" content=\"noindex, nofollow\">",
            &[]
        ));
        assert!(page_disallows_following(
            "<meta content=\"none\" name=\"robots\">",
            &[]
        ));
        assert!(!page_disallows_following(
            "<meta name=\"robots\" content=\"noindex\">",
            &[]
        ));
        assert!(page_disallows_following(
            "",
            &[("X-Robots-Tag".to_string(), "nofollow".to_string())]
        ));
        assert!(!page_disallows_following(
            "",
            &[("X-Robots-Tag".to_string(), "noindex".to_string())]
        ));
    }
}
