//! The HTTP check: probe an allowlisted URL, SSRF-safe by shape.
//!
//! The guard is structural, not a filter on request input: URLs
//! come from operator configuration or code, every host must be
//! explicitly allowlisted, redirects are never followed (a 3xx is
//! a verdict, not a hop to somewhere unlisted), URL userinfo is
//! refused, private and link-local IP literal hosts are refused
//! unless explicitly allowed, the response body is never stored
//! or reported, and only the status code reaches the report.
//!
//! One residual remains and is documented rather than hidden: an
//! allowlisted hostname that resolves to a private address
//! (DNS rebinding) is not detected, because the framework client
//! exposes no resolver hook to pin the resolved address. The
//! allowlist is the control; allowlist only hosts you trust.

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::time::Duration;

use laravel::http::client;
use laravel::time::ToSpan;

use crate::check::{Check, CheckContext};
use crate::report::CheckOutcome;

/// Probe one URL and expect a 2xx status.
#[derive(Debug, Clone)]
pub struct HttpCheck {
    name: String,
    url: String,
    allowed_hosts: Vec<String>,
    allow_private: bool,
    timeout: Duration,
}

impl HttpCheck {
    /// Probe `url`, contacting it only when its host is in
    /// `allowed_hosts`. Private IP literal hosts also need
    /// `allow_private`. Construction never fails; a refused URL
    /// fails the check with the reason, without any request.
    #[must_use]
    pub fn new(
        url: impl Into<String>,
        allowed_hosts: Vec<String>,
        allow_private: bool,
        timeout: Duration,
    ) -> Self {
        Self {
            name: "http".to_owned(),
            url: url.into(),
            allowed_hosts: allowed_hosts
                .into_iter()
                .map(|host| host.trim().to_ascii_lowercase())
                .filter(|host| !host.is_empty())
                .collect(),
            allow_private,
            timeout,
        }
    }

    /// Name this probe, for registering several HTTP checks.
    #[must_use]
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }
}

impl Check for HttpCheck {
    fn name(&self) -> &str {
        &self.name
    }

    fn run<'a>(
        &'a self,
        _context: &'a CheckContext,
    ) -> Pin<Box<dyn Future<Output = CheckOutcome> + Send + 'a>> {
        Box::pin(async move {
            let host = match validate_http_url(&self.url, &self.allowed_hosts, self.allow_private) {
                Ok(host) => host,
                Err(reason) => {
                    return CheckOutcome::failed(format!("HTTP check URL refused: {reason}"));
                }
            };
            let millis = self.timeout.as_millis().clamp(100, 60_000) as i64;
            let response = client::get(&self.url)
                .redact_url()
                .configure_transport(|transport| {
                    transport.redirect(client::reqwest::redirect::Policy::none())
                })
                .timeout(millis.milliseconds())
                .send()
                .await;
            match response {
                Ok(response) => {
                    let status = response.status().as_u16();
                    // The body is dropped unread into the report:
                    // only the status and the allowlisted host are
                    // reported.
                    if (200..300).contains(&status) {
                        CheckOutcome::ok_with("HTTP probe succeeded")
                            .meta("host", host)
                            .meta("status", status)
                    } else {
                        CheckOutcome::failed("HTTP probe returned an unexpected status")
                            .meta("host", host)
                            .meta("status", status)
                    }
                }
                Err(error) => {
                    log::warn!("health HTTP check for {host} failed: {error}");
                    CheckOutcome::failed("HTTP probe could not be completed").meta("host", host)
                }
            }
        })
    }
}

