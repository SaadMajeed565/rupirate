//! IP address parsing and classification. A lookup starts here:
//! the address is normalized (IPv4-mapped IPv6 becomes IPv4) and
//! classified, and non-public addresses are answered honestly
//! instead of being sent to a provider that can only fail on them.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};

use crate::error::GeoIpError;

/// What kind of address this is. Only `Public` addresses have a
/// geography; everything else is answered locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IpClass {
    /// A routable public address.
    Public,
    /// RFC 1918 private, or IPv6 unique-local.
    Private,
    /// 100.64.0.0/10 shared address space (carrier-grade NAT).
    Shared,
    /// 127.0.0.0/8 or ::1.
    Loopback,
    /// 169.254.0.0/16 or fe80::/10.
    LinkLocal,
    /// Multicast groups, which have no single location.
    Multicast,
    /// Documentation ranges (192.0.2.0/24 and friends), benchmarking,
    /// and other reserved blocks.
    Reserved,
    /// 0.0.0.0 or ::, the unspecified address.
    Unspecified,
    /// 255.255.255.255.
    Broadcast,
}

impl IpClass {
    /// Whether a provider lookup makes sense for this class.
    #[must_use]
    pub fn is_public(self) -> bool {
        self == Self::Public
    }

    /// A short label for logs and the `geoip:lookup` command.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Shared => "shared",
            Self::Loopback => "loopback",
            Self::LinkLocal => "link-local",
            Self::Multicast => "multicast",
            Self::Reserved => "reserved",
            Self::Unspecified => "unspecified",
            Self::Broadcast => "broadcast",
        }
    }
}

/// Normalize an address for lookup and caching: an IPv4-mapped IPv6
/// address (`::ffff:203.0.113.5`) becomes the IPv4 address it means,
/// so both spellings share one cache entry and one provider answer.
#[must_use]
pub fn normalize(ip: IpAddr) -> IpAddr {
    ip.to_canonical()
}

/// Parse an IP address from text, strictly.
///
/// Surrounding whitespace and one pair of IPv6 brackets are
/// tolerated. Zone IDs (`fe80::1%eth0`), hostnames, leading-zero
/// IPv4 forms, and anything else the standard parser refuses are
/// errors, never guesses.
///
/// # Errors
///
/// Returns [`GeoIpError::InvalidIp`] for anything that is not one
/// IP address.
pub fn parse_ip(text: &str) -> Result<IpAddr, GeoIpError> {
    let text = text.trim();
    let text = text
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(text);
    if text.is_empty() || text.len() > 45 || text.contains('%') {
        return Err(GeoIpError::InvalidIp(text.to_owned()));
    }
    text.parse::<IpAddr>()
        .map(normalize)
        .map_err(|_| GeoIpError::InvalidIp(text.to_owned()))
}

/// Classify an address. The input is normalized first, so a mapped
/// private address classifies as private.
#[must_use]
pub fn classify(ip: IpAddr) -> IpClass {
    match normalize(ip) {
        IpAddr::V4(ip) => classify_v4(ip),
        IpAddr::V6(ip) => classify_v6(ip),
    }
}

fn classify_v4(ip: Ipv4Addr) -> IpClass {
    let [a, b, c, _] = ip.octets();
    if ip.is_unspecified() {
        IpClass::Unspecified
    } else if ip.is_loopback() {
        IpClass::Loopback
    } else if ip.is_private() {
        IpClass::Private
    } else if a == 100 && (64..=127).contains(&b) {
        IpClass::Shared
    } else if ip.is_link_local() {
        IpClass::LinkLocal
    } else if ip.is_multicast() {
        IpClass::Multicast
    } else if ip.is_broadcast() {
        IpClass::Broadcast
    } else if ip.is_documentation()
        || a == 0
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240
    {
        // 0.0.0.0/8 "this host", 192.0.0.0/24 protocol assignments,
        // 198.18.0.0/15 benchmarking, 240.0.0.0/4 reserved.
        IpClass::Reserved
    } else {
        IpClass::Public
    }
}

fn classify_v6(ip: Ipv6Addr) -> IpClass {
    let segments = ip.segments();
    if ip.is_unspecified() {
        IpClass::Unspecified
    } else if ip.is_loopback() {
        IpClass::Loopback
    } else if ip.is_unique_local() {
        IpClass::Private
    } else if ip.is_unicast_link_local() {
        IpClass::LinkLocal
    } else if ip.is_multicast() {
        IpClass::Multicast
    } else if segments[0] == 0x2002 {
        // 6to4 embeds an IPv4 address: judge the embedded one.
        let embedded = Ipv4Addr::new(
            (segments[1] >> 8) as u8,
            segments[1] as u8,
            (segments[2] >> 8) as u8,
            segments[2] as u8,
        );
        let class = classify_v4(embedded);
        if class == IpClass::Public {
            IpClass::Reserved
        } else {
            class
        }
    } else if (segments[0] == 0x2001
        && (segments[1] == 0x0db8
            || segments[1] == 0x0002
            || segments[1] == 0x0000
            || (segments[1] & 0xfff0) == 0x0010
            || (segments[1] & 0xfff0) == 0x0020))
        || (segments[0] == 0x0100 && segments[1] == 0 && segments[2] == 0 && segments[3] == 0)
        || (segments[0] == 0x3fff && (segments[1] & 0xf000) == 0)
    {
        // 2001:db8::/32 documentation, 2001:2::/48 benchmarking,
        // Teredo 2001::/32, ORCHID/ORCHIDv2, 100::/64 discard-only,
        // documentation 3fff::/20.
        IpClass::Reserved
    } else if segments[0] & 0xe000 != 0x2000 {
        // Outside 2000::/3 global unicast, nothing is a public
        // unicast address today.
        IpClass::Reserved
    } else {
        IpClass::Public
    }
}
