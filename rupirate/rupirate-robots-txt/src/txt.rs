//! Parse robots.txt rules, user-agent groups, crawl delays, and sitemap
//! directives, and decide whether a user agent may fetch a URL.
//!
//! Group selection follows upstream (Spatie `robots-txt`, PHP and Rust):
//! agent names match exactly after trimming and lowercasing, with fallback
//! to the wildcard group. Allow and disallow selection are independent: an
//! exact group without Allow entries still falls back to the wildcard
//! group's Allows, while an exact group without Disallow entries does not
//! fall back to the wildcard group's Disallows. A repeated group for the
//! same agent replaces that agent's earlier rules (its crawl delay is kept
//! unless the new group sets one). [`RobotsTxt::with_partial_matches`]
//! combines every group whose name occurs inside the supplied user agent,
//! plus the wildcard group.

use crate::Error;

/// A specific Disallow entry in a robots.txt document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disallow {
    /// The user-agent group that contains this entry.
    pub user_agent: String,
    /// The literal disallowed path pattern.
    pub base_path: String,
}

/// A single allow/disallow rule.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    /// The path pattern (`*` matches any sequence, `$` anchors the end).
    pattern: String,
    /// `true` for Allow, `false` for Disallow.
    allow: bool,
}

/// One user-agent's rules. There is at most one group per agent string:
/// consecutive `User-agent:` lines for different agents each get their own
/// group, and a repeated group replaces the earlier one.
#[derive(Debug, Clone)]
struct Group {
    /// Lowercased agent name (`"*"` for the wildcard group).
    agent: String,
    /// Rules in the order they appeared.
    rules: Vec<Rule>,
    /// Crawl delay exactly as written (e.g. `"1.5"`), if one was declared.
    delay: Option<String>,
}

/// A parsed robots.txt document.
#[derive(Debug, Clone)]
#[must_use]
pub struct RobotsTxt {
    /// The unmodified source text, as parsed.
    content: String,
    groups: Vec<Group>,
    sitemaps: Vec<String>,
    match_exactly: bool,
    include_global: bool,
}

impl Default for RobotsTxt {
    fn default() -> Self {
        Self {
            content: String::new(),
            groups: Vec::new(),
            sitemaps: Vec::new(),
            match_exactly: true,
            include_global: true,
        }
    }
}

/// Trim surrounding whitespace and lowercase an agent name, the way group
/// selection compares agents.
fn normalize_agent(agent: &str) -> String {
    agent.trim().to_ascii_lowercase()
}

impl RobotsTxt {
    /// Parse robots.txt text. Parsing is lenient: unknown directives and
    /// malformed lines are ignored, and comments (`#` to end of line) are
    /// stripped, matching the PHP package and RFC 9309.
    ///
    /// A directive without a colon (`User-agent *`, `Disallow /admin`) is
    /// accepted, matching upstream. An empty `User-agent:` line creates no
    /// group.
    pub fn parse(text: &str) -> Self {
        Self::new(text)
    }

