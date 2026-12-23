//! The policy itself: directives, reporting, and rendering the
//! header value.

use crate::directive::{Directive, SandboxToken};
use crate::source::{validate_report_url, validate_token, Keyword, Source};

/// One directive's rendered parts, kept in insertion order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Sources(Vec<Source>),
    /// Pre-rendered tokens for directives that do not take sources
    /// (sandbox, trusted-types, reporting). Every token was
    /// validated before it got here.
    Tokens(Vec<String>),
    Valueless,
}

/// A Content-Security-Policy: the directives to send, whether to
/// send them report-only, and where violation reports go.
///
/// Build one in code and hand it to the
/// [`add_csp_policy`](crate::add_csp_policy) middleware, or let the
/// provider build the [`CspPolicy::basic`] preset from configuration
/// for [`add_csp_headers`](crate::add_csp_headers):
///
/// ```ignore
/// let policy = CspPolicy::basic()
///     .add(Directive::ImgSrc, [Source::host("https://images.example.com")?])
///     .add_nonce_for(Directive::ScriptSrc)
///     .report_uri("https://example.com/csp-reports");
/// ```
///
/// Adding to a directive twice merges the sources, duplicates are
/// dropped, and directives render in the order you first added them,
/// so the header reads the way the policy was written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CspPolicy {
    entries: Vec<(Directive, Entry)>,
    report_only: bool,
    reporting_endpoints: Vec<(String, String)>,
}

impl CspPolicy {
    /// An empty policy. An empty policy sends no header at all.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A sensible starting policy: everything from your own origin,
    /// no objects, no
    /// framing by other sites, and a nonce for inline scripts and
    /// styles.
    ///
    /// ```text
    /// default-src 'self'; base-uri 'self'; connect-src 'self';
    /// font-src 'self' data:; form-action 'self'; frame-ancestors 'self';
    /// img-src 'self' data:; media-src 'self'; object-src 'none';
    /// script-src 'self' 'nonce-...'; style-src 'self' 'nonce-...'
    /// ```
    ///
    /// It is a starting point, not a promise: add the CDNs your
    /// pages actually load from, and run it report-only first.
    #[must_use]
    pub fn basic() -> Self {
        // Scheme sources built from literals cannot fail.
        let data = Source::scheme("data").expect("`data` is a valid scheme");
        Self::new()
            .add(Directive::DefaultSrc, [Keyword::SelfOrigin])
            .add(Directive::BaseUri, [Keyword::SelfOrigin])
            .add(Directive::ConnectSrc, [Keyword::SelfOrigin])
            .add(
                Directive::FontSrc,
                [Source::from(Keyword::SelfOrigin), data.clone()],
            )
            .add(Directive::FormAction, [Keyword::SelfOrigin])
            .add(Directive::FrameAncestors, [Keyword::SelfOrigin])
            .add(Directive::ImgSrc, [Source::from(Keyword::SelfOrigin), data])
            .add(Directive::MediaSrc, [Keyword::SelfOrigin])
            .add(Directive::ObjectSrc, [Keyword::None])
            .add(Directive::ScriptSrc, [Keyword::SelfOrigin])
            .add_nonce_for(Directive::ScriptSrc)
            .add(Directive::StyleSrc, [Keyword::SelfOrigin])
            .add_nonce_for(Directive::StyleSrc)
    }

    /// Add sources to a directive, merging with what is already
    /// there. Keywords convert automatically, so
    /// `[Keyword::SelfOrigin]` works.
    ///
    /// # Panics
    ///
    /// Panics when the directive does not take a source list
    /// (`sandbox`, `trusted-types`, `report-uri`, and friends have
    /// their own methods), or when a valueless directive is given
    /// sources. A policy is built once at boot, so a shape browsers
    /// would ignore fails loudly there instead of in production.
    #[must_use]
    pub fn add(
        mut self,
        directive: Directive,
        sources: impl IntoIterator<Item = impl Into<Source>>,
    ) -> Self {
        let sources: Vec<Source> = sources.into_iter().map(Into::into).collect();
        self.try_add(directive, sources)
            .unwrap_or_else(|error| panic!("invalid CSP policy: {error}"));
        self
    }

