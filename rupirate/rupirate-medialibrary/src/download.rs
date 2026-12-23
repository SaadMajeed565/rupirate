//! Fetching a remote file for `add_media_from_url`, with the same
//! SSRF guard as `rupirate-crawler`: only `http(s)` URLs, and the host
//! must resolve to public addresses only — loopback, RFC-1918,
//! link-local, and cloud-metadata addresses are rejected before any
//! connection is attempted, including on redirects. Private hosts can
//! be allowed explicitly (for tests against a local server, or an
//! intranet source the app trusts) via
//! `MediaLibrary::with_url_fetch_allow_private_hosts`.
//!
//! DNS is resolved twice — once for the guard, once by the HTTP
//! client — so a rebinding attack between the check and the fetch is
//! still theoretically possible; the guard raises the bar the same
//! way the crawler's does, it does not close the TOCTOU window.

use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::time::Duration;

use futures_util::StreamExt;
use laravel::http::client;
use url::Url;

/// Per-request timeout for a URL fetch.
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);
/// Total budget for a URL fetch including redirects.
const FETCH_TOTAL_TIMEOUT: Duration = Duration::from_secs(30);

/// Whether an IP address is non-public: loopback, private (RFC-1918 /
/// unique-local), link-local, multicast, unspecified, reserved, or
/// benchmarking (CGNAT) space. Mirrors `rupirate-crawler`.
fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let o = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_unspecified()
                // Reserved 240.0.0.0/4, benchmarking 198.18.0.0/15,
                // CGNAT shared address space 100.64.0.0/10, the
                // documentation TEST-NETs, and 192.0.0.0/24 (IETF
                // protocol assignments) are not public destinations
                // either (no stable std helpers for these yet).
                || o[0] >= 240
                // 0.0.0.0/8 ("this host"): 0.0.0.1 and friends route
                // to the local host on several stacks, not just the
                // unspecified 0.0.0.0 the std check catches.
                || o[0] == 0
                // 192.88.99.0/24, the deprecated 6to4 relay anycast.
                || (o[0] == 192 && o[1] == 88 && o[2] == 99)
                || (o[0] == 198 && (18..=19).contains(&o[1]))
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)
        }
        IpAddr::V6(ip) => {
            // Loopback, multicast, and unspecified are non-public
            // before any unwrapping: ::1 and :: must not fall
            // through to the compatible-form check below.
            if ip.is_loopback() || ip.is_multicast() || ip.is_unspecified() {
                return true;
            }
            // An IPv4-mapped address IS its IPv4 address
            // (::ffff:127.0.0.1 is 127.0.0.1); a DNS name resolving
            // to one must be judged by the v4 rules, or the guard
            // is bypassed. Same for the IPv4-compatible form
            // ::127.0.0.1 (first six segments zero).
            if let Some(v4) = ip.to_ipv4_mapped() {
                return is_non_public_ip(IpAddr::V4(v4));
            }
            let segments = ip.segments();
            if segments[..6] == [0; 6] {
                let v4 = Ipv4Addr::new(
                    (segments[6] >> 8) as u8,
                    (segments[6] & 0xff) as u8,
                    (segments[7] >> 8) as u8,
                    (segments[7] & 0xff) as u8,
                );
                return is_non_public_ip(IpAddr::V4(v4));
            }
            // NAT64 (64:ff9b::/96 and the local-use 64:ff9b:1::/48)
            // and 6to4 (2002::/16) embed an IPv4 address; judge the
            // embedded address, or 64:ff9b::a9fe:a9fe reaches the
            // cloud metadata address through a translator.
            if segments[..3] == [0x0064, 0xff9b, 0x0001] {
                // Local-use NAT64 is never a public destination
                // (its embedding layout differs from the /96 form).
                return true;
            }
            if segments[..6] == [0x0064, 0xff9b, 0, 0, 0, 0] {
                let v4 = Ipv4Addr::new(
                    (segments[6] >> 8) as u8,
                    (segments[6] & 0xff) as u8,
                    (segments[7] >> 8) as u8,
                    (segments[7] & 0xff) as u8,
                );
                return is_non_public_ip(IpAddr::V4(v4));
            }
            if segments[0] == 0x2002 {
                let v4 = Ipv4Addr::new(
                    (segments[1] >> 8) as u8,
                    (segments[1] & 0xff) as u8,
                    (segments[2] >> 8) as u8,
                    (segments[2] & 0xff) as u8,
                );
                return is_non_public_ip(IpAddr::V4(v4));
            }
            // Teredo (2001::/32) embeds the server IPv4 in segments
            // 1-2; judge it like the NAT64/6to4 embeddings above.
            if segments[0] == 0x2001 && segments[1] == 0 {
                let v4 = Ipv4Addr::new(
                    (segments[2] >> 8) as u8,
                    (segments[2] & 0xff) as u8,
                    (segments[3] >> 8) as u8,
                    (segments[3] & 0xff) as u8,
                );
                return is_non_public_ip(IpAddr::V4(v4));
            }
            // Discard-only 100::/64, benchmarking 2001:2::/48,
            // ORCHID 2001:10::/28 and ORCHIDv2 2001:20::/28, and
            // SRv6 SIDs 5f00::/16 are not public destinations.
            if (segments[0] == 0x0100 && segments[1] == 0 && segments[2] == 0 && segments[3] == 0)
                || (segments[0] == 0x2001 && segments[1] == 0x0002)
                || (segments[0] == 0x2001 && (segments[1] & 0xfff0) == 0x0010)
                || (segments[0] == 0x2001 && (segments[1] & 0xfff0) == 0x0020)
                || segments[0] == 0x5f00
            {
                return true;
            }
            // Unique-local fc00::/7.
            (segments[0] & 0xfe00) == 0xfc00
                // Link-local fe80::/10 and deprecated site-local
                // fec0::/10.
                || (segments[0] & 0xffc0) == 0xfe80
                || (segments[0] & 0xffc0) == 0xfec0
                // Documentation 2001:db8::/32.
                || (segments[0] == 0x2001 && segments[1] == 0x0db8)
        }
    }
}

