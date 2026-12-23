//! What a directive allows: keywords, hosts, schemes, hashes, and
//! the per-request nonce.

/// A quoted keyword source, such as `'self'` or `'unsafe-inline'`.
///
/// Keywords are an enum, never a string, so a keyword can never be
/// smuggled in through a host value or carry header syntax with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Keyword {
    /// `'self'`: the page's own origin.
    SelfOrigin,
    /// `'none'`: nothing at all. Combined with other sources,
    /// browsers ignore it; use it on its own.
    None,
    /// `'unsafe-inline'`: inline scripts and styles. Weakens the
    /// policy a lot; prefer a nonce.
    UnsafeInline,
    /// `'unsafe-eval'`: `eval()` and friends.
    UnsafeEval,
    /// `'unsafe-hashes'`: hashes for inline event handlers and
    /// style attributes.
    UnsafeHashes,
    /// `'strict-dynamic'`: scripts loaded by a nonce- or
    /// hash-approved script may load further scripts.
    StrictDynamic,
    /// `'report-sample'`: include a sample of the violating code in
    /// violation reports.
    ReportSample,
    /// `'wasm-unsafe-eval'`: WebAssembly compilation.
    WasmUnsafeEval,
    /// `'inline-speculation-rules'`: inline speculation rules.
    InlineSpeculationRules,
}

impl Keyword {
    /// The keyword as it appears in the header, quotes included.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::SelfOrigin => "'self'",
            Self::None => "'none'",
            Self::UnsafeInline => "'unsafe-inline'",
            Self::UnsafeEval => "'unsafe-eval'",
            Self::UnsafeHashes => "'unsafe-hashes'",
            Self::StrictDynamic => "'strict-dynamic'",
            Self::ReportSample => "'report-sample'",
            Self::WasmUnsafeEval => "'wasm-unsafe-eval'",
            Self::InlineSpeculationRules => "'inline-speculation-rules'",
        }
    }
}

/// The hash algorithm of a hash source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HashAlgorithm {
    /// `sha256`
    Sha256,
    /// `sha384`
    Sha384,
    /// `sha512`
    Sha512,
}

impl HashAlgorithm {
    /// The algorithm name as it appears in the header.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Sha384 => "sha384",
            Self::Sha512 => "sha512",
        }
    }

    /// The exact base64 length of a digest of this algorithm.
    const fn digest_len(&self) -> usize {
        match self {
            Self::Sha256 => 44,
            Self::Sha384 => 64,
            Self::Sha512 => 88,
        }
    }
}

/// One entry in a directive's source list.
///
/// String-shaped sources (hosts, schemes, hashes) are validated when
/// they are constructed, so nothing that reaches the header can
/// contain whitespace, `;`, `,`, quotes, or control characters. A
/// directive value built from user input therefore cannot break out
/// of its directive and inject another one, or split the header.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// A quoted keyword such as `'self'`.
    Keyword(Keyword),
    /// `*`: any host. Explicit, because it disables most of a
    /// directive's protection.
    AnyHost,
    /// A host source such as `https://cdn.example.com`,
    /// `*.example.com`, or `example.com:8080`.
    Host(String),
    /// A scheme source such as `https:` or `data:`, stored without
    /// the colon.
    Scheme(String),
    /// A hash source such as `'sha256-...'`.
    Hash {
        /// The digest algorithm.
        algorithm: HashAlgorithm,
        /// The base64 digest.
        digest: String,
    },
    /// The per-request nonce, rendered as `'nonce-...'` with the
    /// nonce the middleware generated for this request. Add it with
    /// [`CspPolicy::add_nonce_for`](crate::CspPolicy::add_nonce_for).
    Nonce,
}

impl From<Keyword> for Source {
    fn from(keyword: Keyword) -> Self {
        Self::Keyword(keyword)
    }
}

impl Source {
    /// A host source: `example.com`, `*.example.com`,
    /// `https://cdn.example.com`, optionally with a port or a path.
    ///
    /// # Errors
    ///
    /// Fails when the value is empty, is `*` (use
    /// [`Source::AnyHost`] to say that on purpose), or contains
    /// characters a host source may not contain: whitespace, `;`,
    /// `,`, quotes, backslashes, angle brackets, or control
    /// characters. Those are exactly the characters that would let a
    /// value escape its directive.
    pub fn host(host: impl Into<String>) -> laravel::Result<Self> {
        let host = host.into();
        validate_host(&host)?;
        Ok(Self::Host(host))
    }