    /// Parse robots.txt content without accessing the network or filesystem.
    pub fn new(content: impl Into<String>) -> Self {
        let content = content.into();
        let mut robots = RobotsTxt {
            content: content.clone(),
            ..Default::default()
        };

        // Indices of the groups the next rule lines belong to, and the
        // groups the next crawl-delay line belongs to. They differ because
        // a `User-agent:` line after a rule starts a new rule list, while
        // a `User-agent:` line after only a crawl delay extends the list
        // (upstream PHP and Rust behaviour).
        let mut agents: Vec<usize> = Vec::new();
        let mut delay_agents: Vec<usize> = Vec::new();
        let mut seen_rule = false;
        let mut agent_list = false;

        for raw_line in content.lines() {
            let line = match raw_line.find('#') {
                Some(idx) => &raw_line[..idx],
                None => raw_line,
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = split_directive(line);
            match key.as_str() {
                "user-agent" => {
                    let agent = value.to_ascii_lowercase();
                    if agent.is_empty() {
                        continue;
                    }
                    if seen_rule {
                        agents.clear();
                        seen_rule = false;
                    }
                    if !agent_list {
                        delay_agents.clear();
                        agent_list = true;
                    }
                    let index = match robots.groups.iter().position(|g| g.agent == agent) {
                        Some(index) => {
                            // A repeated group replaces the agent's rules.
                            robots.groups[index].rules.clear();
                            index
                        }
                        None => {
                            robots.groups.push(Group {
                                agent,
                                rules: Vec::new(),
                                delay: None,
                            });
                            robots.groups.len() - 1
                        }
                    };
                    agents.push(index);
                    delay_agents.push(index);
                }
                "allow" | "disallow" => {
                    if agents.is_empty() {
                        continue;
                    }
                    // An empty Disallow means "allow everything"; it adds
                    // no restriction, so record nothing.
                    if value.is_empty() {
                        seen_rule = true;
                        agent_list = false;
                        continue;
                    }
                    seen_rule = true;
                    agent_list = false;
                    for &index in &agents {
                        let rule = Rule {
                            pattern: value.to_string(),
                            allow: key == "allow",
                        };
                        if !robots.groups[index].rules.contains(&rule) {
                            robots.groups[index].rules.push(rule);
                        }
                    }
                }
                "crawl-delay" => {
                    agent_list = false;
                    if value.is_empty() {
                        continue;
                    }
                    for &index in &delay_agents {
                        robots.groups[index].delay = Some(value.to_string());
                    }
                }
                "sitemap" => {
                    agent_list = false;
                    if !value.is_empty() && !robots.sitemaps.iter().any(|s| s == value) {
                        robots.sitemaps.push(value.to_string());
                    }
                }
                _ => {
                    agent_list = false;
                }
            }
        }
        robots
    }

    /// Parse literal content. Use [`RobotsTxt::read_from`] to load a file
    /// or URL instead.
    pub fn create(content: impl Into<String>) -> Self {
        Self::new(content)
    }

    /// Read a local file or HTTP(S) URL, allowing everything if reading
    /// fails.
    pub fn read_from(source: &str) -> Self {
        Self::try_read_from(source).unwrap_or_else(|_| Self::new(""))
    }

    /// Read a local file or HTTP(S) URL without silently allowing on
    /// failure.
    ///
    /// # Errors
    ///
    /// Returns an error if the file or HTTP response cannot be read, or
    /// the source exceeds [`crate::MAX_SOURCE_BYTES`] bytes.
    pub fn try_read_from(source: &str) -> Result<Self, Error> {
        Ok(Self::new(
            crate::read_source(source, "rupirate-robots-txt")?.0,
        ))
    }

    /// Return the unmodified source content.
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Exclude the wildcard user-agent group from rule selection and crawl
    /// delays.
    pub fn ignore_global_group(mut self) -> Self {
        self.include_global = false;
        self
    }

    /// Include the wildcard user-agent group (the default).
    pub fn include_global_group(mut self) -> Self {
        self.include_global = true;
        self
    }

    /// Combine groups whose names occur within the supplied user agent,
    /// plus the wildcard group.
    pub fn with_partial_matches(mut self) -> Self {
        self.match_exactly = false;
        self
    }

    /// Select exact, case-insensitive user-agent names with wildcard
    /// fallback (the default).
    pub fn exact_matches_only(mut self) -> Self {
        self.match_exactly = true;
        self
    }

    /// Whether the wildcard user agent may fetch `url` (a path such as
    /// `/admin` or a full URL such as `https://example.com/admin`).
    pub fn allows(&self, url: &str) -> bool {
        self.allows_for(url, "*")
    }

    /// Whether `user_agent` may fetch `url`, a path or a full URL.
    /// The query string is part of the match (even an empty `?`); the
    /// fragment is ignored; a URL without a path is checked as `/`.
    /// Paths are case-sensitive and percent escapes are kept as written.
    pub fn allows_for(&self, url: &str, user_agent: &str) -> bool {
        let agent = normalize_agent(user_agent);
        let uri = request_uri(url);
        let allows = self.selected_rules(&agent, true);
        // An Allow rule that equals the request URI exactly short-circuits
        // the decision, even against a longer Disallow rule.
        if allows.iter().any(|rule| *rule == uri) {
            return true;
        }
        let denied = self
            .selected_rules(&agent, false)
            .iter()
            .filter(|rule| path_matches(&uri, rule))
            .map(|rule| rule.len())
            .max()
            .unwrap_or(0);
        if denied == 0 {
            return true;
        }
        let allowed = allows
            .iter()
            .filter(|rule| path_matches(&uri, rule))
            .map(|rule| rule.len())
            .max()
            .unwrap_or(0);
        // The longest matching rule wins; on a tie the allow rule wins
        // (RFC 9309, section 2.2.2). Pattern weights count bytes,
        // including `*` and `$`.
        allowed > 0 && allowed >= denied
    }

    /// Is `user_agent` allowed to fetch `url`? Accepts a path
    /// (`/search?q=x`) or a full URL, like [`RobotsTxt::allows_for`].
    pub fn is_allowed(&self, user_agent: &str, url: &str) -> bool {
        self.allows_for(url, user_agent)
    }

    /// Return `None` for an allowed path, otherwise the disallow rules
    /// behind the decision, specific group first, as literal prefix
    /// matches. A denial caused only by a wildcard pattern (e.g.
    /// `/*.pdf$`) can return `Some` with an empty list; use
    /// [`RobotsTxt::allows_for`] for the decision itself.
    pub fn why_disallows(&self, url: &str, user_agent: &str) -> Option<Vec<Disallow>> {
        if self.allows_for(url, user_agent) {
            return None;
        }
        let uri = request_uri(url);
        let agent = normalize_agent(user_agent);
        let mut reasons = Vec::new();
        let mut names: Vec<&str> = vec![agent.as_str()];
        if agent != "*" {
            names.push("*");
        }
        for name in names {
            if let Some(group) = self.groups.iter().find(|g| g.agent == name) {
                for rule in group.rules.iter().filter(|r| !r.allow) {
                    if uri.starts_with(&rule.pattern) {
                        reasons.push(Disallow {
                            user_agent: name.to_owned(),
                            base_path: rule.pattern.clone(),
                        });
                    }
                }
            }
        }
        Some(reasons)
    }

    /// The wildcard group's crawl delay, as written rather than rounded
    /// to whole seconds.
    pub fn crawl_delay(&self) -> Option<&str> {
        self.crawl_delay_for("*")
    }

    /// A case-insensitive exact user-agent crawl delay, with wildcard
    /// fallback. Partial rule matching does not affect crawl-delay
    /// selection.
    pub fn crawl_delay_for(&self, user_agent: &str) -> Option<&str> {
        let agent = normalize_agent(user_agent);
        self.groups
            .iter()
            .filter(|g| self.include_global || g.agent != "*")
            .find(|g| g.agent == agent && g.delay.is_some())
            .or_else(|| {
                self.groups
                    .iter()
                    .find(|g| self.include_global && g.agent == "*" && g.delay.is_some())
            })
            .and_then(|g| g.delay.as_deref())
    }

    /// All sitemap URLs declared in the document.
    pub fn sitemaps(&self) -> &[String] {
        &self.sitemaps
    }

    /// Serialize the document back to robots.txt text. Groups are written
    /// one per agent, rules in their original order, sitemaps last.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for group in &self.groups {
            out.push_str(&format!("User-agent: {}\n", group.agent));
            if let Some(delay) = &group.delay {
                out.push_str(&format!("Crawl-delay: {delay}\n"));
            }
            for rule in &group.rules {
                let directive = if rule.allow { "Allow" } else { "Disallow" };
                out.push_str(&format!("{directive}: {}\n", rule.pattern));
            }
            out.push('\n');
        }
        for sitemap in &self.sitemaps {
            out.push_str(&format!("Sitemap: {sitemap}\n"));
        }
        out
    }

    /// The rules of the given kind that govern `agent` (already
    /// lowercased), honouring exact/partial matching, the global-group
    /// flag, and the independent allow/disallow selection: an exact group
    /// without Allow entries falls back to the wildcard group's Allows,
    /// while an exact group without Disallow entries does not fall back.
    fn selected_rules(&self, agent: &str, allow: bool) -> Vec<&str> {
        let mut candidates: Vec<&Group> = self
            .groups
            .iter()
            .filter(|g| self.include_global || g.agent != "*")
            .filter(|g| !allow || g.rules.iter().any(|r| r.allow))
            .collect();
        if self.match_exactly {
            if let Some(group) = candidates.iter().find(|g| g.agent == agent) {
                return rules_of_kind(group, allow);
            }
            if let Some(group) = candidates.iter().find(|g| g.agent == "*") {
                return rules_of_kind(group, allow);
            }
            Vec::new()
        } else {
            candidates.retain(|g| {
                !g.agent.is_empty() && (g.agent == "*" || agent.contains(g.agent.as_str()))
            });
            candidates
                .iter()
                .flat_map(|g| rules_of_kind(g, allow))
                .collect()
        }
    }
}

