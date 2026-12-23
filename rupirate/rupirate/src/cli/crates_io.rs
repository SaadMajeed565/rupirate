//! crates.io latest-version lookup, with offline fallback.
//!
//! `update` and `outdated` prefer the live crates.io answer and fall
//! back to the built-in registry version when the network is absent,
//! blocked, slow, or the user passes `--offline`. The fallback is
//! always reported, never silent: a command that could not check
//! says so, so "up to date" is never claimed on stale data alone
//! without the reader knowing which source spoke.

use std::time::Duration;

use super::version;

/// Where a latest-version answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    CratesIo,
    Registry,
}

/// Looks up the latest stable version of a crate. `None` means the
/// lookup failed or was skipped; callers fall back to the registry.
pub type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Checks whether one exact version of a crate exists on crates.io.
/// `Some(true)` exists, `Some(false)` definitely does not, `None`
/// means the check could not be made (offline, unreachable, or an
/// unexpected answer); callers must report `None` as unverified,
/// never as existence.
pub type VersionLookup<'a> = &'a dyn Fn(&str, &str) -> Option<bool>;

/// The real lookup: `GET https://crates.io/api/v1/crates/<crate>`
/// with a descriptive user agent and a short timeout, reading
/// `max_stable_version` from the response.
/// The one HTTP agent shape every lookup uses: HTTPS only, no
/// redirects followed (the crates.io API answers directly; a
/// redirect to another host or down to HTTP is never trusted with
/// a version answer), and a short global timeout.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .https_only(true)
        .max_redirects(0)
        .build()
        .into()
}

/// Crate names are interpolated into a URL path, so only the
/// crates.io name alphabet may reach it: no `/`, `?`, `#`, `@`,
/// `%`, or dot-segments can reshape the request.
fn valid_crate_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn lookup_latest(crate_name: &str) -> Option<String> {
    if !valid_crate_name(crate_name) {
        return None;
    }
    let url = format!("https://crates.io/api/v1/crates/{crate_name}");
    let mut response = agent()
        .get(&url)
        .header(
            "User-Agent",
            concat!("cargo-rupirate/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .ok()?;
    if response.status().as_u16() != 200 {
        return None;
    }
    // A crate record is kilobytes; cap the body well under ureq's
    // 10 MiB default so a hostile or broken response cannot make
    // the CLI buffer unbounded data.
    let body = response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .lossy_utf8(true)
        .read_to_string()
        .ok()?;
    parse_max_stable_version(&body)
}

/// The real version check: `GET
/// https://crates.io/api/v1/crates/<crate>/<version>`, which answers
/// `200` for a published version and `404` for one that does not
/// exist. A yanked version also answers `200` but cannot be
/// newly depended on, so its `yanked: true` flag counts as not
/// existing. Anything else (network failure, rate limit, server
/// error, an answer without a readable `yanked` flag) is `None`:
/// unverified, not nonexistent.
pub fn lookup_version_exists(crate_name: &str, version: &str) -> Option<bool> {
    if !valid_crate_name(crate_name)
        || version.split('.').count() != 3
        || version::parse(version).is_none()
    {
        return None;
    }
    let url = format!("https://crates.io/api/v1/crates/{crate_name}/{version}");
    match agent()
        .get(&url)
        .header(
            "User-Agent",
            concat!("cargo-rupirate/", env!("CARGO_PKG_VERSION")),
        )
        .call()
    {
        Ok(mut response) if response.status().as_u16() == 200 => {
            let body = response
                .body_mut()
                .with_config()
                .limit(2 * 1024 * 1024)
                .lossy_utf8(true)
                .read_to_string()
                .ok()?;
            match parse_version_yanked(&body) {
                Some(true) => Some(false),
                Some(false) => Some(true),
                None => None,
            }
        }
        Ok(_) => None,
        Err(ureq::Error::StatusCode(404)) => Some(false),
        Err(_) => None,
    }
}

/// Extract the `yanked` flag from a crates.io version response
/// (`{"version": {..., "yanked": false, ...}}`). Targeted
/// extraction like [`parse_max_stable_version`]: anything
/// unexpected is `None` (unverified), never a guess.
pub fn parse_version_yanked(body: &str) -> Option<bool> {
    let key = "\"yanked\"";
    let start = body.find(key)? + key.len();
    let rest = body[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    if let Some(rest) = rest.strip_prefix("true") {
        // The literal must end the value, not prefix a longer word.
        if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        Some(true)
    } else if let Some(rest) = rest.strip_prefix("false") {
        if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        Some(false)
    } else {
        None
    }
}

/// Extract `max_stable_version` from a crates.io crate response.
/// Deliberately a small targeted extraction rather than a JSON
/// dependency: the field is a plain string near the top of the
/// document, and anything unexpected returns `None` (fallback),
/// never a wrong version.
pub fn parse_max_stable_version(body: &str) -> Option<String> {
    let key = "\"max_stable_version\"";
    let start = body.find(key)? + key.len();
    let rest = body[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    let version = &rest[..end];
    // Sanity: an exact `major.minor.patch` release version, so a
    // shape change (or a hostile response: `1.2.3.4`, `01.2.3`, a
    // 23-digit component) degrades to the registry fallback
    // instead of garbage output or a downstream panic.
    if version.split('.').count() != 3 || version::parse(version).is_none() {
        return None;
    }
    Some(version.to_owned())
}

/// Resolve the latest version for a crate: live lookup first (unless
/// offline), registry version as the fallback.
pub fn latest(
    crate_name: &str,
    registry_version: &str,
    offline: bool,
    lookup: Lookup<'_>,
) -> (String, Source) {
    if !offline {
        if let Some(v) = lookup(crate_name) {
            // Defense in depth: never hand callers a "latest" that
            // is not a parseable release version, whatever the
            // lookup returned.
            if version::parse(&v).is_some() {
                return (v, Source::CratesIo);
            }
        }
    }
    (registry_version.to_owned(), Source::Registry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_max_stable_version() {
        let body = r#"{"crate":{"id":"rupirate","max_stable_version":"0.4.0","max_version":"0.5.0-beta.1"}}"#;
        assert_eq!(parse_max_stable_version(body).as_deref(), Some("0.4.0"));
        assert_eq!(parse_max_stable_version("{}"), None);
        assert_eq!(
            parse_max_stable_version(r#"{"max_stable_version":null}"#),
            None
        );
        assert_eq!(
            parse_max_stable_version(r#"{"max_stable_version":"x; rm -rf"}"#),
            None
        );
    }

    #[test]
    fn parses_version_yanked_flag() {
        assert_eq!(
            parse_version_yanked(r#"{"version":{"num":"0.1.0","yanked":true}}"#),
            Some(true)
        );
        assert_eq!(
            parse_version_yanked(r#"{"version":{"num":"0.1.0","yanked":false}}"#),
            Some(false)
        );
        assert_eq!(parse_version_yanked("{}"), None);
        assert_eq!(parse_version_yanked(r#"{"yanked":"yes"}"#), None);
        assert_eq!(parse_version_yanked(r#"{"yanked":trueish}"#), None);
    }
}
