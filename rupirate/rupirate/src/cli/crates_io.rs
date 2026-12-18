//! crates.io latest-version lookup, with offline fallback.
//!
//! `update` and `outdated` prefer the live crates.io answer and fall
//! back to the built-in registry version when the network is absent,
//! blocked, slow, or the user passes `--offline`. The fallback is
//! always reported, never silent: a command that could not check
//! says so, so "up to date" is never claimed on stale data alone
//! without the reader knowing which source spoke.

use std::time::Duration;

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
pub fn lookup_latest(crate_name: &str) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let url = format!("https://crates.io/api/v1/crates/{crate_name}");
    let mut response = agent
        .get(&url)
        .header(
            "User-Agent",
            concat!("cargo-rupirate/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .ok()?;
    let body = response.body_mut().read_to_string().ok()?;
    parse_max_stable_version(&body)
}

/// The real version check: `GET
/// https://crates.io/api/v1/crates/<crate>/<version>`, which answers
/// `200` for a published version and `404` for one that does not
/// exist. Anything else (network failure, rate limit, server error)
/// is `None`: unverified, not nonexistent.
pub fn lookup_version_exists(crate_name: &str, version: &str) -> Option<bool> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let url = format!("https://crates.io/api/v1/crates/{crate_name}/{version}");
    match agent
        .get(&url)
        .header(
            "User-Agent",
            concat!("cargo-rupirate/", env!("CARGO_PKG_VERSION")),
        )
        .call()
    {
        Ok(response) if response.status().as_u16() == 200 => Some(true),
        Ok(_) => None,
        Err(ureq::Error::StatusCode(404)) => Some(false),
        Err(_) => None,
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
    // Sanity: digits and dots only, so a shape change in the API
    // degrades to the registry fallback instead of garbage output.
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_digit() || c == '.') {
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
            return (v, Source::CratesIo);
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
}
