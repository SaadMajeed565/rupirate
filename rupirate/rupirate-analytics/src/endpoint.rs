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
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.starts_with("127.");
    match scheme {
        "https" => Ok(()),
        "http" if loopback => Ok(()),
        _ => Err(err(
            "must be an https URL (http is allowed only on loopback)",
        )),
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
}