/// Why `url` must not be fetched, or `None` when it is a public
/// HTTP(S) URL. Checks the scheme, IP literals, and — for hostnames —
/// every address the name resolves to (fail-closed: unresolvable
/// names are blocked, so DNS rebinding cannot smuggle a private
/// address past the check). Mirrors `rupirate-crawler`.
fn host_block_reason(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Some(format!("unsupported scheme {}", url.scheme()));
    }
    let port = url.port_or_known_default().unwrap_or(80);
    // Use the parsed host, not `host_str()`: the string form of an
    // IPv6 literal keeps its brackets ("[::1]"), which neither
    // `IpAddr` parsing nor `to_socket_addrs` accepts, so every IPv6
    // literal used to fail closed as "did not resolve" — blocking
    // legitimate public IPv6 hosts, and hiding the fact that the IP
    // checks never ran on them.
    match url.host() {
        Some(url::Host::Ipv4(ip)) => {
            let ip = IpAddr::V4(ip);
            if is_non_public_ip(ip) {
                Some(format!("IP {ip} is non-public"))
            } else {
                None
            }
        }
        Some(url::Host::Ipv6(ip)) => {
            let ip = IpAddr::V6(ip);
            if is_non_public_ip(ip) {
                Some(format!("IP {ip} is non-public"))
            } else {
                None
            }
        }
        Some(url::Host::Domain(name)) => match (name, port).to_socket_addrs() {
            Ok(addrs) => {
                let mut resolved = false;
                for addr in addrs {
                    resolved = true;
                    if is_non_public_ip(addr.ip()) {
                        return Some(format!("{name} resolves to non-public {addr}"));
                    }
                }
                if resolved {
                    None
                } else {
                    Some(format!("{name} did not resolve"))
                }
            }
            Err(_) => Some(format!("{name} did not resolve")),
        },
        None => Some("the URL has no host".to_string()),
    }
}

