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

use std::collections::{HashMap, HashSet};

use crate::Error;

/// A specific Disallow entry in a robots.txt document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disallow {
    /// The user-agent group that contains this entry.
    pub user_agent: String,
    /// The literal disallowed path pattern.
    pub base_path: String,
}

/// Whether a [`Rule`] allows or disallows fetching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleKind {
    /// An `Allow:` rule.
    Allow,
    /// A `Disallow:` rule.
    Disallow,
}

impl RuleKind {
    /// The directive name as written in a document (`"Allow"`/`"Disallow"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            RuleKind::Allow => "Allow",
            RuleKind::Disallow => "Disallow",
        }
    }
}
impl std::fmt::Display for RuleKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One allow/disallow rule from a group, as a public snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// Whether this rule allows or disallows.
    pub kind: RuleKind,
    /// The path pattern (`*` matches any sequence, `$` anchors the end).
    pub pattern: String,
}
impl Rule {
    /// `true` for an `Allow:` rule.
    pub fn is_allow(&self) -> bool {
        self.kind == RuleKind::Allow
    }
    /// `true` for a `Disallow:` rule.
    pub fn is_disallow(&self) -> bool {
        self.kind == RuleKind::Disallow
    }
}

/// One user-agent group, as a public snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentGroup {
    /// Lowercased agent name (`"*"` for the wildcard group).
    pub user_agent: String,
    /// Rules in document order.
    pub rules: Vec<Rule>,
    /// Crawl delay exactly as written, if declared.
    pub crawl_delay: Option<String>,
}

/// The outcome of checking one URL for one agent, with the rule that
/// decided it (the longest matching rule; `Allow` wins ties).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// Whether fetching is allowed.
    pub allowed: bool,
    /// The deciding rule, if any rule matched.
    pub matched_rule: Option<Rule>,
    /// The group the deciding rule came from, if any.
    pub matched_group: Option<String>,
}

/// A single allow/disallow rule (internal storage).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RuleEntry {
    /// The path pattern (`*` matches any sequence, `$` anchors the end).
    pattern: String,
    /// `pattern` with unreserved percent-escapes decoded, cached at
    /// construction so `is_allowed` does not renormalize every rule
    /// on every check.
    normalized: String,
    /// `true` for Allow, `false` for Disallow.
    allow: bool,
}

impl RuleEntry {
    fn new(pattern: String, allow: bool) -> Self {
        let normalized = normalize_unreserved(&pattern);
        Self {
            pattern,
            normalized,
            allow,
        }
    }
}

/// One user-agent's rules. There is at most one group per agent string:
/// consecutive `User-agent:` lines for different agents each get their own
/// group, and a repeated group replaces the earlier one.
#[derive(Debug, Clone)]
struct Group {
    /// Lowercased agent name (`"*"` for the wildcard group).
    agent: String,
    /// Rules in the order they appeared.
    rules: Vec<RuleEntry>,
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
    host: Option<String>,
    match_exactly: bool,
    include_global: bool,
}

