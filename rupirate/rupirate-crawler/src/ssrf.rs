//! SSRF guards: which hosts may be fetched, and a DNS resolver that
//! enforces the same rule at connect time.
//!
//! The pre-flight check ([`host_block_reason`]) gives a clean error
//! before any connection, but on its own it has a time-of-check /
//! time-of-use hole: DNS could answer differently when the HTTP
//! client resolves the name again (DNS rebinding). [`PublicOnlyResolver`]
//! closes that hole by filtering the addresses the client actually
//! connects to.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use url::Url;

/// Whether an IP address is non-public: loopback, private (RFC-1918 /
/// unique-local), link-local, multicast, unspecified, CGNAT shared
/// address space, benchmarking, documentation (TEST-NET) and other
/// reserved ranges. Such addresses are never valid crawl targets on
/// the public internet.
pub(crate) fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let o = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                // 0.0.0.0/8 "this host on this network".
                || o[0] == 0
                // 100.64.0.0/10 CGNAT shared address space.
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                // 192.0.0.0/24 IETF protocol assignments (includes
                // 192.0.0.170/171 NAT64 well-known addresses).
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                // 192.88.99.0/24 deprecated 6to4 relay anycast.
                || (o[0] == 192 && o[1] == 88 && o[2] == 99)
                // Reserved 240.0.0.0/4.
                || o[0] >= 240
                // Benchmarking 198.18.0.0/15.
                || (o[0] == 198 && (18..=19).contains(&o[1]))
        }
        IpAddr::V6(ip) => {
            // Loopback / multicast / unspecified first: `to_ipv4`
            // maps `::1` to the IPv4-compatible `0.0.0.1`, which
            // the IPv4 checks below would also call non-public,
            // but keep the explicit check for clarity.
            if ip.is_loopback() || ip.is_multicast() || ip.is_unspecified() {
                return true;
            }
            // IPv4-mapped and IPv4-compatible addresses
            // (`::ffff:127.0.0.1`, `::127.0.0.1`) hide an IPv4
            // address inside an IPv6 literal; check the IPv4
            // address, or the mapping is an SSRF bypass.
            if let Some(v4) = ip.to_ipv4() {
                return is_non_public_ip(IpAddr::V4(v4));
            }
            let seg = ip.segments();
            // Embedded-IPv4 forms: judge the embedded address, or
            // the embedding is an SSRF bypass (NAT64
            // 64:ff9b::a9fe:a9fe reaches the cloud metadata address
            // through a translator; 6to4/Teredo likewise). The
            // local-use NAT64 prefix 64:ff9b:1::/48 is never a
            // public destination.
            let embedded = |hi: u16, lo: u16| {
                is_non_public_ip(IpAddr::V4(std::net::Ipv4Addr::new(
                    (hi >> 8) as u8,
                    (hi & 0xff) as u8,
                    (lo >> 8) as u8,
                    (lo & 0xff) as u8,
                )))
            };
            if seg[..3] == [0x0064, 0xff9b, 0x0001] {
                return true;
            }
            if seg[..6] == [0x0064, 0xff9b, 0, 0, 0, 0] {
                return embedded(seg[6], seg[7]);
            }
            if seg[0] == 0x2002 {
                return embedded(seg[1], seg[2]);
            }
            if seg[0] == 0x2001 && seg[1] == 0 {
                // Teredo: server in seg[2..4], client IPv4 XORed
                // with 0xffffffff in seg[6..8]; judge both.
                return embedded(seg[2], seg[3]) || embedded(seg[6] ^ 0xffff, seg[7] ^ 0xffff);
            }
            // IPv4-translated ::ffff:0:a.b.c.d (RFC 2765).
            if seg[..4] == [0, 0, 0, 0] && seg[4] == 0xffff && seg[5] == 0 {
                return embedded(seg[6], seg[7]);
            }
            // Documentation 3fff::/20.
            if seg[0] == 0x3fff && (seg[1] & 0xf000) == 0 {
                return true;
            }
            // Unique-local fc00::/7.
            (seg[0] & 0xfe00) == 0xfc00
                // Link-local fe80::/10.
                || (seg[0] & 0xffc0) == 0xfe80
                // Documentation 2001:db8::/32.
                || (seg[0] == 0x2001 && seg[1] == 0x0db8)
                // Benchmarking 2001:2::/48.
                || (seg[0] == 0x2001 && seg[1] == 0x0002)
                // ORCHID 2001:10::/28 and ORCHIDv2 2001:20::/28.
                || (seg[0] == 0x2001 && (seg[1] & 0xfff0) == 0x0010)
                || (seg[0] == 0x2001 && (seg[1] & 0xfff0) == 0x0020)
                // SRv6 SIDs 5f00::/16.
                || seg[0] == 0x5f00
                // Discard-only 100::/64.
                || (seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0)
                // Site-local fec0::/10 (deprecated, still routed
                // privately by some stacks).
                || (seg[0] & 0xffc0) == 0xfec0
        }
    }
}