    /// Add sources to a directive, returning an error instead of
    /// panicking. See [`CspPolicy::add`].
    ///
    /// # Errors
    ///
    /// Fails when the directive does not take a source list, when a
    /// valueless directive is given sources, or when a nonce source
    /// is added to a directive browsers ignore nonces in.
    pub fn try_add(
        &mut self,
        directive: Directive,
        sources: impl IntoIterator<Item = impl Into<Source>>,
    ) -> laravel::Result<()> {
        if !directive.takes_sources() {
            return Err(laravel::Error::msg(format!(
                "`{directive}` does not take a source list; it has its own method on CspPolicy"
            )));
        }
        let sources: Vec<Source> = sources.into_iter().map(Into::into).collect();
        // Re-validate every source, however it was constructed:
        // the `Source` variants are public, so a host built as
        // `Source::Host("x; script-src *")` must be refused here
        // exactly as `Source::host` would refuse it.
        for source in &sources {
            source.validate()?;
        }
        if directive.is_valueless() {
            if !sources.is_empty() {
                return Err(laravel::Error::msg(format!(
                    "`{directive}` takes no value, so it cannot be given sources"
                )));
            }
            self.set_entry(directive, Entry::Valueless);
            return Ok(());
        }
        if sources.is_empty() {
            // An empty source list renders a directive browsers ignore
            // and fails validate() at request time (a 500 on every
            // page): refuse it where it is built.
            return Err(laravel::Error::msg(format!(
                "`{directive}` was given no sources; add a source or remove the directive"
            )));
        }
        if sources.contains(&Source::Nonce) && !directive.accepts_nonce() {
            return Err(laravel::Error::msg(format!(
                "browsers ignore nonces in `{directive}`; nonces belong in \
                 script-src and style-src"
            )));
        }
        // `'none'` combined with anything else is ignored by
        // browsers, which silently widens the policy the author
        // thought they wrote. Refuse the combination outright.
        let none = Source::Keyword(Keyword::None);
        let existing = self.sources(directive).unwrap_or(&[]);
        let combines_none = (existing.contains(&none)
            && sources.iter().any(|source| *source != none))
            || (sources.contains(&none)
                && (existing.iter().any(|source| *source != none)
                    || sources.iter().any(|source| *source != none)));
        if combines_none {
            return Err(laravel::Error::msg(format!(
                "`'none'` in `{directive}` cannot be combined with other \
                 sources; browsers ignore it there"
            )));
        }
        match self.entry_mut(directive) {
            Some(Entry::Sources(existing)) => {
                for source in sources {
                    if !existing.contains(&source) {
                        existing.push(source);
                    }
                }
            }
            Some(_) => {
                return Err(laravel::Error::msg(format!(
                    "`{directive}` is already set in a different shape"
                )));
            }
            None => {
                let mut deduped: Vec<Source> = Vec::with_capacity(sources.len());
                for source in sources {
                    if !deduped.contains(&source) {
                        deduped.push(source);
                    }
                }
                self.entries.push((directive, Entry::Sources(deduped)));
            }
        }
        Ok(())
    }

    /// Allow inline scripts or styles carrying this request's nonce
    /// in `directive`. The middleware generates a fresh nonce per
    /// request and hands it to the framework, so templates read it
    /// with `{{ csp_nonce() }}` and Vite tags carry it
    /// automatically.
    ///
    /// # Panics
    ///
    /// Panics when browsers would ignore a nonce in `directive`.
    #[must_use]
    pub fn add_nonce_for(self, directive: Directive) -> Self {
        self.add(directive, [Source::Nonce])
    }

    /// Send the policy as `Content-Security-Policy-Report-Only`:
    /// browsers report violations but block nothing. Start here,
    /// watch the reports, then enforce.
    #[must_use]
    pub fn report_only(mut self) -> Self {
        self.report_only = true;
        self
    }

    /// Enforce the policy (the default), undoing
    /// [`CspPolicy::report_only`].
    #[must_use]
    pub fn enforce(mut self) -> Self {
        self.report_only = false;
        self
    }

    /// POST violation reports to `url` (the `report-uri`
    /// directive). The URL may be absolute or a path on your own
    /// origin.
    ///
    /// # Panics
    ///
    /// Panics when the URL is not a valid report URL. Use
    /// [`CspPolicy::try_report_uri`] when the URL comes from input.
    #[must_use]
    pub fn report_uri(mut self, url: impl Into<String>) -> Self {
        self.try_report_uri(url)
            .unwrap_or_else(|error| panic!("invalid CSP policy: {error}"));
        self
    }

    /// POST violation reports to `url`, returning an error instead
    /// of panicking. See [`CspPolicy::report_uri`].
    ///
    /// # Errors
    ///
    /// Fails when the URL contains whitespace or header syntax, or
    /// is neither an absolute http(s) URL nor a path.
    pub fn try_report_uri(&mut self, url: impl Into<String>) -> laravel::Result<()> {
        let url = url.into();
        validate_report_url(&url, false)?;
        self.set_entry(Directive::ReportUri, Entry::Tokens(vec![url]));
        Ok(())
    }

    /// Send violation reports to the reporting endpoint group
    /// `group` (the `report-to` directive). Define the group with
    /// [`CspPolicy::reporting_endpoint`]; the middleware sends it as
    /// a `Reporting-Endpoints` header next to the policy.
    ///
    /// # Panics
    ///
    /// Panics when `group` is not a valid token.
    #[must_use]
    pub fn report_to(mut self, group: impl Into<String>) -> Self {
        self.try_report_to(group)
            .unwrap_or_else(|error| panic!("invalid CSP policy: {error}"));
        self
    }