/// The patterns of one kind from one group, in original order.
fn rules_of_kind(group: &Group, allow: bool) -> Vec<&str> {
    group
        .rules
        .iter()
        .filter(|r| r.allow == allow)
        .map(|r| r.pattern.as_str())
        .collect()
}

/// Split a robots.txt line into a lowercased directive key and a trimmed
/// value. `Disallow: /admin` and `Disallow /admin` are both accepted;
/// the value keeps its original case (paths are case-sensitive).
fn split_directive(line: &str) -> (String, &str) {
    if let Some((key, value)) = line.split_once(':') {
        return (key.trim().to_ascii_lowercase(), value.trim());
    }
    match line.split_once([' ', '\t']) {
        Some((key, value)) => (key.trim().to_ascii_lowercase(), value.trim()),
        None => (line.to_ascii_lowercase(), ""),
    }
}

/// Reduce a path or full URL to the request URI used for matching: the
/// path plus query string, with the fragment removed and an empty path
/// becoming `/`, as an HTTP request target requires.
fn request_uri(url: &str) -> std::borrow::Cow<'_, str> {
    let without_fragment = url.split('#').next().unwrap_or_default();
    let path = without_fragment
        .split_once(':')
        .filter(|(scheme, _)| {
            !scheme.is_empty()
                && scheme
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
        })
        .map_or(without_fragment, |(_, rest)| rest);
    if let Some(rest) = path.strip_prefix("//") {
        let path = rest
            .find(['/', '?'])
            .map(|index| &rest[index..])
            .unwrap_or("/");
        return if path.starts_with('?') {
            std::borrow::Cow::Owned(format!("/{path}"))
        } else {
            std::borrow::Cow::Borrowed(path)
        };
    }
    std::borrow::Cow::Borrowed(path)
}