/// Why `url` must not be fetched, or `None` when it is a public
/// HTTP(S) URL. Checks the scheme, IP literals, and, for hostnames,
/// every address the name resolves to (fail-closed: unresolvable
/// names are blocked).
pub(crate) fn host_block_reason(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Some(format!("unsupported scheme {}", url.scheme()));
    }
    let port = url.port_or_known_default().unwrap_or(80);
    // Match on `url.host()`, not `host_str()`: the latter returns
    // IPv6 literals with brackets ("[::1]"), which never parses as
    // an `IpAddr`, so IPv6 literals used to fall through to DNS
    // resolution instead of the literal check.
    match url.host()? {
        url::Host::Ipv4(ip) => {
            if is_non_public_ip(IpAddr::V4(ip)) {
                return Some(format!("IP {ip} is non-public"));
            }
            None
        }
        url::Host::Ipv6(ip) => {
            if is_non_public_ip(IpAddr::V6(ip)) {
                return Some(format!("IP {ip} is non-public"));
            }
            None
        }
        url::Host::Domain(host) => match (host, port).to_socket_addrs() {
            Ok(addrs) => {
                let mut resolved = false;
                for addr in addrs {
                    resolved = true;
                    if is_non_public_ip(addr.ip()) {
                        return Some(format!("{host} resolves to non-public {addr}"));
                    }
                }
                if resolved {
                    None
                } else {
                    Some(format!("{host} did not resolve"))
                }
            }
            Err(_) => Some(format!("{host} did not resolve")),
        },
    }
}

/// Whether a redirect to `url` may be followed. Non-HTTP(S)
/// targets are never followed, even when private hosts are allowed.
pub(crate) fn redirect_allowed(url: &Url, allow_private: bool) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    if allow_private {
        return true;
    }
    host_block_reason(url).is_none()
}

/// A reqwest DNS resolver that only ever hands the client public
/// addresses. This is the connect-time half of the SSRF guard: even
/// if a name rebinds between the pre-flight check and the connect,
/// the private address is filtered out here and the connection
/// fails instead of reaching it.
#[derive(Debug, Default)]
pub(crate) struct PublicOnlyResolver;

impl reqwest::dns::Resolve for PublicOnlyResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        // Resolve eagerly (the blocking client runs this on its
        // runtime thread, the same place reqwest's own resolver
        // would block on getaddrinfo), then return a ready future.
        let result: Result<Vec<SocketAddr>, Box<dyn std::error::Error + Send + Sync>> =
            match (host.as_str(), 0).to_socket_addrs() {
                Ok(addrs) => {
                    let public: Vec<SocketAddr> =
                        addrs.filter(|addr| !is_non_public_ip(addr.ip())).collect();
                    if public.is_empty() {
                        Err(format!("{host} resolves only to non-public addresses").into())
                    } else {
                        Ok(public)
                    }
                }
                Err(e) => Err(Box::new(e)),
            };
        Box::pin(
            async move { result.map(|addrs| Box::new(addrs.into_iter()) as reqwest::dns::Addrs) },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_public_ranges_are_blocked() {
        for url in [
            "http://100.64.0.1/",
            "http://100.127.255.255/",
            "http://192.0.2.1/",
            "http://198.51.100.1/",
            "http://203.0.113.1/",
            "http://192.0.0.170/",
            "http://0.0.0.1/",
            "http://255.255.255.255/",
            "http://[2001:db8::1]/",
            "http://[fd00::1]/",
            "http://[fe80::1]/",
            "http://[fec0::1]/",
            // Teredo client 127.0.0.1 XORed: 80ff:fffe, public server.
            "http://[2001:0:808:808::80ff:fffe]/",
            "http://[::ffff:0:127.0.0.1]/",
            "http://[3fff::1]/",
        ] {
            let parsed = Url::parse(url).unwrap();
            assert!(
                host_block_reason(&parsed).is_some(),
                "{url} must be blocked"
            );
        }
        for url in [
            "http://100.128.0.1/",
            "http://8.8.8.8/",
            "http://[2606:4700:4700::1111]/",
        ] {
            let parsed = Url::parse(url).unwrap();
            assert!(
                host_block_reason(&parsed).is_none(),
                "{url} must be allowed"
            );
        }
    }
}
