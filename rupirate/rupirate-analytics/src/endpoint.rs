//! Endpoint URL validation shared by the Data API base URL and the
//! OAuth token endpoint.
//!
//! Both URLs carry secrets (a bearer token, a signed JWT assertion), so
//! they must be `https`, or plain `http` only on a loopback host for a
//! local test double. Userinfo, query strings, and fragments are
//! rejected: they have no meaning for these endpoints and userinfo in
//! particular would put a password where error messages and logs can
//! echo it.

/// Validate a configured endpoint URL. `what` names it in the error,
/// e.g. `"Analytics base URL"`. The URL itself is never echoed back.
pub(crate) fn validate_endpoint_url(url: &str, what: &str) -> laravel::Result<()> {
    let err = |why: &str| laravel::Error::msg(format!("{what} {why}"));
    let url = url.trim();
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| err("must be an https URL (http is allowed only on loopback)"))?;
    if rest.contains(['?', '#']) {
        return Err(err("must not contain a query string or fragment"));
    }
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return Err(err("must not contain userinfo"));
    }
    if authority.is_empty()
        || authority
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(err("must name a host"));
    }
    // Host without the port. IPv6 literals keep their brackets.
    let host = if let Some(end) = authority.find(']') {
        &authority[..=end]
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    match scheme {
        "https" => Ok(()),
        "http" if loopback => Ok(()),
        _ => Err(err(
            "must be an https URL (http is allowed only on loopback)",
        )),
    }
}

/// Validate a `token_uri` from a credentials file. The signed
/// assertion is POSTed there, so unlike an operator-configured
/// token URL it may only name Google's own token hosts: a swapped
/// credentials file must not aim the assertion at an attacker's
/// HTTPS endpoint and harvest it.
pub(crate) fn validate_token_uri(url: &str, what: &str) -> laravel::Result<()> {
    validate_endpoint_url(url, what)?;
    let authority = url
        .trim()
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or_default())
        .unwrap_or_default();
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        host.as_str(),
        "oauth2.googleapis.com" | "accounts.google.com"
    ) {
        Ok(())
    } else {
        Err(laravel::Error::msg(format!(
            "{what} must be a Google token endpoint (oauth2.googleapis.com or accounts.google.com)"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_and_loopback_http_pass() {
        for url in [
            "https://analyticsdata.googleapis.com/v1beta",
            "https://oauth2.googleapis.com/token",
            "http://127.0.0.1:8080/v1beta",
            "http://localhost:9/token",
            "http://[::1]:8080/",
        ] {
            assert!(validate_endpoint_url(url, "X").is_ok(), "{url}");
        }
    }

    #[test]
    fn plaintext_remote_and_smuggled_parts_fail() {
        for url in [
            "http://analyticsdata.googleapis.com/v1beta",
            "http://169.254.169.254/latest/meta-data",
            "http://127.0.0.2:8080/v1beta",
            "http://127.1:8080/v1beta",
            "https://user:pass@example.com/",
            "https://example.com/?next=/admin",
            "https://example.com/#frag",
            "ftp://example.com/",
            "example.com",
            "https://",
            "https://exa mple.com/",
        ] {
            assert!(validate_endpoint_url(url, "X").is_err(), "{url}");
        }
    }

    #[test]
    fn token_uri_must_be_a_google_host() {
        assert!(validate_token_uri("https://oauth2.googleapis.com/token", "X").is_ok());
        assert!(validate_token_uri("https://accounts.google.com/o/oauth2/token", "X").is_ok());
        for url in [
            "https://evil.example/token",
            "https://oauth2.googleapis.com.evil.example/token",
            "http://127.0.0.1:8080/token",
        ] {
            assert!(validate_token_uri(url, "X").is_err(), "{url}");
        }
    }
}
