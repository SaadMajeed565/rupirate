use std::net::IpAddr;

use url::{Host, Url};

use crate::error::WebhookError;

/// Which destinations a webhook may be sent to.
///
/// The default is the safe one for user-supplied URLs: HTTPS only,
/// and no private, loopback, link-local, multicast, unspecified, or
/// reserved IP literals, no `localhost` names, and no single-label intranet names. That is the SSRF
/// boundary: a tenant who can register a webhook URL cannot point
/// your server at its own metadata endpoint or internal services.
///
/// Two limits are honest ones. A public hostname that resolves to a
/// private address (DNS rebinding) is not caught here, because the
/// framework HTTP client resolves names itself and offers no way to
/// pin the checked address; run egress controls if that threat is
/// in scope. And redirects are never followed (the sender refuses
/// them), so a public URL cannot bounce the delivery inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DestinationPolicy {
    allow_http: bool,
    allow_private: bool,
}

impl DestinationPolicy {
    /// The default policy: HTTPS, public destinations only.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also allow plain HTTP. Signatures still protect integrity,
    /// but the payload crosses the network in clear text. Intended
    /// for local development receivers.
    pub fn allow_http(mut self) -> Self {
        self.allow_http = true;
        self
    }

    /// Also allow private, loopback, and link-local destinations.
    /// Only for destinations your own code chooses, never for
    /// user-supplied URLs.
    pub fn allow_private(mut self) -> Self {
        self.allow_private = true;
        self
    }

    pub fn allows_http(&self) -> bool {
        self.allow_http
    }

    pub fn allows_private(&self) -> bool {
        self.allow_private
    }

    /// Check `raw` and return the parsed destination. Error
    /// messages name the host at most, never the path or query.
    pub fn check(&self, raw: &str) -> Result<Destination, WebhookError> {
        if raw.len() > 2048 {
            return Err(WebhookError::DestinationRefused(
                "the URL is longer than 2048 bytes".to_owned(),
            ));
        }
        let url = Url::parse(raw)
            .map_err(|_| WebhookError::DestinationRefused("the URL does not parse".to_owned()))?;
        match url.scheme() {
            "https" => {}
            "http" if self.allow_http => {}
            "http" => {
                return Err(WebhookError::DestinationRefused(
                    "plain http destinations are refused; use https or allow http explicitly"
                        .to_owned(),
                ));
            }
            other => {
                return Err(WebhookError::DestinationRefused(format!(
                    "the `{other}` scheme is refused; webhooks go over https"
                )));
            }
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(WebhookError::DestinationRefused(
                "URLs with embedded credentials are refused".to_owned(),
            ));
        }
        if url.fragment().is_some() {
            return Err(WebhookError::DestinationRefused(
                "URLs with a fragment are refused".to_owned(),
            ));
        }
        let host = url
            .host()
            .ok_or_else(|| WebhookError::DestinationRefused("the URL has no host".to_owned()))?;
        let host_display = match &host {
            Host::Domain(domain) => {
                let domain = domain.trim_end_matches('.').to_ascii_lowercase();
                if !self.allow_private
                    && (domain == "localhost"
                        || domain.ends_with(".localhost")
                        || domain.ends_with(".local")
                        || domain.ends_with(".internal")
                        || domain.ends_with(".home.arpa")
                        || !domain.contains('.'))
                {
                    return Err(WebhookError::DestinationRefused(format!(
                        "the host `{domain}` is a local name"
                    )));
                }
                domain
            }
            Host::Ipv4(ip) => {
                self.check_ip(IpAddr::V4(*ip))?;
                ip.to_string()
            }
            Host::Ipv6(ip) => {
                self.check_ip(IpAddr::V6(*ip))?;
                format!("[{ip}]")
            }
        };
        Ok(Destination {
            url: url.to_string(),
            host: host_display,
        })
    }

