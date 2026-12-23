use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use crate::error::WebhookError;

/// Where a stored delivery stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookStatus {
    /// Stored, not yet processed (deferred mode, or waiting).
    Pending,
    /// A processor is running it, since the given unix time. A
    /// duplicate arriving during the lease is dropped; after the
    /// lease expires the delivery may be reprocessed, so a crashed
    /// processor cannot wedge it forever.
    Processing { since: i64 },
    /// Processed successfully. Duplicates are dropped.
    Processed,
    /// Processing failed or timed out. A sender retry reprocesses.
    Failed,
}

/// The most deliveries the in-memory store will ever keep,
/// whatever the configuration asks for. Worst-case memory is
/// roughly this times the payload cap, so size both together.
pub const MAX_STORE_CAPACITY: usize = 100_000;

/// One verified delivery, stored before it is processed, so a
/// crash or a slow processor never loses it and a retry never
/// processes it twice. `Debug` shows shape only, never the
/// payload.
#[derive(Clone)]
pub struct StoredWebhook {
    /// The delivery id (sender's, payload's, or derived from the
    /// signature). Deduplication keys on this.
    pub id: String,
    /// The event name, when known.
    pub event: Option<String>,
    /// The raw payload bytes, exactly as signed.
    pub payload: Vec<u8>,
    /// Unix seconds when the delivery was first received.
    pub received_at: i64,
    pub status: WebhookStatus,
    /// How many processing attempts have run.
    pub attempts: u32,
    /// The last processing error, truncated and control-free.
    /// Never sent back to the sender.
    pub last_error: Option<String>,
}

impl std::fmt::Debug for StoredWebhook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredWebhook")
            .field("id", &self.id)
            .field("event", &self.event)
            .field("payload_bytes", &self.payload.len())
            .field("received_at", &self.received_at)
            .field("status", &self.status)
            .field("attempts", &self.attempts)
            .finish_non_exhaustive()
    }
}

impl StoredWebhook {
    /// The payload parsed as JSON, when it is JSON.
    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.payload).ok()
    }
}

/// What storing a delivery did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreOutcome {
    /// New delivery, stored as pending.
    Stored,
    /// This id was already known; carries its current status.
    Duplicate(WebhookStatus),
}

/// Where verified deliveries are kept. Implement this over your
/// database for durability across restarts and servers; the
/// default is [`InMemoryWebhookStore`]. The store is the
/// deduplication boundary, so `store` must be atomic per id in
/// any implementation that serves concurrent deliveries.
pub trait WebhookStore: Send + Sync {
    /// Store a new delivery as pending, or report the existing
    /// one's status when the id is known.
    fn store(&self, webhook: StoredWebhook) -> Result<StoreOutcome, WebhookError>;
    fn get(&self, id: &str) -> Option<StoredWebhook>;
    /// Atomically claim a delivery for processing: move it to
    /// `Processing { since: now }` and return it, but only when it
    /// is pending, failed, or processing past its lease. Returns
    /// `None` when another processor holds it or it is done. This
    /// must be atomic per id (a conditional update in a database
    /// store), or two concurrent retries can process twice.
    fn claim(&self, id: &str, now: i64, lease_seconds: i64) -> Option<StoredWebhook>;
    /// Move a delivery to a new status, recording the attempt and
    /// error where relevant.
    fn update(&self, id: &str, status: WebhookStatus, error: Option<String>);
    /// Fenced form of [`WebhookStore::update`]: apply the update
    /// only while the delivery is still claimed by the attempt
    /// that `claim` handed out (identified by its attempt count
    /// and lease start), and report whether it applied. A
    /// processor whose lease expired and was reclaimed by a
    /// retry must not overwrite the retry's outcome with its own
    /// late success or failure.
    ///
    /// The default keeps the old unfenced behavior so existing
    /// stores keep compiling; override it (a conditional update
    /// on status/attempts in a database store) to get the
    /// fencing. [`InMemoryWebhookStore`] overrides it.
    fn update_claimed(
        &self,
        id: &str,
        claim_attempts: u32,
        claim_since: i64,
        status: WebhookStatus,
        error: Option<String>,
    ) -> bool {
        let _ = (claim_attempts, claim_since);
        self.update(id, status, error);
        true
    }
    /// Pending, failed, and lease-expired processing deliveries,
    /// oldest first, at most `limit`. Deferred processing drains
    /// these.
    fn drainable(&self, limit: usize, now: i64, lease_seconds: i64) -> Vec<StoredWebhook>;
}

/// A bounded in-memory store. When it fills, processed deliveries
/// are evicted oldest-first to make room; if everything stored is
/// still unprocessed, new deliveries are refused with
/// [`WebhookError::StoreFull`] (a 500, so the sender retries)
/// rather than silently dropping work. Growth is capped by
/// construction.
///
/// It is per-process: a restart forgets deduplication, and two
/// servers do not share it. Implement [`WebhookStore`] over your
/// database when either matters.
pub struct InMemoryWebhookStore {
    capacity: usize,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    by_id: HashMap<String, StoredWebhook>,
    order: VecDeque<String>,
}