    /// A scheme source such as `https`, `data`, or `blob`, with or
    /// without the trailing colon.
    ///
    /// # Errors
    ///
    /// Fails when the value is not a valid scheme: a letter followed
    /// by letters, digits, `+`, `-`, or `.`.
    pub fn scheme(scheme: impl Into<String>) -> laravel::Result<Self> {
        let scheme = scheme.into();
        let scheme = scheme.strip_suffix(':').unwrap_or(&scheme);
        let mut chars = scheme.chars();
        let valid = scheme.len() <= 64
            && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        if !valid {
            return Err(laravel::Error::msg(format!(
                "invalid CSP scheme `{scheme}`: a scheme is a letter followed by \
                 letters, digits, `+`, `-`, or `.`"
            )));
        }
        Ok(Self::Scheme(scheme.to_ascii_lowercase()))
    }

    /// A hash source for one exact inline script or style, such as
    /// the `sha256` of its contents in base64.
    ///
    /// # Errors
    ///
    /// Fails when the digest is not base64 of exactly the length
    /// the algorithm produces.
    pub fn hash(algorithm: HashAlgorithm, digest: impl Into<String>) -> laravel::Result<Self> {
        let digest = digest.into();
        // Base64 padding only ever trails the digest, at most two
        // characters; `====...` of the right length is not a hash.
        let padding = digest.len() - digest.trim_end_matches('=').len();
        let valid = digest.len() == algorithm.digest_len()
            && padding <= 2
            && digest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='));
        if !valid {
            return Err(laravel::Error::msg(format!(
                "invalid CSP {} hash: expected {} base64 characters",
                algorithm.as_str(),
                algorithm.digest_len()
            )));
        }
        Ok(Self::Hash { algorithm, digest })
    }

    /// Re-check a source, however it was constructed. The enum
    /// variants are public, so `Source::Host("x; script-src *")`
    /// can be built without going through [`Source::host`]; the
    /// policy builder runs this on every source it is given, so
    /// the validated-at-construction promise holds either way.
    ///
    /// # Errors
    ///
    /// Fails exactly where the matching constructor would.
    pub(crate) fn validate(&self) -> laravel::Result<()> {
        match self {
            Self::Keyword(_) | Self::AnyHost | Self::Nonce => Ok(()),
            Self::Host(host) => validate_host(host),
            Self::Scheme(scheme) => {
                // Stored without the colon; a colon here would
                // render as `https::`.
                if scheme.contains(':') {
                    return Err(laravel::Error::msg(format!(
                        "invalid CSP scheme `{scheme}`: store it without the colon"
                    )));
                }
                Self::scheme(scheme.clone()).map(|_| ())
            }
            Self::Hash { algorithm, digest } => Self::hash(*algorithm, digest.clone()).map(|_| ()),
        }
    }

    /// Render this source for the header. The nonce source needs the
    /// request's nonce; every other source ignores it. The nonce
    /// must be nonce-shaped, so a value carrying header syntax can
    /// never reach the policy through this path either.
    pub(crate) fn render(&self, nonce: Option<&str>) -> laravel::Result<String> {
        Ok(match self {
            Self::Keyword(keyword) => keyword.as_str().to_owned(),
            Self::AnyHost => "*".to_owned(),
            Self::Host(host) => host.clone(),
            Self::Scheme(scheme) => format!("{scheme}:"),
            Self::Hash { algorithm, digest } => {
                format!("'{}-{digest}'", algorithm.as_str())
            }
            Self::Nonce => {
                let nonce = nonce.ok_or_else(|| {
                    laravel::Error::msg(
                        "this CSP policy uses a nonce, but no nonce was supplied to render it",
                    )
                })?;
                if !crate::nonce::Nonce::is_valid(nonce) {
                    return Err(laravel::Error::msg(
                        "the CSP nonce supplied to render this policy is not \
                         nonce-shaped; generate one with Nonce::generate",
                    ));
                }
                format!("'nonce-{nonce}'")
            }
        })
    }
}