    fn check_ip(&self, ip: IpAddr) -> Result<(), WebhookError> {
        // IPv4-mapped IPv6 forms are judged by the IPv4 address
        // inside them, so `::ffff:127.0.0.1` cannot smuggle
        // loopback past the check. The same goes for the NAT64
        // well-known prefix (64:ff9b::/96), 6to4 (2002::/16), and
        // Teredo (2001:0000::/32), which embed an IPv4 address a
        // translator could route to.
        let ip = match ip {
            IpAddr::V6(v6) => {
                let s = v6.segments();
                let embedded = v6.to_ipv4_mapped().or_else(|| {
                    if s[0..6] == [0, 0, 0, 0, 0, 0] && !(s[6] == 0 && s[7] <= 1) {
                        // IPv4-compatible ::a.b.c.d: judged by the
                        // embedded address, so ::127.0.0.1 cannot
                        // smuggle loopback. :: and ::1 keep their
                        // IPv6 meaning (unspecified / loopback).
                        Some(std::net::Ipv4Addr::new(
                            (s[6] >> 8) as u8,
                            s[6] as u8,
                            (s[7] >> 8) as u8,
                            s[7] as u8,
                        ))
                    } else if s[0..4] == [0, 0, 0, 0] && s[4] == 0xffff && s[5] == 0 {
                        // IPv4-translated ::ffff:0:0/96.
                        Some(std::net::Ipv4Addr::new(
                            (s[6] >> 8) as u8,
                            s[6] as u8,
                            (s[7] >> 8) as u8,
                            s[7] as u8,
                        ))
                    } else if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
                        Some(std::net::Ipv4Addr::new(
                            (s[6] >> 8) as u8,
                            s[6] as u8,
                            (s[7] >> 8) as u8,
                            s[7] as u8,
                        ))
                    } else if s[0] == 0x2002 {
                        Some(std::net::Ipv4Addr::new(
                            (s[1] >> 8) as u8,
                            s[1] as u8,
                            (s[2] >> 8) as u8,
                            s[2] as u8,
                        ))
                    } else {
                        None
                    }
                });
                match embedded {
                    Some(v4) => IpAddr::V4(v4),
                    None => IpAddr::V6(v6),
                }
            }
            v4 => v4,
        };
        // Multicast, unspecified, broadcast, documentation, and
        // reserved addresses are never webhook destinations, even
        // with the private opt-in: that opt-in is for loopback and
        // LAN receivers, not for spraying packets.
        let never = match ip {
            IpAddr::V4(v4) => {
                v4.is_multicast()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_documentation()
                    || v4.octets()[0] >= 240
            }
            IpAddr::V6(v6) => {
                v6.is_multicast()
                    || v6.is_unspecified()
                    || (v6.segments()[0] == 0x2001 && v6.segments()[1] == 0x0db8)
                    || (v6.segments()[0] == 0x2001 && v6.segments()[1] == 0x0000)
                    // Benchmarking, ORCHID, SRv6 SIDs, discard-only,
                    // and documentation ranges are never destinations.
                    || (v6.segments()[0] == 0x2001 && v6.segments()[1] == 0x0002)
                    || (v6.segments()[0] == 0x2001
                        && (0x0010..=0x003f).contains(&v6.segments()[1]))
                    || v6.segments()[0] == 0x5f00
                    || (v6.segments()[0] == 0x0100 && v6.segments()[1..4] == [0, 0, 0])
                    || (v6.segments()[0] == 0x3fff && v6.segments()[1] < 0x1000)
            }
        };
        if never {
            return Err(WebhookError::DestinationRefused(format!(
                "the address `{ip}` is not a public destination"
            )));
        }
        if self.allow_private {
            return Ok(());
        }
        let refused = match ip {
            IpAddr::V4(v4) => {
                v4.is_private()
                    || v4.is_loopback()
                    || v4.is_link_local()
                    || v4.is_multicast()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_documentation()
                    || v4.octets()[0] == 0
                    || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
                    || (v4.octets()[0] == 192 && v4.octets()[1] == 0 && v4.octets()[2] == 0)
                    || (v4.octets()[0] == 198 && (18..=19).contains(&v4.octets()[1]))
                    || v4.octets()[0] >= 240
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
                    // Deprecated site-local and local-use NAT64.
                    || (v6.segments()[0] & 0xffc0) == 0xfec0
                    || (v6.segments()[0] == 0x0064
                        && v6.segments()[1] == 0xff9b
                        && v6.segments()[2] == 0x0001)
                    || (v6.segments()[0] == 0x2001 && v6.segments()[1] == 0x0db8)
            }
        };
        if refused {
            return Err(WebhookError::DestinationRefused(format!(
                "the address `{ip}` is not a public destination"
            )));
        }
        Ok(())
    }
}

/// A destination that passed the policy. `Debug` shows the host
/// only: the full URL can carry tokens in its path or query.
#[derive(Clone, PartialEq, Eq)]
pub struct Destination {
    url: String,
    host: String,
}

impl Destination {
    /// The full URL to POST to.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The host alone, safe for logs and errors.
    pub fn host(&self) -> &str {
        &self.host
    }
}

impl std::fmt::Debug for Destination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Destination")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}