impl InMemoryWebhookStore {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.clamp(1, MAX_STORE_CAPACITY),
            inner: Mutex::new(Inner::default()),
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().map(|i| i.by_id.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drop processed deliveries received before `unix_seconds`.
    /// Returns how many were dropped. Run this on a schedule so
    /// deduplication memory covers your senders' retry window and
    /// no more.
    pub fn prune_processed_before(&self, unix_seconds: i64) -> usize {
        let Ok(mut inner) = self.inner.lock() else {
            return 0;
        };
        let before = inner.by_id.len();
        inner.by_id.retain(|_, webhook| {
            !(webhook.status == WebhookStatus::Processed && webhook.received_at < unix_seconds)
        });
        let kept: std::collections::HashSet<String> = inner.by_id.keys().cloned().collect();
        inner.order.retain(|id| kept.contains(id));
        before - inner.by_id.len()
    }
}

impl Default for InMemoryWebhookStore {
    fn default() -> Self {
        Self::new(10_000)
    }
}

impl WebhookStore for InMemoryWebhookStore {
    fn store(&self, webhook: StoredWebhook) -> Result<StoreOutcome, WebhookError> {
        let mut inner = self.inner.lock().map_err(|_| WebhookError::StoreFull)?;
        if let Some(existing) = inner.by_id.get(&webhook.id) {
            return Ok(StoreOutcome::Duplicate(existing.status));
        }
        while inner.by_id.len() >= self.capacity {
            // Evict the oldest processed delivery; never evict
            // work that has not run.
            let victim = inner
                .order
                .iter()
                .find(|id| {
                    inner
                        .by_id
                        .get(*id)
                        .is_some_and(|w| w.status == WebhookStatus::Processed)
                })
                .cloned();
            match victim {
                Some(id) => {
                    inner.by_id.remove(&id);
                    inner.order.retain(|kept| kept != &id);
                }
                None => return Err(WebhookError::StoreFull),
            }
        }
        inner.order.push_back(webhook.id.clone());
        inner.by_id.insert(webhook.id.clone(), webhook);
        Ok(StoreOutcome::Stored)
    }

    fn get(&self, id: &str) -> Option<StoredWebhook> {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| inner.by_id.get(id).cloned())
    }

    fn update(&self, id: &str, status: WebhookStatus, error: Option<String>) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(webhook) = inner.by_id.get_mut(id) {
                if matches!(status, WebhookStatus::Processing { .. }) {
                    webhook.attempts = webhook.attempts.saturating_add(1);
                }
                webhook.status = status;
                if error.is_some() {
                    webhook.last_error = error;
                } else if status == WebhookStatus::Processed {
                    webhook.last_error = None;
                }
            }
        }
    }

    fn update_claimed(
        &self,
        id: &str,
        claim_attempts: u32,
        claim_since: i64,
        status: WebhookStatus,
        error: Option<String>,
    ) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        let Some(webhook) = inner.by_id.get_mut(id) else {
            return false;
        };
        // The fence: still processing under exactly this claim.
        // A reclaimed delivery has a higher attempt count (and a
        // later lease start), so the stale processor's update is
        // dropped instead of clobbering the new attempt.
        if webhook.attempts != claim_attempts
            || webhook.status != (WebhookStatus::Processing { since: claim_since })
        {
            return false;
        }
        webhook.status = status;
        if error.is_some() {
            webhook.last_error = error;
        } else if status == WebhookStatus::Processed {
            webhook.last_error = None;
        }
        true
    }

    fn claim(&self, id: &str, now: i64, lease_seconds: i64) -> Option<StoredWebhook> {
        let mut inner = self.inner.lock().ok()?;
        let webhook = inner.by_id.get_mut(id)?;
        let claimable = match webhook.status {
            WebhookStatus::Pending | WebhookStatus::Failed => true,
            WebhookStatus::Processing { since } => {
                now as i128 - since as i128 > lease_seconds as i128
            }
            WebhookStatus::Processed => false,
        };
        if !claimable {
            return None;
        }
        webhook.status = WebhookStatus::Processing { since: now };
        webhook.attempts = webhook.attempts.saturating_add(1);
        Some(webhook.clone())
    }

    fn drainable(&self, limit: usize, now: i64, lease_seconds: i64) -> Vec<StoredWebhook> {
        self.inner
            .lock()
            .map(|inner| {
                inner
                    .order
                    .iter()
                    .filter_map(|id| inner.by_id.get(id))
                    .filter(|w| match w.status {
                        WebhookStatus::Pending | WebhookStatus::Failed => true,
                        WebhookStatus::Processing { since } => {
                            now as i128 - since as i128 > lease_seconds as i128
                        }
                        WebhookStatus::Processed => false,
                    })
                    .take(limit)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
}