/// Validate a probe URL against the allowlist. Returns the host.
///
/// # Errors
///
/// Returns a short reason when the URL is not `http`/`https`,
/// carries userinfo, has a host outside the allowlist, or names a
/// private, loopback, or link-local IP literal without
/// `allow_private`. No request is made for a refused URL.
pub fn validate_http_url(
    url: &str,
    allowed_hosts: &[String],
    allow_private: bool,
) -> Result<String, &'static str> {
    if url.chars().any(|c| c.is_control() || c == ' ' || c == '\\') {
        return Err("URL contains whitespace or control characters");
    }
    let (scheme, rest) = url.split_once("://").ok_or("URL has no scheme")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err("URL scheme must be http or https");
    }
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .filter(|part| !part.is_empty())
        .ok_or("URL has no host")?;
    if authority.contains('@') {
        return Err("URL must not carry userinfo");
    }
    let host = parse_host(authority).ok_or("URL host is malformed")?;
    let host_lower = host.to_ascii_lowercase();
    if !allowed_hosts
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&host_lower))
    {
        return Err("host is not in the allowlist");
    }
    // Numeric host forms (2130706433, 0x7f000001, 0177.0.0.1) are
    // interpreted as addresses by HTTP clients but do not parse
    // as IpAddr here. Refuse anything that is not a dotted quad
    // or a real hostname, allowlisted or not.
    if looks_like_numeric_host(&host_lower)
        && (host_lower.parse::<IpAddr>().is_err()
            || host_lower
                .split('.')
                .any(|label| label.len() > 1 && label.starts_with('0')))
    {
        return Err("host is a numeric address form");
    }
    if !allow_private {
        if let Ok(ip) = host_lower.parse::<IpAddr>() {
            if is_private_or_reserved(ip) {
                return Err("host is a private or reserved address");
            }
        }
    }
    Ok(host_lower)
}

/// Extract the host from an authority, handling `[ipv6]:port`.
fn parse_host(authority: &str) -> Option<&str> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        if tail.is_empty() || tail.starts_with(':') {
            return Some(host);
        }
        return None;
    }
    let host = authority.split(':').next()?;
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return None;
    }
    Some(host)
}

fn looks_like_numeric_host(host: &str) -> bool {
    host.split('.').all(|label| {
        !label.is_empty()
            && (label.chars().all(|c| c.is_ascii_digit())
                || label.strip_prefix("0x").is_some_and(|hex| {
                    !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit())
                }))
    })
}

fn is_private_or_reserved(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                // 100.64.0.0/10 shared address space.
                || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                // fe80::/10 link-local, fc00::/7 unique local.
                || (ip.segments()[0] & 0xffc0) == 0xfe80
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_private_or_reserved(IpAddr::V4(v4)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed() -> Vec<String> {
        vec!["api.example.com".to_owned(), "127.0.0.1".to_owned()]
    }

    #[test]
    fn allowlisted_public_host_passes() {
        assert_eq!(
            validate_http_url("https://api.example.com/health", &allowed(), false),
            Ok("api.example.com".to_owned())
        );
    }

    #[test]
    fn unlisted_and_malformed_urls_are_refused() {
        for url in [
            "https://evil.example.com/",
            "file:///etc/passwd",
            "gopher://api.example.com/",
            "https://user:pass@api.example.com/",
            "api.example.com/health",
            "https:///health",
        ] {
            assert!(
                validate_http_url(url, &allowed(), false).is_err(),
                "{url} must be refused"
            );
        }
    }

    #[test]
    fn private_literals_need_explicit_opt_in() {
        // Even allowlisted, a loopback literal is refused by default.
        assert!(validate_http_url("http://127.0.0.1:8080/", &allowed(), false).is_err());
        assert!(validate_http_url("http://127.0.0.1:8080/", &allowed(), true).is_ok());
        let metadata = vec!["169.254.169.254".to_owned()];
        assert!(
            validate_http_url("http://169.254.169.254/latest/meta-data/", &metadata, false)
                .is_err()
        );
        let v6 = vec!["::1".to_owned()];
        assert!(validate_http_url("http://[::1]/", &v6, false).is_err());
        assert!(validate_http_url("http://[::1]/", &v6, true).is_ok());
    }
}
