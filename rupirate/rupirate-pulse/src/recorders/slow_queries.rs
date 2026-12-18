//! Slow query recording from the framework query listener.

use laravel::db::QueryInfo;

use crate::aggregates::kind;
use crate::pulse::Pulse;
use crate::sanitize::fingerprint_sql;

/// Slow queries, by SQL fingerprint.
///
/// The provider registers this recorder on the framework database
/// listener (`db::listen`), which reports every successful query
/// with its elapsed time and SQL. Only queries at or above the
/// threshold are fingerprinted and buffered; everything else
/// costs one comparison. Bindings are never read: the framework
/// hides bound values unless a query opts into `bind_visible`,
/// and pulse drops them either way, so no bound value can reach
/// storage. Pulse's own aggregate writes are ignored, so
/// recording cannot feed itself.
#[derive(Clone)]
pub struct SlowQueries {
    pulse: Pulse,
}

impl SlowQueries {
    /// Build over a pulse instance.
    #[must_use]
    pub fn new(pulse: Pulse) -> Self {
        Self { pulse }
    }

    /// The listener callback to register with `db::listen`.
    /// Fail-open by construction: it only compares, fingerprints,
    /// and buffers.
    pub fn listener(&self) -> impl Fn(&QueryInfo) + Send + Sync + 'static {
        let recorder = self.clone();
        move |info| recorder.record(info)
    }

    /// Record one query when it is slow enough to count.
    pub fn record(&self, info: &QueryInfo) {
        let duration_ms = i64::try_from(info.elapsed.as_millis()).unwrap_or(i64::MAX);
        self.record_sql(&info.sql, duration_ms);
    }

    /// Record one SQL statement with an explicit duration, for
    /// custom instrumentation and tests.
    pub fn record_sql(&self, sql: &str, duration_ms: i64) {
        if duration_ms < self.pulse.config().slow_query_ms {
            return;
        }
        if sql.contains("pulse_aggregates") {
            return;
        }
        self.pulse
            .push(kind::SLOW_QUERY, fingerprint_sql(sql), duration_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PulseConfig;

    #[test]
    fn only_slow_foreign_queries_record() {
        let pulse = Pulse::new(PulseConfig::default());
        let recorder = pulse.slow_queries();
        recorder.record_sql("SELECT * FROM users WHERE id = 42", 10);
        recorder.record_sql("INSERT INTO pulse_aggregates VALUES (1)", 5_000);
        recorder.record_sql("SELECT * FROM users WHERE email = 'ada@example.com'", 5_000);
        assert_eq!(pulse.buffered(), 1);
    }
}