/// A fetched remote file: its bytes, the `Content-Type` the server
/// sent (if any), and the file name taken from the URL path.
pub struct FetchedFile {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
    pub file_name: String,
}

/// Fetch `url` with the SSRF guard, a timeout, and a size cap.
///
/// - Only `http(s)` URLs; private hosts are rejected unless
///   `allow_private_hosts` is set.
/// - Redirects are re-checked with the same guard: a public URL that
///   redirects to a loopback / metadata address is stopped.
/// - The body is streamed and the download aborts once it exceeds
///   `max_bytes`.
/// - Non-2xx responses are rejected.
pub async fn fetch_url(
    url: &str,
    max_bytes: u64,
    allow_private_hosts: bool,
) -> laravel::Result<FetchedFile> {
    // Error messages name the origin only, never the full URL: a
    // caller-supplied URL can carry credentials or a signed query
    // string, and errors get logged and returned to clients.
    let parsed = Url::parse(url).map_err(|e| laravel::Error::msg(format!("invalid URL: {e}")))?;
    let origin = redacted_origin(&parsed);
    // The scheme check always runs. Allowing private hosts opts out
    // of the address guard for a trusted intranet source; it must
    // not also turn the fetcher into a file:// or gopher:// client.
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(laravel::Error::msg(format!(
            "refusing to fetch {origin}: unsupported scheme {}",
            parsed.scheme()
        )));
    }
    if !allow_private_hosts {
        if let Some(reason) = host_block_reason(&parsed) {
            return Err(laravel::Error::msg(format!(
                "refusing to fetch {origin}: {reason}"
            )));
        }
    }
    let file_name = file_name_from_url(&parsed);
    let response = client::get(url)
        .timeout(FETCH_TIMEOUT)
        .total_timeout(FETCH_TOTAL_TIMEOUT)
        .configure_transport(move |transport| {
            transport.redirect(client::reqwest::redirect::Policy::custom(move |attempt| {
                if allow_private_hosts {
                    return attempt.follow();
                }
                match host_block_reason(attempt.url()) {
                    Some(_) => attempt.stop(),
                    None => attempt.follow(),
                }
            }))
        })
        .stream()
        .await
        // The client error is not echoed: reqwest-style errors embed
        // the full URL, credentials and signed query included.
        .map_err(|_| laravel::Error::msg(format!("failed to fetch {origin}")))?;
    if !response.successful() {
        return Err(laravel::Error::msg(format!(
            "fetching {origin} returned HTTP {}",
            response.status()
        )));
    }
    let content_type = response.header("content-type").map(str::to_string);
    let mut bytes: Vec<u8> = Vec::new();
    let mut chunks = response.chunks();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|_| laravel::Error::msg(format!("failed to fetch {origin}")))?;
        if bytes.len() as u64 + chunk.len() as u64 > max_bytes {
            return Err(laravel::Error::msg(format!(
                "downloaded file exceeds the {max_bytes} byte limit"
            )));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(FetchedFile {
        bytes,
        content_type,
        file_name,
    })
}

/// `scheme://host[:port]` for error messages, with userinfo, path,
/// and query stripped so credentials and signed URLs never leak
/// into logs or client-facing errors.
fn redacted_origin(url: &Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{}://{}:{}", url.scheme(), host, port),
        (Some(host), None) => format!("{}://{}", url.scheme(), host),
        (None, _) => format!("{}://", url.scheme()),
    }
}