/// Validate a host source value. See [`Source::host`].
fn validate_host(host: &str) -> laravel::Result<()> {
    let reject = |why: &str| {
        Err(laravel::Error::msg(format!(
            "invalid CSP host source `{host}`: {why}"
        )))
    };
    if host.is_empty() {
        return reject("it is empty");
    }
    if host.len() > 2048 {
        return reject("it is overlong");
    }
    if host == "*" {
        return reject("use Source::AnyHost to allow any host on purpose");
    }
    // The characters that could end the directive, end the header,
    // or open a quoted keyword are never part of a host source.
    if host.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                ';' | ',' | '\'' | '"' | '\\' | '<' | '>' | '`' | '(' | ')'
            )
    }) {
        return reject(
            "it contains whitespace or header syntax; a host source is one \
             host, optionally with a scheme, port, or path",
        );
    }
    // A scheme part, when present, must be a real scheme.
    let rest = match host.split_once("://") {
        Some((scheme, rest)) => {
            Source::scheme(scheme).map_err(|_| {
                laravel::Error::msg(format!(
                    "invalid CSP host source `{host}`: `{scheme}` is not a valid scheme"
                ))
            })?;
            rest
        }
        None => host,
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() {
        return reject("it has no host");
    }
    // Userinfo has no place in a CSP source and only confuses which
    // host is being allowed.
    if authority.contains('@') {
        return reject("userinfo (`user@host`) is not allowed in a CSP source");
    }
    // Split the authority into host and port. A bracketed IPv6
    // literal (`[::1]:8080`) carries its colons inside the
    // brackets; anything else gets at most one colon, for the port.
    let (hostname, port) = if let Some(rest) = authority.strip_prefix('[') {
        let Some((inside, after)) = rest.split_once(']') else {
            return reject("the bracketed host part is not closed");
        };
        let port = match after {
            "" => None,
            _ => match after.strip_prefix(':') {
                Some(port) => Some(port),
                None => return reject("the host part is not a valid hostname"),
            },
        };
        if inside.is_empty()
            || !inside.contains(':')
            || !inside
                .chars()
                .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'))
        {
            return reject("the bracketed host part is not an IPv6 literal");
        }
        (inside, port)
    } else {
        let bare = authority.strip_prefix("*.").unwrap_or(authority);
        let (hostname, port) = match bare.split_once(':') {
            Some((hostname, port)) => (hostname, Some(port)),
            None => (bare, None),
        };
        if hostname.is_empty()
            || !hostname
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
            || hostname.starts_with(['-', '.'])
            || hostname.ends_with(['-', '.'])
            || hostname.contains("..")
        {
            return reject("the host part is not a valid hostname");
        }
        (hostname, port)
    };
    let _ = hostname;
    if let Some(port) = port {
        // `*` is the CSP wildcard port; a number must be a real
        // port, and a second colon (`example.com:80:90`) is not.
        let valid = port == "*"
            || (!port.is_empty()
                && port.chars().all(|c| c.is_ascii_digit())
                && port.parse::<u16>().is_ok());
        if !valid {
            return reject("the port part is not a valid port");
        }
    }
    Ok(())
}

/// Validate a reporting URL (`report-uri`, a `Reporting-Endpoints`
/// target). Shared by the policy builder so every URL that reaches a
/// header is checked the same way.
pub(crate) fn validate_report_url(url: &str, absolute_only: bool) -> laravel::Result<()> {
    let reject = |why: &str| {
        Err(laravel::Error::msg(format!(
            "invalid CSP report URL `{url}`: {why}"
        )))
    };
    if url.is_empty() {
        return reject("it is empty");
    }
    if url.len() > 2048 {
        return reject("it is overlong");
    }
    if url.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, ';' | ',' | '\'' | '"' | '\\' | '<' | '>')
    }) {
        return reject("it contains whitespace or header syntax");
    }
    let absolute = url.starts_with("https://") || url.starts_with("http://");
    if absolute {
        // Reuse the host rules for the authority part.
        let authority = url
            .split_once("://")
            .map(|(_, rest)| rest.split('/').next().unwrap_or_default())
            .unwrap_or_default();
        validate_host(authority).map_err(|_| {
            laravel::Error::msg(format!(
                "invalid CSP report URL `{url}`: the host part is not valid"
            ))
        })?;
    } else if absolute_only {
        return reject("it must be an absolute http:// or https:// URL");
    } else if !url.starts_with('/') || url.starts_with("//") {
        return reject("it must be an absolute http(s) URL or a path starting with `/`");
    }
    Ok(())
}

/// Validate a bare token such as a `report-to` group name or a
/// Trusted Types policy name.
pub(crate) fn validate_token(token: &str, what: &str) -> laravel::Result<()> {
    let valid = !token.is_empty()
        && token.len() <= 128
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '#'));
    if valid {
        Ok(())
    } else {
        Err(laravel::Error::msg(format!(
            "invalid CSP {what} `{token}`: use letters, digits, `-`, `_`, or `#`"
        )))
    }
}
