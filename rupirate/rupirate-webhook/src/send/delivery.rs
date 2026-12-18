use std::collections::VecDeque;

/// The most records the in-memory log will ever keep, whatever the
/// configuration asks for, so a bad capacity cannot turn the log
/// into unbounded growth.
pub const MAX_LOG_CAPACITY: usize = 100_000;
use std::sync::Mutex;

/// What happened on one attempt. Records carry no payload, no
/// secret, and no URL beyond the host, so the log is safe to show
/// in an admin page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryRecord {
    /// The delivery id, shared by every attempt of one call.
    pub id: String,
    /// The event name, when the call had one.
    pub event: Option<String>,
    /// The destination host.
    pub host: String,
    /// The attempt number, starting at 1.
    pub attempt: u32,
    /// The HTTP status, or `None` when no response arrived.
    pub status: Option<u16>,
    /// Whether this attempt delivered (2xx).
    pub delivered: bool,
    /// Unix seconds when the attempt finished.
    pub finished_at: i64,
}

/// Where delivery records go. Implement this over your database
/// for a durable log; the default is [`InMemoryDeliveryLog`].
pub trait DeliveryLog: Send + Sync {
    fn record(&self, record: DeliveryRecord);
    /// The most recent records, newest first, at most `limit`.
    fn recent(&self, limit: usize) -> Vec<DeliveryRecord>;
}

/// A bounded in-memory delivery log. When it fills, the oldest
/// records are dropped, so growth is capped by construction.
pub struct InMemoryDeliveryLog {
    capacity: usize,
    records: Mutex<VecDeque<DeliveryRecord>>,
}

impl InMemoryDeliveryLog {
    /// A log holding at most `capacity` records. Zero is treated
    /// as one; use a capacity that matches how far back you look.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.clamp(1, MAX_LOG_CAPACITY),
            records: Mutex::new(VecDeque::new()),
        }
    }

    pub fn len(&self) -> usize {
        self.records.lock().map(|r| r.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drop records finished before `unix_seconds`. Returns how
    /// many were dropped.
    pub fn prune_before(&self, unix_seconds: i64) -> usize {
        let Ok(mut records) = self.records.lock() else {
            return 0;
        };
        let before = records.len();
        records.retain(|record| record.finished_at >= unix_seconds);
        before - records.len()
    }
}

impl Default for InMemoryDeliveryLog {
    fn default() -> Self {
        Self::new(1000)
    }
}

impl DeliveryLog for InMemoryDeliveryLog {
    fn record(&self, record: DeliveryRecord) {
        if let Ok(mut records) = self.records.lock() {
            records.push_back(record);
            while records.len() > self.capacity {
                records.pop_front();
            }
        }
    }

    fn recent(&self, limit: usize) -> Vec<DeliveryRecord> {
        self.records
            .lock()
            .map(|records| records.iter().rev().take(limit).cloned().collect())
            .unwrap_or_default()
    }
}

/// The result of a delivered call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryReport {
    /// The delivery id the receiver saw.
    pub id: String,
    /// How many attempts it took.
    pub attempts: u32,
    /// The status that delivered.
    pub status: u16,
    /// The destination host.
    pub host: String,
}
