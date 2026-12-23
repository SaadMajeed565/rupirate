//! Where login attempts live: the `AttemptStore` trait, a database
//! store (the default, over `suspicious_login_attempts`), and an
//! in-memory store for tests and for applications without a database.
//!
//! Implement the trait to persist attempts somewhere else (Redis, …).
//! The trait's methods are the exact queries the checks need, so a
//! custom store cannot silently change what a check sees.

use std::future::Future;
use std::sync::RwLock;

use laravel::db;

use crate::attempt::{unix_seconds, LoginAttempt, NewAttempt};

/// How many attempts a history query returns at most. Checks only need
/// the recent past (impossible travel reads the latest known
/// coordinates, unusual time reads at most 100); 200 keeps the queries
/// cheap while leaving headroom.
pub const HISTORY_LIMIT: i64 = 200;

/// Storage for recorded login attempts.
pub trait AttemptStore: Send + Sync {
    /// Persist an attempt and return it with its id.
    fn record(
        &self,
        attempt: NewAttempt,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<LoginAttempt>> + Send + '_>>;
    /// Mark an attempt blocked (after a block action ran).
    fn mark_blocked(
        &self,
        id: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + '_>>;
    /// An account's most recent attempts, oldest first within that
    /// window, up to `limit`. (Before 0.3.0 this returned the oldest
    /// `limit` attempts, so checks compared against ancient history
    /// once an account passed the limit.)
    /// Forget attempts recorded under an identifier (for example the
    /// email failures were typed against, which may carry no user id).
    /// Returns rows deleted. Custom stores that do not override this
    /// delete nothing.
    fn forget_identifier(
        &self,
        _identifier: &str,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        Box::pin(async move { Ok(0) })
    }
    fn history_for_user(
        &self,
        user_id: &str,
        limit: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<Vec<LoginAttempt>>> + Send + '_>>;
    /// Failed attempts for an account or identifier since a Unix time.
    /// Either side may match: a failure recorded under the account id
    /// counts, and so does one recorded under the identifier with no
    /// account attached.
    fn failed_count(
        &self,
        user_id: Option<&str>,
        identifier: &str,
        since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>>;
    /// Distinct identifiers rejected from one IP since a Unix time.
    fn distinct_failed_identifiers_from_ip(
        &self,
        ip: &str,
        since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>>;
    /// Distinct identifiers rejected from one network (/24 IPv4,
    /// /64 IPv6 — `network_of`) since a Unix time. Rotating host
    /// bits inside a /64 must not evade credential-stuffing
    /// detection (Laravel Rust 0.5 keys limits by /64). Custom
    /// stores should override; the default falls back to the
    /// exact-IP query, which undercounts rotated sources.
    fn distinct_failed_identifiers_from_network(
        &self,
        _network: &str,
        _since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        Box::pin(async move { Ok(0) })
    }
    /// Forget everything known about a user. Returns rows deleted.
    fn forget_user(
        &self,
        user_id: &str,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>>;
    /// Delete attempts older than a Unix time. Returns rows deleted.
    fn prune(
        &self,
        before_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>>;
}

/// Database-backed attempt store, over the
/// `suspicious_login_attempts` table. Requires the application's
/// migration to have run (`laravel migrate`).
#[derive(Clone, Debug, Default)]
pub struct DatabaseAttemptStore;

impl DatabaseAttemptStore {
    pub fn new() -> Self {
        Self
    }
}

impl AttemptStore for DatabaseAttemptStore {
    fn record(
        &self,
        attempt: NewAttempt,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<LoginAttempt>> + Send + '_>> {
        Box::pin(async move {
            let observed_at = unix_seconds(attempt.observed_at);
            let reasons = attempt
                .reasons
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|err| laravel::Error::msg(err.to_string()))?;
            let properties = attempt
                .properties
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(|err| laravel::Error::msg(err.to_string()))?;
            let user_id = attempt.user_id.clone();
            let identifier = attempt.identifier.clone();
            let email = attempt.email.clone();
            let ip = attempt.ip.clone();
            let user_agent = attempt.user_agent.clone();
            let device = attempt.device.clone();
            let network = attempt.network.clone();
            let country_code = attempt.country_code.clone();
            let city = attempt.city.clone();
            let latitude = attempt.latitude;
            let longitude = attempt.longitude;
            let success = attempt.success;
            let blocked = attempt.blocked;
            let device_cookie = attempt.device_cookie;
            let risk_score = attempt.risk_score;
            // Transaction-wrapped: a duplicate attempt row from
            // a lost-connection retry would inflate failure
            // counts and risk thresholds.
            let id = db::transaction(async |tx| {
                db::query!(
                    tx,
                    "INSERT INTO suspicious_login_attempts (user_id, identifier, email, ip, user_agent, device, network, country_code, city, latitude, longitude, success, blocked, device_cookie, risk_score, reasons, properties, observed_at) VALUES ({user_id}, {identifier}, {email}, {ip}, {user_agent}, {device}, {network}, {country_code}, {city}, {latitude}, {longitude}, {success}, {blocked}, {device_cookie}, {risk_score}, {reasons}, {properties}, {observed_at}) RETURNING id"
                )
                .insert_returning_id()
                .await
            })
            .await?
            .unwrap_or(0);
            Ok(LoginAttempt {
                id,
                user_id: attempt.user_id,
                identifier: attempt.identifier,
                email: attempt.email,
                ip: attempt.ip,
                user_agent: attempt.user_agent,
                device: attempt.device,
                network: attempt.network,
                country_code: attempt.country_code,
                city: attempt.city,
                latitude: attempt.latitude,
                longitude: attempt.longitude,
                success: attempt.success,
                blocked: attempt.blocked,
                device_cookie: attempt.device_cookie,
                risk_score: attempt.risk_score,
                reasons: attempt.reasons,
                properties: attempt.properties,
                observed_at,
            })
        })
    }

    fn mark_blocked(
        &self,
        id: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + '_>> {
        Box::pin(async move {
            let blocked = true;
            db::query!("UPDATE suspicious_login_attempts SET blocked = {blocked} WHERE id = {id}")
                .update()
                .await?;
            Ok(())
        })
    }

    fn history_for_user(
        &self,
        user_id: &str,
        limit: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<Vec<LoginAttempt>>> + Send + '_>>
    {
        let limit = limit.clamp(1, 1_000);
        let user_id = user_id.to_string();
        Box::pin(async move {
            let mut rows = db::query!(
                "SELECT id, user_id, identifier, email, ip, user_agent, device, network, country_code, city, latitude, longitude, success, blocked, device_cookie, risk_score, reasons, properties, observed_at FROM suspicious_login_attempts WHERE user_id = {user_id} ORDER BY observed_at DESC, id DESC LIMIT {limit}"
            )
            .select_as::<LoginAttempt>()
            .await?;
            rows.reverse();
            Ok(rows)
        })
    }

    fn failed_count(
        &self,
        user_id: Option<&str>,
        identifier: &str,
        since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let user_id = user_id.map(str::to_string);
        let identifier = identifier.to_string();
        Box::pin(async move {
            let failed = false;
            // `user_id = NULL` is never true, so a failure with no
            // account still counts through its identifier, and a
            // failure with an account counts through either side.
            let count = db::query!(
                "SELECT COUNT(*) FROM suspicious_login_attempts WHERE success = {failed} AND observed_at >= {since_unix} AND (identifier = {identifier} OR user_id = {user_id})"
            )
            .scalar::<i64>()
            .await?
            .unwrap_or(0);
            Ok(count.max(0) as u64)
        })
    }

    fn distinct_failed_identifiers_from_ip(
        &self,
        ip: &str,
        since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let ip = ip.to_string();
        Box::pin(async move {
            let failed = false;
            let count = db::query!(
                "SELECT COUNT(DISTINCT identifier) FROM suspicious_login_attempts WHERE success = {failed} AND observed_at >= {since_unix} AND ip = {ip}"
            )
            .scalar::<i64>()
            .await?
            .unwrap_or(0);
            Ok(count.max(0) as u64)
        })
    }

    fn distinct_failed_identifiers_from_network(
        &self,
        network: &str,
        since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let network = network.to_string();
        Box::pin(async move {
            let failed = false;
            let count = db::query!(
                "SELECT COUNT(DISTINCT identifier) FROM suspicious_login_attempts WHERE success = {failed} AND observed_at >= {since_unix} AND network = {network}"
            )
            .scalar::<i64>()
            .await?
            .unwrap_or(0);
            Ok(count.max(0) as u64)
        })
    }

    fn forget_user(
        &self,
        user_id: &str,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let user_id = user_id.to_string();
        Box::pin(async move {
            let deleted =
                db::query!("DELETE FROM suspicious_login_attempts WHERE user_id = {user_id}")
                    .delete()
                    .await?;
            Ok(deleted)
        })
    }

    fn forget_identifier(
        &self,
        identifier: &str,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let identifier = identifier.to_string();
        Box::pin(async move {
            let deleted =
                db::query!("DELETE FROM suspicious_login_attempts WHERE identifier = {identifier}")
                    .delete()
                    .await?;
            Ok(deleted)
        })
    }

    fn prune(
        &self,
        before_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        Box::pin(async move {
            let deleted = db::query!(
                "DELETE FROM suspicious_login_attempts WHERE observed_at < {before_unix}"
            )
            .delete()
            .await?;
            Ok(deleted)
        })
    }
}

/// In-memory attempt store, per process. For tests and for
/// applications without a database. History is lost on restart, so a
/// restart makes every user's next login the baseline again.
#[derive(Debug)]
pub struct InMemoryAttemptStore {
    attempts: RwLock<Vec<LoginAttempt>>,
    next_id: RwLock<i64>,
    max_attempts: usize,
}

impl Default for InMemoryAttemptStore {
    fn default() -> Self {
        Self {
            attempts: RwLock::new(Vec::new()),
            next_id: RwLock::new(0),
            max_attempts: 100_000,
        }
    }
}

impl InMemoryAttemptStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cap retained attempts (oldest dropped first), so a long-lived
    /// process cannot grow without bound. Default 100,000.
    pub fn with_max_attempts(mut self, max_attempts: usize) -> Self {
        self.max_attempts = max_attempts.max(1);
        self
    }
}

impl AttemptStore for InMemoryAttemptStore {
    fn record(
        &self,
        attempt: NewAttempt,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<LoginAttempt>> + Send + '_>> {
        Box::pin(async move {
            let mut next_id = self.next_id.write().unwrap_or_else(|e| e.into_inner());
            *next_id += 1;
            let id = *next_id;
            drop(next_id);
            let stored = LoginAttempt {
                id,
                user_id: attempt.user_id,
                identifier: attempt.identifier,
                email: attempt.email,
                ip: attempt.ip,
                user_agent: attempt.user_agent,
                device: attempt.device,
                network: attempt.network,
                country_code: attempt.country_code,
                city: attempt.city,
                latitude: attempt.latitude,
                longitude: attempt.longitude,
                success: attempt.success,
                blocked: attempt.blocked,
                device_cookie: attempt.device_cookie,
                risk_score: attempt.risk_score,
                reasons: attempt.reasons,
                properties: attempt.properties,
                observed_at: unix_seconds(attempt.observed_at),
            };
            let mut attempts = self.attempts.write().unwrap_or_else(|e| e.into_inner());
            attempts.push(stored.clone());
            if attempts.len() > self.max_attempts {
                let excess = attempts.len() - self.max_attempts;
                attempts.drain(..excess);
            }
            Ok(stored)
        })
    }

    fn mark_blocked(
        &self,
        id: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + '_>> {
        Box::pin(async move {
            if let Some(found) = self
                .attempts
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .iter_mut()
                .find(|attempt| attempt.id == id)
            {
                found.blocked = true;
            }
            Ok(())
        })
    }

    fn history_for_user(
        &self,
        user_id: &str,
        limit: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<Vec<LoginAttempt>>> + Send + '_>>
    {
        let limit = limit.clamp(1, 1_000) as usize;
        let user_id = user_id.to_string();
        Box::pin(async move {
            let mut history: Vec<LoginAttempt> = self
                .attempts
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter(|attempt| attempt.user_id.as_deref() == Some(user_id.as_str()))
                .cloned()
                .collect();
            history.sort_by_key(|attempt| (attempt.observed_at, attempt.id));
            if history.len() > limit {
                history.drain(..history.len() - limit);
            }
            Ok(history)
        })
    }

    fn failed_count(
        &self,
        user_id: Option<&str>,
        identifier: &str,
        since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let identifier = identifier.to_string();
        let user_id = user_id.map(str::to_string);
        Box::pin(async move {
            let count = self
                .attempts
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter(|attempt| {
                    // A query with no account matches by identifier
                    // only: `None == None` must not match every
                    // account-less failure (SQL gets this right
                    // because `user_id = NULL` is never true).
                    !attempt.success
                        && attempt.observed_at >= since_unix
                        && (attempt.identifier == identifier
                            || user_id
                                .as_deref()
                                .is_some_and(|uid| attempt.user_id.as_deref() == Some(uid)))
                })
                .count();
            Ok(count as u64)
        })
    }

    fn distinct_failed_identifiers_from_ip(
        &self,
        ip: &str,
        since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let ip = ip.to_string();
        Box::pin(async move {
            let mut identifiers: Vec<String> = self
                .attempts
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter(|attempt| {
                    !attempt.success && attempt.observed_at >= since_unix && attempt.ip == ip
                })
                .map(|attempt| attempt.identifier.clone())
                .collect();
            identifiers.sort();
            identifiers.dedup();
            Ok(identifiers.len() as u64)
        })
    }

    fn distinct_failed_identifiers_from_network(
        &self,
        network: &str,
        since_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let network = network.to_string();
        Box::pin(async move {
            let mut identifiers: Vec<String> = self
                .attempts
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter(|attempt| {
                    !attempt.success
                        && attempt.observed_at >= since_unix
                        && attempt.network == network
                })
                .map(|attempt| attempt.identifier.clone())
                .collect();
            identifiers.sort();
            identifiers.dedup();
            Ok(identifiers.len() as u64)
        })
    }

    fn forget_user(
        &self,
        user_id: &str,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let user_id = user_id.to_string();
        Box::pin(async move {
            let mut attempts = self.attempts.write().unwrap_or_else(|e| e.into_inner());
            let before = attempts.len();
            attempts.retain(|attempt| attempt.user_id.as_deref() != Some(user_id.as_str()));
            Ok((before - attempts.len()) as u64)
        })
    }

    fn forget_identifier(
        &self,
        identifier: &str,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        let identifier = identifier.to_string();
        Box::pin(async move {
            let mut attempts = self.attempts.write().unwrap_or_else(|e| e.into_inner());
            let before = attempts.len();
            attempts.retain(|attempt| attempt.identifier != identifier);
            Ok((before - attempts.len()) as u64)
        })
    }

    fn prune(
        &self,
        before_unix: i64,
    ) -> std::pin::Pin<Box<dyn Future<Output = laravel::Result<u64>> + Send + '_>> {
        Box::pin(async move {
            let mut attempts = self.attempts.write().unwrap_or_else(|e| e.into_inner());
            let before = attempts.len();
            attempts.retain(|attempt| attempt.observed_at >= before_unix);
            Ok((before - attempts.len()) as u64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attempt::Reason;
    use std::time::SystemTime;

    fn new_attempt(user_id: &str) -> NewAttempt {
        NewAttempt {
            user_id: Some(user_id.to_string()),
            identifier: "user@example.com".to_string(),
            email: None,
            ip: "203.0.113.10".to_string(),
            user_agent: "Test".to_string(),
            device: "Chrome on macOS".to_string(),
            network: "203.0.113.0/24".to_string(),
            country_code: None,
            city: None,
            latitude: None,
            longitude: None,
            success: true,
            blocked: false,
            device_cookie: false,
            risk_score: Some(25),
            reasons: Some(vec![Reason::new("new_device", 25, "new device")]),
            properties: None,
            observed_at: SystemTime::now(),
        }
    }

    #[tokio::test]
    async fn in_memory_store_round_trips() {
        let store = InMemoryAttemptStore::new();
        let stored = store.record(new_attempt("user-1")).await.unwrap();
        assert_eq!(stored.id, 1);
        assert_eq!(stored.risk_score, Some(25));
        assert_eq!(stored.reasons.as_ref().unwrap().len(), 1);

        let history = store.history_for_user("user-1", 10).await.unwrap();
        assert_eq!(history.len(), 1);
        assert!(store
            .history_for_user("user-2", 10)
            .await
            .unwrap()
            .is_empty());

        store.mark_blocked(1).await.unwrap();
        let history = store.history_for_user("user-1", 10).await.unwrap();
        assert!(history[0].blocked);

        let deleted = store.forget_user("user-1").await.unwrap();
        assert_eq!(deleted, 1);
        assert!(store
            .history_for_user("user-1", 10)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn in_memory_store_counts_failures() {
        let store = InMemoryAttemptStore::new();
        let now = unix_seconds(SystemTime::now());
        for (user, identifier) in [
            (Some("user-1"), "user@example.com"),
            (None, "other@example.com"),
            (None, "third@example.com"),
        ] {
            let mut attempt = new_attempt("user-1");
            attempt.user_id = user.map(str::to_string);
            attempt.identifier = identifier.to_string();
            attempt.success = false;
            store.record(attempt).await.unwrap();
        }
        // Two failures match user-1 (its own, by id) plus none by
        // identifier; the other two match only by their own identifier.
        assert_eq!(
            store
                .failed_count(Some("user-1"), "user@example.com", now - 900)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .failed_count(None, "other@example.com", now - 900)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .distinct_failed_identifiers_from_ip("203.0.113.10", now - 3600)
                .await
                .unwrap(),
            3
        );
        assert_eq!(
            store
                .distinct_failed_identifiers_from_ip("198.51.100.7", now - 3600)
                .await
                .unwrap(),
            0
        );
        // Old failures fall out of the window.
        assert_eq!(
            store
                .failed_count(Some("user-1"), "user@example.com", now + 3600)
                .await
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn in_memory_store_prunes_old_attempts() {
        let store = InMemoryAttemptStore::new();
        let mut old = new_attempt("user-1");
        old.observed_at = SystemTime::now() - std::time::Duration::from_secs(400 * 86_400);
        store.record(old).await.unwrap();
        store.record(new_attempt("user-1")).await.unwrap();
        let deleted = store
            .prune(unix_seconds(SystemTime::now()) - 365 * 86_400)
            .await
            .unwrap();
        assert_eq!(deleted, 1);
        assert_eq!(store.history_for_user("user-1", 10).await.unwrap().len(), 1);
    }
}
