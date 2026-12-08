//! IP reputation: whether an address looks like Tor or a known
//! abuser. The default lookup is null (unknown reputation is not a
//! signal); applications wire a real backend (Tor exit list,
//! AbuseIPDB, or their own list) by implementing `ReputationLookup`.

use std::net::IpAddr;
use std::pin::Pin;

use std::future::Future;

/// What a reputation backend knows about one IP.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reputation {
    /// Whether the IP is a Tor exit node.
    pub tor: bool,
    /// AbuseIPDB-style abuse confidence, 0-100, when the backend
    /// reports one.
    pub abuse_confidence: Option<u8>,
}

/// Looks an IP's reputation up.
///
/// `Ok(None)` means the backend does not know this IP, which is not a
/// signal: the reputation check treats it as clean. A backend failure
/// is an error, so a broken backend fails loudly instead of silently
/// scoring every login as safe.
pub trait ReputationLookup: Send + Sync {
    fn lookup<'a>(
        &'a self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Option<Reputation>>> + Send + 'a>>;
}

/// No reputation backend. Every lookup returns unknown.
#[derive(Clone, Debug, Default)]
pub struct NullReputationLookup;

impl ReputationLookup for NullReputationLookup {
    fn lookup<'a>(
        &'a self,
        _ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Option<Reputation>>> + Send + 'a>> {
        Box::pin(async move { Ok(None) })
    }
}

/// A reputation lookup that answers from a fixed table, for tests and
/// for applications with a small static blocklist of their own.
#[derive(Clone, Debug, Default)]
pub struct StaticReputationLookup {
    entries: Vec<(IpAddr, Reputation)>,
}

impl StaticReputationLookup {
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer this IP with this reputation.
    pub fn with(mut self, ip: IpAddr, reputation: Reputation) -> Self {
        self.entries.push((ip, reputation));
        self
    }
}

impl ReputationLookup for StaticReputationLookup {
    fn lookup<'a>(
        &'a self,
        ip: IpAddr,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<Option<Reputation>>> + Send + 'a>> {
        let found = self
            .entries
            .iter()
            .find(|(addr, _)| *addr == ip)
            .map(|(_, reputation)| reputation.clone());
        Box::pin(async move { Ok(found) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn static_lookup_answers_known_ips_only() {
        let lookup = StaticReputationLookup::new().with(
            "203.0.113.10".parse().unwrap(),
            Reputation {
                tor: true,
                abuse_confidence: Some(95),
            },
        );
        let found = lookup
            .lookup("203.0.113.10".parse().unwrap())
            .await
            .unwrap();
        assert_eq!(
            found,
            Some(Reputation {
                tor: true,
                abuse_confidence: Some(95)
            })
        );
        assert_eq!(
            lookup
                .lookup("198.51.100.7".parse().unwrap())
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            NullReputationLookup
                .lookup("203.0.113.10".parse().unwrap())
                .await
                .unwrap(),
            None
        );
    }
}
