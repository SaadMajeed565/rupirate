//! Robots exclusion: parse `robots.txt` and honour `nofollow`.
//!
//! A compact parser vendored into the crate so the crawler stays
//! standalone publishable; the same rules live in the workspace sibling
//! `rupirate-crawler` (and in `rupirate-robots-txt`, which is not
//! published yet). Semantics follow RFC 9309 as commonly implemented:
//! rules are grouped by user-agent, the most specific matching group
//! wins, the longest matching rule wins, `Allow` beats `Disallow` on a
//! tie, and no matching rule means allowed.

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
        // Bound hostile robots.txt: parse at most 512 KiB and
        // 10,000 rules, so is_allowed stays cheap per URL.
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
                        // Hostile robots.txt must not panic the
                        // crawler (Duration::from_secs_f64 panics on
                        // negative/infinite/huge) or park it for
                        // geological time: finite, non-negative,
                        // capped at 1h.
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

    /// The crawl delay for `user_agent`, if one is declared. Parsed
    /// for inspection; the concurrent crawler does not sleep to honour
    /// it (see the crate limitations).
    pub fn crawl_delay(&self, user_agent: &str) -> Option<Duration> {
        self.matching_groups(user_agent)
            .into_iter()
            .find_map(|g| g.crawl_delay)
            .map(|secs| Duration::from_secs_f64(secs.clamp(0.0, 3600.0)))
    }

    /// Groups that apply to `user_agent`: groups whose agent token
    /// is a prefix of the user-agent string (case-insensitive), or
    /// the `*` groups when no specific group matches. Only the most
    /// specific groups apply: a group for `rupirate-sitemap` beats
    /// the `*` group, and a longer token beats a shorter one.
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
    // Browsers treat backslash as a path separator and strip
    // tab/CR/LF from URLs; match on that form or `/\private` and
    // `/pri\tvate` evade `Disallow: /private`.
    let cleaned: String = path
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .map(|c| if c == '\\' { '/' } else { c })
        .collect();
    let path = cleaned.as_str();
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
            // Final segment must end the path; an earlier
            // occurrence does not count (`/*.pdf$` matches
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
    for tag in meta_tags(html) {
        if attr_value(&tag, "name").is_some_and(|n| n.eq_ignore_ascii_case("robots")) {
            if let Some(content) = attr_value(&tag, "content") {
                let lower = content.to_ascii_lowercase();
                if lower
                    .split(',')
                    .any(|t| matches!(t.trim(), "nofollow" | "none"))
                {
                    return true;
                }
            }
        }
    }
    false
}

/// The `<base href="...">` of a page, if one is declared. Relative
/// links resolve against it instead of the page URL.
pub fn base_href(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(pos) = lower[search_from..].find("<base") {
        let start = search_from + pos;
        let after = &html[start + 5..];
        // `<base` must be followed by whitespace, `>`, or `/`, so
        // `<basefoo>` is not a base element.
        if let Some(c) = after.chars().next() {
            if !(c.is_whitespace() || c == '>' || c == '/') {
                search_from = start + 5;
                continue;
            }
        }
        let tag_end = html[start..].find('>')? + start;
        let tag = &html[start..tag_end];
        if let Some(href) = attr_value(tag, "href") {
            if !href.is_empty() {
                return Some(href);
            }
        }
        search_from = tag_end + 1;
    }
    None
}

/// The raw `<meta ...>` tags of a page (attribute text only).
fn meta_tags(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut tags = Vec::new();
    let mut search_from = 0;
    while let Some(pos) = lower[search_from..].find("<meta") {
        let start = search_from + pos;
        let after = &html[start + 5..];
        if let Some(c) = after.chars().next() {
            if !(c.is_whitespace() || c == '>' || c == '/') {
                search_from = start + 5;
                continue;
            }
        }
        let Some(tag_end) = html[start..].find('>') else {
            break;
        };
        tags.push(html[start..start + tag_end].to_string());
        search_from = start + tag_end + 1;
    }
    tags
}

/// The value of attribute `name` (case-insensitive) in a tag's
/// attribute text, or `None`. Handles quoted and unquoted values.
pub fn attr_value(tag: &str, name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let lower = tag.to_ascii_lowercase();
    let mut i = 0;
    while i + name.len() <= lower.len() {
        if lower.is_char_boundary(i)
            && lower[i..].starts_with(&name.to_ascii_lowercase())
            && (i == 0
                || (!bytes[i - 1].is_ascii_alphanumeric()
                    && bytes[i - 1] != b'-'
                    && bytes[i - 1] != b'_'))
        {
            let mut j = i + name.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() {
                    if bytes[j] == b'"' || bytes[j] == b'\'' {
                        let quote = bytes[j];
                        let start = j + 1;
                        let mut end = start;
                        while end < bytes.len() && bytes[end] != quote {
                            end += 1;
                        }
                        return Some(tag[start..end].to_string());
                    }
                    let start = j;
                    let mut end = start;
                    while end < bytes.len()
                        && !bytes[end].is_ascii_whitespace()
                        && bytes[end] != b'>'
                    {
                        end += 1;
                    }
                    return Some(tag[start..end].to_string());
                }
            }
        }
        i += 1;
    }
    None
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
    fn wildcard_and_end_anchor_patterns() {
        let robots = RobotsRules::parse("User-agent: *\nDisallow: /*.pdf$\nDisallow: /tmp/*\n");
        assert!(!robots.is_allowed("*", "/files/doc.pdf"));
        assert!(robots.is_allowed("*", "/files/doc.pdf?page=1"));
        assert!(!robots.is_allowed("*", "/tmp/anything"));
    }

    #[test]
    fn crawl_delay_is_read() {
        let robots = RobotsRules::parse(SAMPLE);
        assert_eq!(robots.crawl_delay("SomeBot"), Some(Duration::from_secs(10)));
        assert_eq!(robots.crawl_delay("Googlebot"), None);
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

    #[test]
    fn base_href_is_found() {
        assert_eq!(
            base_href("<head><base href=\"https://example.com/root/\"/></head>"),
            Some("https://example.com/root/".to_string())
        );
        assert_eq!(base_href("<p>no base here</p>"), None);
        assert_eq!(base_href("<basefoo href=\"/x\">"), None);
    }
}
