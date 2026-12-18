//! Host/URL parsing and the address policy that keeps a caller-supplied
//! host from becoming an SSRF primitive.

use std::net::IpAddr;

use crate::Error;

/// Split a URL, bare host, or `host:port` string into `(host, port)`.
/// Only `https` URLs (or a bare host) are accepted. The default port
/// is 443. IPv6 addresses must be bracketed (`https://[::1]:8443/`);
/// a bare `::1` is not a valid input.
pub(crate) fn parse_host_port(input: &str) -> Result<(String, u16), Error> {
    let invalid = |why: &str| Error::InvalidUrl(input.to_string(), why.to_string());
    let input = input.trim();
    if input.is_empty() {
        return Err(invalid("empty URL"));
    }
    // Backslashes and controls are where URL parsers disagree about the
    // host (`https://example.com\\@evil.com/`); refuse them outright.
    if input
        .chars()
        .any(|c| c == '\\' || c.is_control() || c == ' ')
    {
        return Err(invalid(
            "URL contains a backslash, space, or control character",
        ));
    }
    let after_scheme = match input.split_once("://") {
        Some((scheme, rest)) => {
            if !scheme.eq_ignore_ascii_case("https") {
                return Err(invalid("only https URLs (or a bare host) are accepted"));
            }
            rest
        }
        None => input,
    };
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    // Strip userinfo if present.
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if authority.is_empty() {
        return Err(invalid("missing host"));
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, rest) = bracketed
            .split_once(']')
            .ok_or_else(|| invalid("unclosed IPv6 bracket"))?;
        if host.is_empty() {
            return Err(invalid("missing host"));
        }
        if rest.is_empty() {
            return Ok((host.to_string(), 443));
        }
        let port = rest
            .strip_prefix(':')
            .ok_or_else(|| invalid("unexpected characters after IPv6 address"))?;
        let port = port.parse::<u16>().map_err(|_| invalid("invalid port"))?;
        if port == 0 {
            return Err(invalid("port must not be 0"));
        }
        return Ok((host.to_string(), port));
    }
    if authority.starts_with(':') {
        return Err(invalid("missing host"));
    }
    match authority.rsplit_once(':') {
        Some((host, port_str)) if !host.is_empty() => {
            if port_str.is_empty() {
                return Err(invalid("missing port after colon"));
            }
            let port = port_str
                .parse::<u16>()
                .map_err(|_| invalid("invalid port"))?;
            if port == 0 {
                return Err(invalid("port must not be 0"));
            }
            Ok((host.to_string(), port))
        }
        _ => Ok((authority.to_string(), 443)),
    }
}

/// Whether an address is not a public unicast address: private,
/// loopback, link-local (including the cloud metadata address
/// 169.254.169.254), CGNAT, documentation, benchmarking, multicast,
/// reserved, or unspecified. IPv4-mapped IPv6 addresses are judged by
/// the embedded IPv4 address, so `::ffff:127.0.0.1` cannot slip past.
pub(crate) fn is_non_public(addr: IpAddr) -> bool {
    match addr {
        IpAddr::V4(ip) => {
            let o = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || ip.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1])) // CGNAT 100.64/10
                || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0/24
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // benchmarking
                || o[0] >= 240 // reserved
        }
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return is_non_public(IpAddr::V4(v4));
            }
            let seg = ip.segments();
            // Transition forms embed an IPv4 address: judge the
            // embedded address, so NAT64/6to4/Teredo/compatible forms
            // of a private address cannot slip past.
            let embedded = if seg[..6] == [0x0064, 0xff9b, 0, 0, 0, 0] {
                Some([seg[6], seg[7]]) // NAT64 64:ff9b::/96
            } else if seg[0] == 0x2002 {
                Some([seg[1], seg[2]]) // 6to4 2002::/16
            } else if seg[..6] == [0; 6] {
                Some([seg[6], seg[7]]) // IPv4-compatible ::a.b.c.d
            } else {
                None
            };
            if let Some([hi, lo]) = embedded {
                let v4 =
                    std::net::Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
                if is_non_public(IpAddr::V4(v4)) {
                    return true;
                }
            }
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (seg[0] & 0xffc0) == 0xfe80 // link local fe80::/10
                || (seg[0] == 0x2001 && seg[1] == 0x0db8) // documentation
                || (seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0) // discard 100::/64
                || (seg[0] & 0xff00) == 0xff00
        }
    }
}