/// Match a robots.txt path pattern against a path. `*` matches any run of
/// characters except a newline, a trailing `$` anchors the end.
fn path_matches(path: &str, rule: &str) -> bool {
    if rule.is_empty() {
        return false;
    }
    let anchored = rule.ends_with('$');
    let pattern = if anchored {
        &rule[..rule.len() - 1]
    } else {
        rule
    }
    .as_bytes();
    let path = path.as_bytes();
    let (mut p, mut s) = (0, 0);
    let mut star = None;
    let mut retry = 0;
    loop {
        if p == pattern.len() && (!anchored || s == path.len()) {
            return true;
        }
        if pattern.get(p) == Some(&b'*') {
            star = Some(p);
            p += 1;
            retry = s;
        } else if s < path.len() && pattern.get(p) == Some(&path[s]) {
            p += 1;
            s += 1;
        } else if let Some(index) = star.filter(|_| retry < path.len() && path[retry] != b'\n') {
            retry += 1;
            s = retry;
            p = index + 1;
        } else {
            // PCRE's `$` also matches immediately before a final newline.
            return anchored && p == pattern.len() && &path[s..] == b"\n";
        }
    }
}

/// Builder for generating a robots.txt document.
#[derive(Debug, Default)]
pub struct RobotsTxtBuilder {
    groups: Vec<Group>,
    sitemaps: Vec<String>,
}

/// Reject values that would break the generated document: a newline or
/// carriage return smuggles a fake directive line into the output.
fn check_value(kind: &str, value: &str) {
    assert!(
        !value.contains(['\n', '\r']),
        "{kind} must not contain a newline or carriage return: {value:?}"
    );
}

impl RobotsTxtBuilder {
    /// Start a new empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a rule group for `agent` (e.g. `"*"` or `"Googlebot"`).
    /// Calling this twice for the same agent adds to the one group.
    ///
    /// # Panics
    ///
    /// Panics if the agent is empty or contains a newline or carriage
    /// return.
    pub fn group(mut self, agent: impl Into<String>) -> GroupBuilder {
        let agent = agent.into();
        check_value("user-agent", &agent);
        assert!(!agent.trim().is_empty(), "user-agent must not be empty");
        let lower = agent.to_ascii_lowercase();
        let index = match self.groups.iter().position(|g| g.agent == lower) {
            Some(index) => index,
            None => {
                self.groups.push(Group {
                    agent: lower,
                    rules: Vec::new(),
                    delay: None,
                });
                self.groups.len() - 1
            }
        };
        GroupBuilder {
            builder: self,
            index,
        }
    }

