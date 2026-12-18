//! The queues card: current depths from the framework counts.

use std::sync::Arc;

use laravel::queue::QueueManager;

use crate::config::PulseConfig;

/// The current depth of one watched queue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct QueueDepth {
    /// Queue connection name.
    pub connection: String,
    /// Queue name.
    pub queue: String,
    /// Jobs a worker can take now, when the driver can count.
    pub pending: Option<u64>,
    /// Jobs waiting out a delay.
    pub delayed: Option<u64>,
    /// Jobs reserved and running.
    pub reserved: Option<u64>,
    /// When the oldest pending job was dispatched, Unix seconds,
    /// when the driver knows. The wait-time signal: a growing age
    /// means workers are behind.
    pub oldest_pending_at: Option<i64>,
    /// Whether the counts are estimates, as on SQS.
    pub approximate: bool,
}

/// Queue depths through [`QueueManager::sizes`], read live at
/// dashboard time rather than stored. A driver that cannot count
/// reports `None` depths rather than invented zeros; the `sync`
/// and `discard` connections report real zeros, as the framework
/// does. Throughput, failed jobs, and supervisors are the sibling
/// queue-operations concepts on [`Pulse`](crate::Pulse).
#[derive(Clone)]
pub struct Queues {
    config: PulseConfig,
    manager: Option<Arc<QueueManager>>,
}

impl Queues {
    /// Build from configuration and the resolved manager, when
    /// the provider could resolve one.
    #[must_use]
    pub fn new(config: PulseConfig, manager: Option<Arc<QueueManager>>) -> Self {
        Self { config, manager }
    }

    /// Depths for every watched queue. Without a manager, depths
    /// are `None` and the queue names still report.
    pub async fn depths(&self) -> Vec<QueueDepth> {
        let mut depths = Vec::new();
        for watched in self.config.watched_queues() {
            let (connection, sizes) = match &self.manager {
                Some(manager) => {
                    let connection = if watched.connection.is_empty() {
                        manager.default_connection().to_owned()
                    } else {
                        watched.connection.clone()
                    };
                    let sizes = match manager.sizes(&connection, &watched.queue).await {
                        Ok(sizes) => sizes,
                        Err(error) => {
                            log::warn!(
                                "pulse could not count queue {connection}:{}: {error}",
                                watched.queue
                            );
                            None
                        }
                    };
                    (connection, sizes)
                }
                None => (watched.connection.clone(), None),
            };
            depths.push(QueueDepth {
                connection,
                queue: watched.queue,
                pending: sizes.map(|s| s.pending),
                delayed: sizes.map(|s| s.delayed),
                reserved: sizes.map(|s| s.reserved),
                oldest_pending_at: sizes
                    .and_then(|s| s.oldest_pending)
                    .map(|at| at.as_second()),
                approximate: sizes.is_some_and(|s| s.approximate),
            });
        }
        depths
    }
}