impl Default for RobotsTxt {
    fn default() -> Self {
        Self {
            content: String::new(),
            groups: Vec::new(),
            sitemaps: Vec::new(),
            host: None,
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
        // Direct parse gets the same source cap as file/URL reads:
        // a hostile multi-megabyte string must not be cloned and
        // scanned unbounded (RFC 9309's 500 KiB guidance).
        let mut content = content.into();
        if content.len() > crate::MAX_SOURCE_BYTES {
            let mut end = crate::MAX_SOURCE_BYTES;
            while !content.is_char_boundary(end) {
                end -= 1;
            }
            content.truncate(end);
        }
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
        // Index maps keep parsing linear on hostile documents with tens of
        // thousands of groups, rules, or sitemaps (the naive scans were
        // quadratic inside the 500 KiB source cap).
        let mut group_index: HashMap<String, usize> = HashMap::new();
        let mut seen_rules: HashMap<usize, HashSet<RuleEntry>> = HashMap::new();
        let mut seen_sitemaps: HashSet<String> = HashSet::new();
        let mut seen_rule = false;
        let mut agent_list = false;
        // Amplification caps: one rule line is cloned into every
        // pending agent group, so group count, total stored rules,
        // pattern length, and total cloned pattern bytes are all
        // bounded regardless of source shape.
        const MAX_GROUPS: usize = 1000;
        const MAX_TOTAL_RULES: usize = 10_000;
        const MAX_PATTERN_BYTES: usize = 2048;
        const MAX_CLONED_RULE_BYTES: usize = 4 * 1024 * 1024;
        let mut total_rules = 0usize;
        let mut cloned_rule_bytes = 0usize;

        // A UTF-8 BOM must not swallow the first directive.
        let parse_text = content.strip_prefix('\u{feff}').unwrap_or(&content);
        for raw_line in parse_text.lines() {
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
                    if agent.is_empty() || agent.len() > 256 {
                        continue;
                    }
                    if !group_index.contains_key(&agent) && robots.groups.len() >= MAX_GROUPS {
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
                    let index = match group_index.get(&agent) {
                        Some(&index) => {
                            // A repeated group replaces the agent's rules.
                            robots.groups[index].rules.clear();
                            seen_rules.remove(&index);
                            index
                        }
                        None => {
                            robots.groups.push(Group {
                                agent: agent.clone(),
                                rules: Vec::new(),
                                delay: None,
                            });
                            let index = robots.groups.len() - 1;
                            group_index.insert(agent, index);
                            index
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
                    if value.len() > MAX_PATTERN_BYTES {
                        continue;
                    }
                    for &index in &agents {
                        if total_rules >= MAX_TOTAL_RULES
                            || cloned_rule_bytes.saturating_add(value.len()) > MAX_CLONED_RULE_BYTES
                        {
                            break;
                        }
                        let rule = RuleEntry::new(value.to_string(), key == "allow");
                        if seen_rules.entry(index).or_default().insert(rule.clone()) {
                            total_rules += 1;
                            cloned_rule_bytes += value.len();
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
                    if !value.is_empty()
                        && value.len() <= 2048
                        && robots.sitemaps.len() < 1000
                        && seen_sitemaps.insert(value.to_string())
                    {
                        robots.sitemaps.push(value.to_string());
                    }
                }
                "host" => {
                    // Yandex `Host:` preferred-mirror directive.
                    agent_list = false;
                    if !value.is_empty() {
                        robots.host = Some(value.to_string());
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
    #[deprecated(since = "0.2.0", note = "use RobotsTxt::parse")]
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

    /// Read only an HTTP(S) URL, refusing local file paths. Use this when
    /// the source comes from a caller you do not fully trust: the
    /// file-or-URL [`RobotsTxt::try_read_from`] would happily read a local
    /// path such as `/etc/passwd` (path traversal by design there, a hole
    /// here).
    ///
    /// # Errors
    /// Returns [`Error::UnsupportedScheme`] for non-HTTP(S) sources, plus
    /// the same read errors as [`RobotsTxt::try_read_from`].
    pub fn try_read_from_url(source: &str) -> Result<Self, Error> {
        crate::require_public_http_url(source)?;
        Ok(Self::new(
            crate::read_public_url_source(
                source,
                "rupirate-robots-txt",
                std::time::Duration::from_secs(60),
            )?
            .0,
        ))
    }

    /// Read only a local file, refusing URLs.
    ///
    /// # Errors
    /// Returns [`Error::UnsupportedScheme`] for HTTP(S) sources, plus the
    /// same read errors as [`RobotsTxt::try_read_from`].
    pub fn try_read_from_file(source: &str) -> Result<Self, Error> {
        if crate::is_http_url(source) {
            return Err(Error::UnsupportedScheme(source.to_string()));
        }
        Self::try_read_from(source)
    }

    /// Start building a document to render with
    /// [`RobotsTxtBuilder::build`].
    pub fn builder() -> RobotsTxtBuilder {
        RobotsTxtBuilder::new()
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
        let allows: Vec<&str> = self.selected_rules(&agent, true);
        // An Allow rule that equals the request URI exactly short-circuits
        // the decision, even against a longer Disallow rule.
        if allows.iter().any(|rule| *rule == uri.as_ref()) {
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

    /// Whether `user_agent` is disallowed from fetching `url`.
    /// The inverse of [`RobotsTxt::is_allowed`], same argument order.
    pub fn is_disallowed(&self, user_agent: &str, url: &str) -> bool {
        !self.allows_for(url, user_agent)
    }

    /// Check `url` for `user_agent` and report the deciding rule.
    /// Argument order matches [`RobotsTxt::is_allowed`].
    pub fn check(&self, user_agent: &str, url: &str) -> Decision {
        let agent = normalize_agent(user_agent);
        let uri = request_uri(url);
        // Recompute with group attribution: longest match per kind.
        let mut best: Option<(usize, bool, String, String)> = None; // len, allow, pattern, group
        for (group_agent, rule) in self.governing_rules(&agent) {
            let pattern = &rule.normalized;
            if !path_matches(&uri, &pattern) {
                continue;
            }
            // An exact Allow short-circuits, mirroring allows_for.
            if rule.allow && pattern.as_str() == uri.as_ref() {
                return Decision {
                    allowed: true,
                    matched_rule: Some(Rule {
                        kind: RuleKind::Allow,
                        pattern: rule.pattern.clone(),
                    }),
                    matched_group: Some(group_agent.to_string()),
                };
            }
            let better = match &best {
                None => true,
                Some((len, allow, _, _)) => {
                    pattern.len() > *len || (pattern.len() == *len && rule.allow && !allow)
                }
            };
            if better {
                best = Some((
                    pattern.len(),
                    rule.allow,
                    rule.pattern.clone(),
                    group_agent.to_string(),
                ));
            }
        }
        match best {
            None => Decision {
                allowed: true,
                matched_rule: None,
                matched_group: None,
            },
            Some((_, allow, pattern, group)) => Decision {
                allowed: allow,
                matched_rule: Some(Rule {
                    kind: if allow {
                        RuleKind::Allow
                    } else {
                        RuleKind::Disallow
                    },
                    pattern,
                }),
                matched_group: Some(group),
            },
        }
    }

    /// Rules that govern `agent`, with their group names, honouring
    /// exact/partial matching, the global-group flag, and the independent
    /// allow/disallow fallback.
    fn governing_rules(&self, agent: &str) -> Vec<(&str, &RuleEntry)> {
        let mut out = Vec::new();
        for allow in [true, false] {
            let groups = self.selected_groups(agent, allow);
            for group in groups {
                for rule in group.rules.iter().filter(|r| r.allow == allow) {
                    out.push((group.agent.as_str(), rule));
                }
            }
        }
        out
    }

    fn selected_groups(&self, agent: &str, allow: bool) -> Vec<&Group> {
        let candidates: Vec<&Group> = self
            .groups
            .iter()
            .filter(|g| self.include_global || g.agent != "*")
            .filter(|g| !allow || g.rules.iter().any(|r| r.allow))
            .collect();
        if self.match_exactly {
            if let Some(g) = candidates.iter().find(|g| g.agent == agent) {
                return vec![g];
            }
            if let Some(g) = candidates.iter().find(|g| g.agent == "*") {
                return vec![g];
            }
            Vec::new()
        } else {
            candidates
                .into_iter()
                .filter(|g| {
                    !g.agent.is_empty() && (g.agent == "*" || agent.contains(g.agent.as_str()))
                })
                .collect()
        }
    }

    /// Return `None` for an allowed path, otherwise the governing
    /// disallow rules that match, specific group first, including
    /// wildcard patterns such as `/*.pdf$`.
    pub fn why_disallows(&self, url: &str, user_agent: &str) -> Option<Vec<Disallow>> {
        if self.allows_for(url, user_agent) {
            return None;
        }
        let uri = request_uri(url);
        let agent = normalize_agent(user_agent);
        // Every governing Disallow rule that actually matches, specific
        // groups first. Wildcard-pattern denials report their pattern too
        // (before 0.2.0 they returned an empty list), and the
        // global-group / partial-match settings are honoured.
        let mut groups = self.selected_groups(&agent, false);
        groups.sort_by_key(|g| g.agent == "*");
        let mut reasons = Vec::new();
        for group in groups {
            for rule in group.rules.iter().filter(|r| !r.allow) {
                if path_matches(&uri, &rule.normalized) {
                    reasons.push(Disallow {
                        user_agent: group.agent.clone(),
                        base_path: rule.pattern.clone(),
                    });
                }
            }
        }
        // Also list a matching wildcard literal when an exact group
        // governs, matching upstream's explanatory list, unless the
        // global group was excluded.
        if self.include_global && self.match_exactly && agent != "*" {
            if let Some(group) = self.groups.iter().find(|g| g.agent == "*") {
                if !self
                    .selected_groups(&agent, false)
                    .iter()
                    .any(|g| g.agent == "*")
                {
                    for rule in group.rules.iter().filter(|r| !r.allow) {
                        if uri.starts_with(&rule.pattern) {
                            reasons.push(Disallow {
                                user_agent: "*".to_string(),
                                base_path: rule.pattern.clone(),
                            });
                        }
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

    /// The wildcard group's crawl delay in seconds, parsed and validated
    /// (finite, non-negative). `None` when absent or not a valid delay
    /// such as `"abc"` or `"-5"`, which [`RobotsTxt::crawl_delay`]
    /// returns as written.
    pub fn crawl_delay_seconds(&self) -> Option<f64> {
        self.crawl_delay_seconds_for("*")
    }

    /// [`RobotsTxt::crawl_delay_seconds`] for one agent, with wildcard
    /// fallback.
    pub fn crawl_delay_seconds_for(&self, user_agent: &str) -> Option<f64> {
        self.crawl_delay_for(user_agent)
            .and_then(|d| d.parse::<f64>().ok())
            // A hostile delay must not park a crawler for years.
            .filter(|d| d.is_finite() && *d >= 0.0 && *d <= 86_400.0)
    }

    /// Agent names with a group in the document, lowercased, in order.
    pub fn agents(&self) -> Vec<&str> {
        self.groups.iter().map(|g| g.agent.as_str()).collect()
    }

    /// Every group as a public snapshot, in document order.
    pub fn groups(&self) -> Vec<AgentGroup> {
        self.groups
            .iter()
            .map(|g| AgentGroup {
                user_agent: g.agent.clone(),
                rules: g
                    .rules
                    .iter()
                    .map(|r| Rule {
                        kind: if r.allow {
                            RuleKind::Allow
                        } else {
                            RuleKind::Disallow
                        },
                        pattern: r.pattern.clone(),
                    })
                    .collect(),
                crawl_delay: g.delay.clone(),
            })
            .collect()
    }

    /// The group for one agent (case-insensitive, no wildcard fallback).
    pub fn group_for(&self, user_agent: &str) -> Option<AgentGroup> {
        let agent = normalize_agent(user_agent);
        self.groups().into_iter().find(|g| g.user_agent == agent)
    }

    /// The Yandex `Host:` preferred-mirror value, if declared.
    pub fn host(&self) -> Option<&str> {
        self.host.as_deref()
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
        if let Some(host) = &self.host {
            out.push_str(&format!("Host: {host}\n"));
        }
        out
    }

    /// The rules of the given kind that govern `agent` (already
    /// lowercased), honouring exact/partial matching, the global-group
    /// flag, and the independent allow/disallow selection: an exact group
    /// without Allow entries falls back to the wildcard group's Allows,
    /// while an exact group without Disallow entries does not fall back.
    fn selected_rules(&self, agent: &str, allow: bool) -> Vec<&str> {
        self.selected_groups(agent, allow)
            .iter()
            .flat_map(|g| rules_of_kind(g, allow))
            .collect()
    }
}

/// The patterns of one kind from one group, in original order.
fn rules_of_kind(group: &Group, allow: bool) -> Vec<&str> {
    group
        .rules
        .iter()
        .filter(|r| r.allow == allow)
        .map(|r| r.normalized.as_str())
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
    // Full special-scheme URLs go through the WHATWG parser, so forms a
    // crawler normalizes before fetching cannot bypass a rule:
    // `https:example.com/admin`, backslash separators, and dot segments
    // all resolve to the path that will actually be requested.
    if let Ok(parsed) = url::Url::parse(without_fragment) {
        if matches!(parsed.scheme(), "http" | "https" | "ws" | "wss" | "ftp") {
            let mut uri = parsed.path().to_string();
            if uri.is_empty() {
                uri.push('/');
            }
            if let Some(query) = parsed.query() {
                uri.push('?');
                uri.push_str(query);
            } else if without_fragment.contains('?') && parsed.query().is_none() {
                // Preserve an explicitly empty query (`/search?`).
                let after = without_fragment.split('?').nth(1).unwrap_or_default();
                if after.is_empty() {
                    uri.push('?');
                }
            }
            return std::borrow::Cow::Owned(normalize_uri_unreserved(&uri));
        }
    }
    let path = without_fragment
        .split_once(':')
        .filter(|(scheme, _)| {
            !scheme.is_empty()
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        })
        .map_or(without_fragment, |(_, rest)| rest);
    let path_owned;
    let path = if let Some(rest) = path.strip_prefix("//") {
        match rest.find(['/', '?']) {
            Some(index) => &rest[index..],
            None => "/",
        }
    } else {
        path
    };
    let path = if path.starts_with('?') {
        path_owned = format!("/{path}");
        &path_owned
    } else if path.is_empty() {
        "/"
    } else if !path.starts_with('/') {
        path_owned = format!("/{path}");
        &path_owned
    } else {
        path
    };
    std::borrow::Cow::Owned(normalize_uri_unreserved(&normalize_path(path)))
}

/// Resolve `.`/`..` segments (including `%2e` spellings) and backslash
/// separators in the path part, preserving any query string. Without
/// this, `/public/../admin` evades `Disallow: /admin` even though every
/// crawler fetches `/admin`.
fn normalize_path(path_and_query: &str) -> String {
    let (path, query) = match path_and_query.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (path_and_query, None),
    };
    let path = path.replace('\\', "/");
    let trailing_slash = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        let decoded = segment.replace("%2e", ".").replace("%2E", ".");
        match decoded.as_str() {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment),
        }
    }
    let mut out = String::from("/");
    out.push_str(&segments.join("/"));
    if trailing_slash && !out.ends_with('/') {
        out.push('/');
    }
    if let Some(query) = query {
        out.push('?');
        out.push_str(query);
    }
    out
}

/// Decode percent escapes that spell unreserved characters
/// (`%61` to `a`, `%7E` to `~`) so an encoded spelling cannot evade
/// a rule, or a rule cannot miss its plain spelling. Reserved
/// escapes such as `%2F` stay encoded: they are not path separators.
fn normalize_unreserved(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) =
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16)
            {
                if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// [`normalize_unreserved`] on the path part of a request URI; the
/// query string keeps its spelling.
fn normalize_uri_unreserved(uri: &str) -> String {
    match uri.split_once('?') {
        Some((path, query)) => format!("{}?{query}", normalize_unreserved(path)),
        None => normalize_unreserved(uri),
    }
}

/// Match a robots.txt path pattern against a path. `*` matches any run
/// of characters except a newline, a trailing `$` anchors the end.
/// Segment search keeps this near-linear: a hostile pattern with many
/// stars cannot make matching quadratic in the path length.
fn path_matches(path: &str, rule: &str) -> bool {
    if rule.is_empty() {
        return false;
    }
    let anchored = rule.ends_with('$');
    let pattern = if anchored {
        &rule[..rule.len() - 1]
    } else {
        rule
    };
    let segments: Vec<&str> = pattern.split('*').collect();
    if !path.starts_with(segments[0]) {
        return false;
    }
    let mut pos = segments[0].len();
    if segments.len() == 1 {
        // PCRE's `$` also matches immediately before a final newline.
        return !anchored || pos == path.len() || &path[pos..] == "\n";
    }
    for segment in &segments[1..segments.len() - 1] {
        match find_from(path, segment, pos) {
            Some(at) if !path[pos..at].contains('\n') => pos = at + segment.len(),
            _ => return false,
        }
    }
    let last = segments[segments.len() - 1];
    if anchored {
        let mut ends = vec![path.len()];
        if path.ends_with('\n') {
            ends.push(path.len() - 1);
        }
        ends.iter().any(|&end| {
            end >= pos + last.len()
                && &path[end - last.len()..end] == last
                && !path[pos..end - last.len()].contains('\n')
        })
    } else {
        match find_from(path, last, pos) {
            Some(at) => !path[pos..at].contains('\n'),
            None => false,
        }
    }
}

/// First occurrence of `needle` in `haystack` at or after `from`,
/// via `str::find`'s efficient search (the naive windows scan is
/// quadratic on repeated-prefix input).
fn find_from(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    haystack.get(from..)?.find(needle).map(|at| from + at)
}

/// Builder for generating a robots.txt document.
#[derive(Debug, Default)]
pub struct RobotsTxtBuilder {
    groups: Vec<Group>,
    sitemaps: Vec<String>,
    host: Option<String>,
}

/// Why a builder value was rejected. Returned by the `try_*` builder
/// methods; the plain methods panic with the same message, for literal
/// values in source code.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum BuildError {
    /// Empty, whitespace-edged, or control/`#`-carrying value. A `#`
    /// starts a comment on re-parse and a newline smuggles a whole fake
    /// directive, so both are injection, not content.
    InvalidValue { kind: &'static str, value: String },
    /// Agent names are product tokens: letters, digits, `-`, `_`, `.`,
    /// or the single `*` wildcard.
    InvalidAgent(String),
    /// Patterns must start with `/` or `*` (an empty `Disallow` is the
    /// one exception: it means allow everything).
    InvalidPattern(String),
    /// Sitemaps must be absolute HTTP(S) URLs.
    InvalidSitemap(String),
    /// Crawl delays must be finite and non-negative.
    InvalidCrawlDelay(f64),
}
impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildError::InvalidValue { kind, value } => write!(
                f, "{kind} must not be empty, whitespace-edged, or contain a newline, carriage return, control character, or '#': {value:?}"),
            BuildError::InvalidAgent(v) => write!(f, "user-agent must be a product token or '*': {v:?}"),
            BuildError::InvalidPattern(v) => write!(f, "pattern must start with '/' or '*': {v:?}"),
            BuildError::InvalidSitemap(v) => write!(f, "sitemap must be an absolute http(s) URL: {v:?}"),
            BuildError::InvalidCrawlDelay(v) => write!(f, "crawl delay must be finite and non-negative: {v}"),
        }
    }
}
impl std::error::Error for BuildError {}

fn check_value(kind: &'static str, value: &str) -> Result<(), BuildError> {
    if value.is_empty()
        || value.trim() != value
        || value.chars().any(|c| c.is_control() || c == '#')
    {
        return Err(BuildError::InvalidValue {
            kind,
            value: value.to_string(),
        });
    }
    Ok(())
}
fn check_agent(agent: &str) -> Result<(), BuildError> {
    check_value("user-agent", agent)?;
    if agent != "*"
        && !agent
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err(BuildError::InvalidAgent(agent.to_string()));
    }
    Ok(())
}
fn check_pattern(pattern: &str, allow_empty: bool) -> Result<(), BuildError> {
    if pattern.is_empty() && allow_empty {
        return Ok(());
    }
    check_value("pattern", pattern)?;
    if !pattern.starts_with('/') && !pattern.starts_with('*') {
        return Err(BuildError::InvalidPattern(pattern.to_string()));
    }
    Ok(())
}

impl RobotsTxtBuilder {
    /// Start a new empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a rule group for `agent`, panicking on an invalid agent.
    /// Prefer [`RobotsTxtBuilder::try_group`] for caller-supplied values.
    ///
    /// # Panics
    /// Panics if the agent is not a product token or `*`.
    pub fn group(self, agent: impl Into<String>) -> GroupBuilder {
        self.try_group(agent).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Start a rule group for `agent` (e.g. `"*"` or `"Googlebot"`).
    /// Calling this twice for the same agent adds to the one group.
    ///
    /// # Errors
    /// Returns [`BuildError`] for an empty agent, whitespace, a `#`, a
    /// newline/control character (directive injection), or characters
    /// outside a product token.
    pub fn try_group(mut self, agent: impl Into<String>) -> Result<GroupBuilder, BuildError> {
        let agent = agent.into();
        check_agent(&agent)?;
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
        Ok(GroupBuilder {
            builder: self,
            index,
        })
    }

    /// Add a sitemap URL, panicking on an invalid URL.
    ///
    /// # Panics
    /// Panics if the URL is not an absolute HTTP(S) URL or carries an
    /// injection character.
    pub fn sitemap(self, url: impl Into<String>) -> Self {
        self.try_sitemap(url).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Add a sitemap URL to the document.
    ///
    /// # Errors
    /// Returns [`BuildError`] unless `url` is an absolute HTTP(S) URL
    /// without whitespace, `#`, or control characters.
    pub fn try_sitemap(mut self, url: impl Into<String>) -> Result<Self, BuildError> {
        let url = url.into();
        check_value("sitemap URL", &url)?;
        match url::Url::parse(&url) {
            Ok(parsed)
                if matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some() => {}
            _ => return Err(BuildError::InvalidSitemap(url)),
        }
        if !self.sitemaps.contains(&url) {
            self.sitemaps.push(url);
        }
        Ok(self)
    }

    /// Set the Yandex `Host:` preferred mirror, panicking on an invalid
    /// host name.
    ///
    /// # Panics
    /// Panics on injection characters or whitespace.
    pub fn host(self, host: impl Into<String>) -> Self {
        self.try_host(host).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Set the Yandex `Host:` preferred mirror.
    ///
    /// # Errors
    /// Returns [`BuildError`] for anything that is not a bare host name.
    pub fn try_host(mut self, host: impl Into<String>) -> Result<Self, BuildError> {
        let host = host.into();
        check_value("host", &host)?;
        if !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
        {
            return Err(BuildError::InvalidValue {
                kind: "host",
                value: host,
            });
        }
        self.host = Some(host);
        Ok(self)
    }

    /// Render the document.
    pub fn build(self) -> String {
        self.build_document().to_text()
    }

    /// Finish as a parsed [`RobotsTxt`] instead of text.
    pub fn build_document(self) -> RobotsTxt {
        let mut doc = RobotsTxt {
            content: String::new(),
            groups: self.groups,
            sitemaps: self.sitemaps,
            host: self.host,
            match_exactly: true,
            include_global: true,
        };
        doc.content = doc.to_text();
        doc
    }
}

/// A group under construction; call `.done()` to return to the document
/// builder, `.group(...)` to start the next group directly, or
/// `.build()` to render.
pub struct GroupBuilder {
    builder: RobotsTxtBuilder,
    index: usize,
}

impl GroupBuilder {
    fn add_rule(mut self, pattern: String, allow: bool) -> Result<Self, BuildError> {
        check_pattern(&pattern, !allow)?;
        let rule = RuleEntry::new(pattern, allow);
        let group = &mut self.builder.groups[self.index];
        if !group.rules.contains(&rule) {
            group.rules.push(rule);
        }
        Ok(self)
    }

    /// Add a `Disallow` rule, panicking on an invalid pattern. An empty
    /// pattern is allowed and means allow everything.
    ///
    /// # Panics
    /// Panics on injection characters or a pattern not starting with
    /// `/` or `*`.
    pub fn disallow(self, pattern: impl Into<String>) -> Self {
        self.try_disallow(pattern).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Add a `Disallow` rule to this group.
    ///
    /// # Errors
    /// Returns [`BuildError`] for injection characters or a pattern not
    /// starting with `/` or `*`.
    pub fn try_disallow(self, pattern: impl Into<String>) -> Result<Self, BuildError> {
        self.add_rule(pattern.into(), false)
    }

    /// Add an `Allow` rule, panicking on an invalid pattern.
    ///
    /// # Panics
    /// Panics on injection characters, an empty pattern, or a pattern
    /// not starting with `/` or `*`.
    pub fn allow(self, pattern: impl Into<String>) -> Self {
        self.try_allow(pattern).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Add an `Allow` rule to this group.
    ///
    /// # Errors
    /// Returns [`BuildError`] for injection characters, an empty
    /// pattern, or a pattern not starting with `/` or `*`.
    pub fn try_allow(self, pattern: impl Into<String>) -> Result<Self, BuildError> {
        self.add_rule(pattern.into(), true)
    }

    /// Set the `Crawl-delay` for this group (seconds), panicking on an
    /// invalid delay.
    ///
    /// # Panics
    /// Panics if the delay is negative or not finite.
    pub fn crawl_delay(self, seconds: f64) -> Self {
        self.try_crawl_delay(seconds)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Set the `Crawl-delay` for this group (seconds).
    ///
    /// # Errors
    /// Returns [`BuildError`] if the delay is negative or not finite.
    pub fn try_crawl_delay(mut self, seconds: f64) -> Result<Self, BuildError> {
        if !seconds.is_finite() || seconds < 0.0 || seconds > 86_400.0 {
            return Err(BuildError::InvalidCrawlDelay(seconds));
        }
        self.builder.groups[self.index].delay = Some((seconds + 0.0).to_string());
        Ok(self)
    }

    /// Start the next group without going through `.done()`.
    ///
    /// # Panics
    /// Panics on an invalid agent, like [`RobotsTxtBuilder::group`].
    pub fn group(self, agent: impl Into<String>) -> GroupBuilder {
        self.builder.group(agent)
    }

    /// Add a sitemap and return to the document builder.
    ///
    /// # Panics
    /// Panics on an invalid sitemap URL.
    pub fn sitemap(self, url: impl Into<String>) -> RobotsTxtBuilder {
        self.builder.sitemap(url)
    }

    /// Finish this group and return to the document builder.
    pub fn done(self) -> RobotsTxtBuilder {
        self.builder
    }

    /// Finish this group and render the document.
    pub fn build(self) -> String {
        self.builder.build()
    }

    /// Finish this group as a parsed [`RobotsTxt`].
    pub fn build_document(self) -> RobotsTxt {
        self.builder.build_document()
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
        // A wildcard-pattern denial reports the pattern that matched.
        let wild = RobotsTxt::parse("User-agent: *\nDisallow: /*.pdf$\n");
        assert_eq!(
            wild.why_disallows("/files/doc.pdf", "*"),
            Some(vec![Disallow {
                user_agent: "*".to_string(),
                base_path: "/*.pdf$".to_string(),
            }])
        );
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
    #[should_panic(expected = "must not be empty")]
    fn builder_rejects_newline_in_pattern() {
        let _ = RobotsTxtBuilder::new()
            .group("*")
            .disallow("/a\nDisallow: /b")
            .build();
    }

    #[test]
    #[should_panic(expected = "finite and non-negative")]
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