    /// Send violation reports to `group`, returning an error
    /// instead of panicking. See [`CspPolicy::report_to`].
    ///
    /// # Errors
    ///
    /// Fails when `group` is not a valid token.
    pub fn try_report_to(&mut self, group: impl Into<String>) -> laravel::Result<()> {
        let group = group.into();
        validate_token(&group, "report-to group")?;
        self.set_entry(Directive::ReportTo, Entry::Tokens(vec![group]));
        Ok(())
    }

    /// Define a reporting endpoint group for
    /// [`CspPolicy::report_to`]. The middleware sends every group as
    /// one `Reporting-Endpoints` header.
    ///
    /// # Panics
    ///
    /// Panics when the name is not a valid token or the URL is not
    /// an absolute http(s) URL.
    #[must_use]
    pub fn reporting_endpoint(mut self, group: impl Into<String>, url: impl Into<String>) -> Self {
        self.try_reporting_endpoint(group, url)
            .unwrap_or_else(|error| panic!("invalid CSP policy: {error}"));
        self
    }

    /// Define a reporting endpoint group, returning an error
    /// instead of panicking. See
    /// [`CspPolicy::reporting_endpoint`].
    ///
    /// # Errors
    ///
    /// Fails when the name is not a valid token or the URL is not
    /// an absolute http(s) URL.
    pub fn try_reporting_endpoint(
        &mut self,
        group: impl Into<String>,
        url: impl Into<String>,
    ) -> laravel::Result<()> {
        let group = group.into();
        let url = url.into();
        validate_token(&group, "reporting endpoint name")?;
        validate_report_url(&url, true)?;
        self.reporting_endpoints.retain(|(name, _)| name != &group);
        self.reporting_endpoints.push((group, url));
        Ok(())
    }

    /// Sandbox the page itself with the given tokens. An empty list
    /// sends a bare `sandbox`, the strictest form.
    #[must_use]
    pub fn sandbox(mut self, tokens: impl IntoIterator<Item = SandboxToken>) -> Self {
        let mut deduped: Vec<String> = Vec::new();
        for token in tokens {
            let token = token.as_str().to_owned();
            if !deduped.contains(&token) {
                deduped.push(token);
            }
        }
        let tokens = deduped;
        self.set_entry(Directive::Sandbox, Entry::Tokens(tokens));
        self
    }

    /// Require Trusted Types policies with these names. Pass
    /// `allow_duplicates` to also send `'allow-duplicates'`.
    ///
    /// # Panics
    ///
    /// Panics when a name is not a valid policy name.
    #[must_use]
    pub fn trusted_types(
        mut self,
        names: impl IntoIterator<Item = impl Into<String>>,
        allow_duplicates: bool,
    ) -> Self {
        self.try_trusted_types(names, allow_duplicates)
            .unwrap_or_else(|error| panic!("invalid CSP policy: {error}"));
        self
    }

    /// Require Trusted Types policies, returning an error instead
    /// of panicking. See [`CspPolicy::trusted_types`].
    ///
    /// # Errors
    ///
    /// Fails when a name is not a valid policy name.
    pub fn try_trusted_types(
        &mut self,
        names: impl IntoIterator<Item = impl Into<String>>,
        allow_duplicates: bool,
    ) -> laravel::Result<()> {
        let mut tokens = Vec::new();
        for name in names {
            let name = name.into();
            validate_token(&name, "trusted-types policy name")?;
            if !tokens.contains(&name) {
                tokens.push(name);
            }
        }
        if allow_duplicates {
            tokens.push("'allow-duplicates'".to_owned());
        }
        self.set_entry(Directive::TrustedTypes, Entry::Tokens(tokens));
        Ok(())
    }

    /// Send `require-trusted-types-for 'script'`, so DOM XSS sinks
    /// require Trusted Types values.
    #[must_use]
    pub fn require_trusted_types_for_script(mut self) -> Self {
        self.set_entry(
            Directive::RequireTrustedTypesFor,
            Entry::Tokens(vec!["'script'".to_owned()]),
        );
        self
    }

    /// Remove a directive from the policy.
    #[must_use]
    pub fn remove(mut self, directive: Directive) -> Self {
        self.entries.retain(|(name, _)| *name != directive);
        self
    }