    /// Add a sitemap URL to the document.
    ///
    /// # Panics
    ///
    /// Panics if the URL contains a newline or carriage return.
    pub fn sitemap(mut self, url: impl Into<String>) -> Self {
        let url = url.into();
        check_value("sitemap URL", &url);
        if !self.sitemaps.contains(&url) {
            self.sitemaps.push(url);
        }
        self
    }

    /// Render the document.
    pub fn build(self) -> String {
        RobotsTxt {
            content: String::new(),
            groups: self.groups,
            sitemaps: self.sitemaps,
            match_exactly: true,
            include_global: true,
        }
        .to_text()
    }
}

/// A group under construction; call `.done()` to return to the document
/// builder (or add another group).
pub struct GroupBuilder {
    builder: RobotsTxtBuilder,
    index: usize,
}

impl GroupBuilder {
    /// Add a `Disallow` rule to this group.
    ///
    /// # Panics
    ///
    /// Panics if the pattern contains a newline or carriage return.
    pub fn disallow(mut self, pattern: impl Into<String>) -> Self {
        let pattern = pattern.into();
        check_value("disallow pattern", &pattern);
        self.builder.groups[self.index].rules.push(Rule {
            pattern,
            allow: false,
        });
        self
    }

    /// Add an `Allow` rule to this group.
    ///
    /// # Panics
    ///
    /// Panics if the pattern contains a newline or carriage return.
    pub fn allow(mut self, pattern: impl Into<String>) -> Self {
        let pattern = pattern.into();
        check_value("allow pattern", &pattern);
        self.builder.groups[self.index].rules.push(Rule {
            pattern,
            allow: true,
        });
        self
    }

    /// Set the `Crawl-delay` for this group (seconds).
    ///
    /// # Panics
    ///
    /// Panics if the delay is not finite.
    pub fn crawl_delay(mut self, seconds: f64) -> Self {
        assert!(seconds.is_finite(), "crawl delay must be finite");
        self.builder.groups[self.index].delay = Some(seconds.to_string());
        self
    }

    /// Finish this group and return to the document builder.
    pub fn done(self) -> RobotsTxtBuilder {
        self.builder
    }