/// The file name taken from a URL's path: its last segment, or
/// `"file"` when the path ends in a slash or is empty.
fn file_name_from_url(url: &Url) -> String {
    url.path_segments()
        .and_then(|mut segments| segments.next_back())
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            // URL-decode the segment best-effort; a segment that does
            // not decode stays as-is and is sanitized on store.
            urlencoding_free(segment)
        })
        .unwrap_or_else(|| "file".to_string())
}

/// Percent-decode a URL path segment without adding a dependency:
/// `%XX` sequences become the byte, `+` stays a plus (path segments
/// do not use `+` for space).
fn urlencoding_free(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let decoded = if bytes[i] == b'%' && i + 2 < bytes.len() {
            std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        } else {
            None
        };
        if let Some(byte) = decoded {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssrf_guard_blocks_private_hosts() {
        // IP literals.
        assert!(host_block_reason(&Url::parse("http://127.0.0.1/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://10.0.0.5/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://192.168.1.1/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://169.254.169.254/latest").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[::1]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[fc00::1]/x").unwrap()).is_some());
        // IPv4-mapped IPv6 literals must be blocked too (re-read
        // finding F2): ::ffff:127.0.0.1 IS 127.0.0.1.
        assert!(host_block_reason(&Url::parse("http://[::ffff:127.0.0.1]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[::ffff:10.0.0.5]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[::ffff:7f00:1]/x").unwrap()).is_some());
        // A mapped public address still passes.
        assert!(
            host_block_reason(&Url::parse("http://[::ffff:93.184.216.34]/x").unwrap()).is_none()
        );
        // The IPv4-compatible form is the same address too.
        assert!(host_block_reason(&Url::parse("http://[::7f00:1]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[::5db8:d822]/x").unwrap()).is_none());
        // A public IPv6 literal passes the guard now (it used to be
        // blocked as "did not resolve" because host_str() keeps the
        // brackets, which no resolver accepts).
        assert!(
            host_block_reason(&Url::parse("http://[2606:4700:4700::1111]/x").unwrap()).is_none()
        );
        // Public IP literal passes the guard.
        assert!(host_block_reason(&Url::parse("http://93.184.216.34/x").unwrap()).is_none());
        // Non-HTTP schemes are rejected.
        assert!(host_block_reason(&Url::parse("file:///etc/passwd").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("gopher://example.com/x").unwrap()).is_some());
        // CGNAT, documentation, NAT64-embedded, and 6to4-embedded
        // private addresses are non-public too.
        assert!(host_block_reason(&Url::parse("http://100.64.0.1/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://192.0.2.1/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[64:ff9b::a9fe:a9fe]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[2002:7f00:1::]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[2001:db8::1]/x").unwrap()).is_some());
        // 0.0.0.0/8 and Teredo/discard/benchmarking embeddings.
        assert!(host_block_reason(&Url::parse("http://0.0.0.1/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[2001:0:7f00:1::]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[100::1]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[2001:2::1]/x").unwrap()).is_some());
        assert!(host_block_reason(&Url::parse("http://[5f00::1]/x").unwrap()).is_some());
        // Errors never echo credentials or query strings.
        let secret = Url::parse("https://user:pass@example.com/a?token=abc").unwrap();
        assert_eq!(redacted_origin(&secret), "https://example.com");
        // Unresolvable names fail closed.
        assert!(host_block_reason(&Url::parse("http://nonexistent.invalid/x").unwrap()).is_some());
    }

    #[test]
    fn file_names_come_from_the_url_path() {
        assert_eq!(
            file_name_from_url(&Url::parse("https://example.com/a/photo.png").unwrap()),
            "photo.png"
        );
        assert_eq!(
            file_name_from_url(&Url::parse("https://example.com/a/my%20photo.png").unwrap()),
            "my photo.png"
        );
        assert_eq!(
            file_name_from_url(&Url::parse("https://example.com/a/").unwrap()),
            "file"
        );
        assert_eq!(
            file_name_from_url(&Url::parse("https://example.com").unwrap()),
            "file"
        );
    }
}