    /// Whether the policy sends no header: no directives and no
    /// reporting endpoints.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.reporting_endpoints.is_empty()
    }

    /// Whether the policy carries any directive, as opposed to
    /// only reporting endpoint definitions. A policy with
    /// endpoints but no directives sends the
    /// `Reporting-Endpoints` header and no policy header, never
    /// an empty one.
    #[must_use]
    pub fn has_directives(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Whether the policy is sent report-only.
    #[must_use]
    pub fn is_report_only(&self) -> bool {
        self.report_only
    }

    /// The header the policy is sent in:
    /// `Content-Security-Policy`, or
    /// `Content-Security-Policy-Report-Only` when report-only.
    #[must_use]
    pub fn header_name(&self) -> &'static str {
        if self.report_only {
            "content-security-policy-report-only"
        } else {
            "content-security-policy"
        }
    }

    /// Whether any directive uses the per-request nonce, so the
    /// middleware must generate one.
    #[must_use]
    pub fn uses_nonce(&self) -> bool {
        self.entries.iter().any(|(_, entry)| {
            matches!(entry, Entry::Sources(sources) if sources.contains(&Source::Nonce))
        })
    }

    /// The sources of one directive, when it is set as a source
    /// list.
    #[must_use]
    pub fn sources(&self, directive: Directive) -> Option<&[Source]> {
        self.entries.iter().find_map(|(name, entry)| {
            if *name == directive {
                match entry {
                    Entry::Sources(sources) => Some(sources.as_slice()),
                    _ => None,
                }
            } else {
                None
            }
        })
    }

    /// Check the policy's shape: every source-list directive has at
    /// least one source, and `report-to` names a defined endpoint
    /// group. The provider and the middleware run this before a
    /// policy is used; call it yourself to fail at boot.
    ///
    /// # Errors
    ///
    /// Fails with a message naming the problem.
    pub fn validate(&self) -> laravel::Result<()> {
        for (directive, entry) in &self.entries {
            if let Entry::Sources(sources) = entry {
                for source in sources {
                    source.validate()?;
                }
                if sources.len() > 1 && sources.contains(&Source::Keyword(Keyword::None)) {
                    return Err(laravel::Error::msg(format!(
                        "`'none'` in `{directive}` cannot be combined with other \
                         sources; browsers ignore it there"
                    )));
                }
                if sources.is_empty() {
                    return Err(laravel::Error::msg(format!(
                        "CSP directive `{directive}` has no sources; \
                         add a source or remove the directive"
                    )));
                }
            }
            if *directive == Directive::TrustedTypes {
                if let Entry::Tokens(tokens) = entry {
                    if tokens.is_empty() {
                        return Err(laravel::Error::msg(
                            "CSP directive `trusted-types` has no policy names; \
                             add a name or remove the directive",
                        ));
                    }
                }
            }
            if *directive == Directive::ReportTo {
                if let Entry::Tokens(groups) = entry {
                    for group in groups {
                        if !self
                            .reporting_endpoints
                            .iter()
                            .any(|(name, _)| name == group)
                        {
                            return Err(laravel::Error::msg(format!(
                                "CSP report-to group `{group}` has no reporting \
                                 endpoint; define it with reporting_endpoint()"
                            )));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Render the header value. `nonce` is this request's nonce,
    /// required when the policy uses one.
    ///
    /// # Errors
    ///
    /// Fails when the policy uses a nonce and none was supplied, or
    /// when the policy does not validate.
    pub fn header_value(&self, nonce: Option<&str>) -> laravel::Result<String> {
        self.validate()?;
        let mut parts = Vec::with_capacity(self.entries.len());
        for (directive, entry) in &self.entries {
            let part = match entry {
                Entry::Valueless => directive.as_str().to_owned(),
                Entry::Tokens(tokens) if tokens.is_empty() => directive.as_str().to_owned(),
                Entry::Tokens(tokens) => {
                    format!("{} {}", directive.as_str(), tokens.join(" "))
                }
                Entry::Sources(sources) => {
                    let rendered: Vec<String> = sources
                        .iter()
                        .map(|source| source.render(nonce))
                        .collect::<laravel::Result<_>>()?;
                    format!("{} {}", directive.as_str(), rendered.join(" "))
                }
            };
            parts.push(part);
        }
        Ok(parts.join("; "))
    }

    /// Render the `Reporting-Endpoints` header value, when the
    /// policy defines endpoint groups.
    #[must_use]
    pub fn reporting_endpoints_value(&self) -> Option<String> {
        if self.reporting_endpoints.is_empty() {
            return None;
        }
        let rendered: Vec<String> = self
            .reporting_endpoints
            .iter()
            .map(|(name, url)| format!("{name}=\"{url}\""))
            .collect();
        Some(rendered.join(", "))
    }

    fn entry_mut(&mut self, directive: Directive) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|(name, _)| *name == directive)
            .map(|(_, entry)| entry)
    }

    fn set_entry(&mut self, directive: Directive, entry: Entry) {
        match self.entry_mut(directive) {
            Some(existing) => *existing = entry,
            None => self.entries.push((directive, entry)),
        }
    }
}