    /// Finish this group and render the document.
    pub fn build(self) -> String {
        self.builder.build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SAMPLE: &str = "\
User-agent: Googlebot
Disallow: /nogooglebot/

User-agent: *
Disallow: /private/
Allow: /private/public/
Crawl-delay: 10

Sitemap: https://example.com/sitemap.xml
";

    #[test]
    fn wildcard_disallow_blocks_private_paths() {
        let robots = RobotsTxt::parse(SAMPLE);
        assert!(!robots.is_allowed("SomeBot", "/private/file.html"));
        assert!(robots.is_allowed("SomeBot", "/public/file.html"));
    }

    #[test]
    fn allow_beats_disallow_when_more_specific() {
        let robots = RobotsTxt::parse(SAMPLE);
        assert!(robots.is_allowed("SomeBot", "/private/public/page.html"));
    }

    #[test]
    fn specific_agent_group_applies_to_that_agent_only() {
        let robots = RobotsTxt::parse(SAMPLE);
        assert!(!robots.is_allowed("Googlebot", "/nogooglebot/page.html"));
        // Googlebot has its own group, so the `*` Disallow:/private/ does
        // not apply (RFC 9309 exclusive most-specific match).
        assert!(robots.is_allowed("Googlebot", "/private/file.html"));
        assert!(robots.is_allowed("OtherBot", "/nogooglebot/page.html"));
        assert!(!robots.is_allowed("OtherBot", "/private/file.html"));
    }

    #[test]
    fn exact_group_without_allows_falls_back_to_wildcard_allows() {
        let robots = RobotsTxt::parse(
            "User-agent: Googlebot\nDisallow: /admin\n\nUser-agent: *\nAllow: /admin/public\nDisallow: /private\n",
        );
        // The wildcard Allow (14 bytes) beats the exact Disallow (6 bytes).
        assert!(robots.is_allowed("Googlebot", "/admin/public/page.html"));
        // But the exact group's Disallow still blocks the rest of /admin.
        assert!(!robots.is_allowed("Googlebot", "/admin/other"));
        // And an exact group without Disallows does NOT fall back: the
        // wildcard Disallow /private is ignored for Googlebot.
        assert!(robots.is_allowed("Googlebot", "/private/page.html"));
    }

    #[test]
    fn crawl_delay_and_sitemaps_are_read() {
        let robots = RobotsTxt::parse(SAMPLE);
        assert_eq!(robots.crawl_delay(), Some("10"));
        assert_eq!(robots.crawl_delay_for("*"), Some("10"));
        // Googlebot's own group has no delay, so the wildcard delay applies.
        assert_eq!(robots.crawl_delay_for("Googlebot"), Some("10"));
        assert_eq!(
            robots.sitemaps(),
            ["https://example.com/sitemap.xml".to_string()]
        );
    }

    #[test]
    fn empty_disallow_means_allow_everything() {
        let robots = RobotsTxt::parse("User-agent: *\nDisallow:\n");
        assert!(robots.is_allowed("*", "/anything"));
    }

    #[test]
    fn wildcard_and_end_anchor_patterns_match() {
        let robots = RobotsTxt::parse("User-agent: *\nDisallow: /*.pdf$\nDisallow: /tmp/*\n");
        assert!(!robots.is_allowed("*", "/files/doc.pdf"));
        assert!(robots.is_allowed("*", "/files/doc.pdf?page=1"));
        assert!(!robots.is_allowed("*", "/tmp/anything"));
    }

    #[test]
    fn anchored_pattern_backtracks_over_repeated_segments() {
        // The star must be able to consume "XbY" so the final "b" anchors.
        let robots = RobotsTxt::parse("User-agent: *\nDisallow: /a*b$\n");
        assert!(!robots.is_allowed("*", "/aXbYb"));
        assert!(robots.is_allowed("*", "/aXbY"));
        // A star never crosses a newline.
        assert!(robots.is_allowed("*", "/a\nb"));
    }

    #[test]
    fn repeated_group_replaces_earlier_rules_but_keeps_delay() {
        let robots = RobotsTxt::parse(
            "User-agent: *\nDisallow: /a\nCrawl-delay: 5\n\nUser-agent: *\nDisallow: /b\n",
        );
        assert!(robots.is_allowed("*", "/a/page"));
        assert!(!robots.is_allowed("*", "/b/page"));
        assert_eq!(robots.crawl_delay(), Some("5"));
    }

    #[test]
    fn user_agent_after_only_a_crawl_delay_extends_the_group() {
        // Upstream behaviour: only an Allow/Disallow line ends the
        // user-agent list, so /b lands in both the * and Googlebot groups.
        let robots = RobotsTxt::parse(
            "User-agent: *\nCrawl-delay: 10\n\nUser-agent: Googlebot\nDisallow: /b\n",
        );
        assert!(!robots.is_allowed("OtherBot", "/b/page"));
        assert!(!robots.is_allowed("Googlebot", "/b/page"));
    }

    #[test]
    fn full_urls_fragments_and_empty_paths() {
        let robots = RobotsTxt::parse("User-agent: *\nDisallow: /private/\n");
        assert!(!robots.allows("https://example.com/private/f"));
        assert!(!robots.allows("https://example.com/private/f#section"));
        assert!(robots.allows("https://example.com/public/f"));
        assert!(!robots.allows("https://example.com/private/f?x=1#y"));
        // A URL without a path is checked as "/".
        let root = RobotsTxt::parse("User-agent: *\nDisallow: /$\n");
        assert!(!root.allows("https://example.com"));
        assert!(root.allows("https://example.com/articles"));
        // An empty query string is part of the match.
        let query = RobotsTxt::parse("User-agent: *\nDisallow: /search?$\n");
        assert!(!query.allows("/search?"));
        assert!(query.allows("/search?q=x"));
        // Query strings in general.
        let with_query = RobotsTxt::parse("User-agent: *\nDisallow: /*?sort=\n");
        assert!(!with_query.allows("/items?sort=price"));
        assert!(with_query.allows("/items"));
    }

    #[test]
    fn directives_without_colons_are_accepted() {
        let robots = RobotsTxt::parse("User-agent *\nDisallow /admin\n");
        assert!(!robots.is_allowed("*", "/admin/page"));
    }

    #[test]
    fn inline_comments_are_stripped() {
        let robots = RobotsTxt::parse("User-agent: * # everyone\nDisallow: /admin # keep out\n");
        assert!(!robots.is_allowed("*", "/admin/page"));
        // Prefix matching: /admin also blocks /adminx.
        assert!(!robots.is_allowed("*", "/adminx"));
        assert!(robots.is_allowed("*", "/public"));
    }

    #[test]
    fn why_disallows_reports_reasons() {
        let robots = RobotsTxt::parse(
            "User-agent: Googlebot\nDisallow: /admin\n\nUser-agent: *\nDisallow: /admin/page\n",
        );
        assert_eq!(robots.why_disallows("/public", "Googlebot"), None);
        assert_eq!(
            robots.why_disallows("/admin/other", "Googlebot"),
            Some(vec![Disallow {
                user_agent: "googlebot".to_string(),
                base_path: "/admin".to_string(),
            }])
        );
        // Both groups are listed when both have a matching literal prefix,
        // specific group first.
        assert_eq!(
            robots.why_disallows("/admin/page", "Googlebot"),
            Some(vec![
                Disallow {
                    user_agent: "googlebot".to_string(),
                    base_path: "/admin".to_string(),
                },
                Disallow {
                    user_agent: "*".to_string(),
                    base_path: "/admin/page".to_string(),
                },
            ])
        );
        // A path the wildcard group would deny but Googlebot's own group
        // allows is allowed: wildcard rules do not govern Googlebot.
        let robots = RobotsTxt::parse(
            "User-agent: Googlebot\nDisallow: /admin\n\nUser-agent: *\nDisallow: /private/\n",
        );
        assert_eq!(robots.why_disallows("/private/page", "Googlebot"), None);
        // A wildcard-pattern denial has no literal-prefix reason.
        let wild = RobotsTxt::parse("User-agent: *\nDisallow: /*.pdf$\n");
        assert_eq!(wild.why_disallows("/files/doc.pdf", "*"), Some(vec![]));
    }

    #[test]
    fn partial_matches_combine_groups() {
        let robots = RobotsTxt::parse(
            "User-agent: UserAgent007\nDisallow: /secret\n\nUser-agent: *\nDisallow: /private\n",
        )
        .with_partial_matches();
        assert!(!robots.is_allowed("Mozilla/5.0 (compatible; UserAgent007/1.1)", "/secret"));
        assert!(!robots.is_allowed("Mozilla/5.0 (compatible; UserAgent007/1.1)", "/private"));
        assert!(robots.is_allowed("OtherBot", "/secret"));
        // Partial matching does not change crawl-delay selection.
        assert_eq!(robots.crawl_delay_for("UserAgent007"), None);
    }

    #[test]
    fn ignore_global_group_excludes_wildcard_rules_and_delays() {
        let robots = RobotsTxt::parse(
            "User-agent: Googlebot\nDisallow: /x\n\nUser-agent: *\nDisallow: /private\nCrawl-delay: 10\n",
        )
        .ignore_global_group();
        assert!(robots.is_allowed("Googlebot", "/private/page"));
        assert!(!robots.is_allowed("Googlebot", "/x/page"));
        assert_eq!(robots.crawl_delay_for("Googlebot"), None);
        assert_eq!(robots.clone().ignore_global_group().crawl_delay(), None);
        assert_eq!(
            robots.clone().include_global_group().crawl_delay(),
            Some("10")
        );
    }

    #[test]
    fn builder_round_trips_through_parser() {
        let text = RobotsTxtBuilder::new()
            .group("*")
            .disallow("/admin/")
            .allow("/admin/login")
            .crawl_delay(10.0)
            .done()
            .sitemap("https://example.com/sitemap.xml")
            .build();
        let robots = RobotsTxt::parse(&text);
        assert!(!robots.is_allowed("*", "/admin/dashboard"));
        assert!(robots.is_allowed("*", "/admin/login"));
        assert_eq!(robots.sitemaps().len(), 1);
        assert_eq!(robots.crawl_delay(), Some("10"));
    }

    #[test]
    fn builder_reuses_a_group_for_the_same_agent() {
        let text = RobotsTxtBuilder::new()
            .group("*")
            .disallow("/a")
            .done()
            .group("*")
            .disallow("/b")
            .done()
            .build();
        let robots = RobotsTxt::parse(&text);
        assert!(!robots.is_allowed("*", "/a"));
        assert!(!robots.is_allowed("*", "/b"));
        // One group only: re-parsing the output keeps both rules.
        assert_eq!(text.matches("User-agent:").count(), 1);
    }

    #[test]
    #[should_panic(expected = "must not contain a newline")]
    fn builder_rejects_newline_in_pattern() {
        let _ = RobotsTxtBuilder::new()
            .group("*")
            .disallow("/a\nDisallow: /b")
            .build();
    }

    #[test]
    #[should_panic(expected = "must be finite")]
    fn builder_rejects_non_finite_crawl_delay() {
        let _ = RobotsTxtBuilder::new()
            .group("*")
            .crawl_delay(f64::NAN)
            .build();
    }

    proptest! {
        #[test]
        fn fuzz_parse_never_panics_and_round_trips(s in ".*") {
            let robots = RobotsTxt::parse(&s);
            // Querying must never panic on any input.
            let _ = robots.is_allowed("*", "/x");
            let _ = robots.is_allowed("Googlebot", "/admin");
            let _ = robots.crawl_delay_for("*");
            let _ = robots.sitemaps();
            let _ = robots.why_disallows("/x", "*");
            // Generated text re-parses to the same decisions.
            let text = robots.to_text();
            let reparsed = RobotsTxt::parse(&text);
            prop_assert_eq!(robots.is_allowed("*", "/x"), reparsed.is_allowed("*", "/x"));
            prop_assert_eq!(robots.is_allowed("*", "/admin"), reparsed.is_allowed("*", "/admin"));
            prop_assert_eq!(robots.crawl_delay_for("*"), reparsed.crawl_delay_for("*"));
            prop_assert_eq!(robots.sitemaps(), reparsed.sitemaps());
        }

        #[test]
        fn fuzz_allows_matches_reference_implementation(
            pattern in "[a-z/*$.]{0,12}",
            path in "/[a-z/?=&]{0,12}",
        ) {
            // The backtracking matcher must agree with a simple reference:
            // translate the pattern to segments and check them in order,
            // with the final segment anchored when the pattern ends in $.
            let robots = RobotsTxt::parse(&format!("User-agent: *\nDisallow: {pattern}\n"));
            // `allows_for` normalizes the input to a request URI first
            // (a leading `//` is an authority, an empty path is `/`),
            // so the reference is checked against the same value.
            let uri = request_uri(&path);
            let expected = reference_matches(&pattern, &uri);
            prop_assert_eq!(robots.is_allowed("*", &path), !expected);
        }
    }

    /// Straightforward glob check used only by the fuzz test: split the
    /// pattern on `*`, require the pieces in order, and for an anchored
    /// pattern require nothing to be left after the last piece. A `*`
    /// before a piece may consume any newline-free run; the first piece
    /// has no `*` before it and must be a prefix.
    fn reference_matches(pattern: &str, path: &str) -> bool {
        if pattern.is_empty() {
            return false;
        }
        let anchored = pattern.ends_with('$');
        let pattern = pattern.strip_suffix('$').unwrap_or(pattern);
        let segments: Vec<&str> = pattern.split('*').collect();
        fn go(segments: &[&str], path: &str, anchored: bool, star_before: bool) -> bool {
            if segments.is_empty() {
                // The last literal piece was matched with no `*` after it.
                return !anchored || path.is_empty();
            }
            let (first, rest) = (&segments[0], &segments[1..]);
            if star_before {
                // A `*` precedes this piece: try every newline-free cut.
                for cut in 0..=path.len() {
                    if !path.is_char_boundary(cut) || path[..cut].contains('\n') {
                        continue;
                    }
                    if let Some(after) = path[cut..].strip_prefix(first) {
                        if go(rest, after, anchored, true) {
                            return true;
                        }
                    }
                }
                false
            } else if let Some(after) = path.strip_prefix(first) {
                go(rest, after, anchored, true)
            } else {
                false
            }
        }
        go(&segments, path, anchored, false)
    }
}
