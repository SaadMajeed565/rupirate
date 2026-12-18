//! The servers card: a live snapshot of this host.

/// A snapshot of the host this process runs on.
///
/// Read from `/proc` on Linux at dashboard time; nothing is
/// stored and no heartbeat daemon runs. Fields the platform does
/// not expose are `None`, never invented. For a fleet view, run
/// pulse on each host or export to your metrics system; upstream
/// Pulse's stored server heartbeats are not reproduced.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ServerSnapshot {
    /// 1-minute load average.
    pub load_1m: Option<f64>,
    /// 5-minute load average.
    pub load_5m: Option<f64>,
    /// 15-minute load average.
    pub load_15m: Option<f64>,
    /// Total memory, bytes.
    pub memory_total_bytes: Option<u64>,
    /// Available memory, bytes.
    pub memory_available_bytes: Option<u64>,
    /// Host uptime, seconds.
    pub uptime_seconds: Option<u64>,
    /// CPUs available to this process.
    pub cpus: Option<usize>,
}

/// The servers card.
#[derive(Debug, Clone, Default)]
pub struct Servers;

impl Servers {
    /// Build the card.
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Read the current snapshot.
    #[must_use]
    pub fn snapshot(&self) -> ServerSnapshot {
        let (load_1m, load_5m, load_15m) = parse_loadavg(&read("/proc/loadavg"));
        let (memory_total_bytes, memory_available_bytes) = parse_meminfo(&read("/proc/meminfo"));
        ServerSnapshot {
            load_1m,
            load_5m,
            load_15m,
            memory_total_bytes,
            memory_available_bytes,
            uptime_seconds: parse_uptime(&read("/proc/uptime")),
            cpus: std::thread::available_parallelism().ok().map(|n| n.get()),
        }
    }
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn parse_loadavg(contents: &str) -> (Option<f64>, Option<f64>, Option<f64>) {
    let mut fields = contents.split_whitespace();
    let parse = |field: Option<&str>| {
        field
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value >= 0.0)
    };
    (
        parse(fields.next()),
        parse(fields.next()),
        parse(fields.next()),
    )
}

fn parse_meminfo(contents: &str) -> (Option<u64>, Option<u64>) {
    let mut total = None;
    let mut available = None;
    for line in contents.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let kib = rest
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok());
        match name {
            "MemTotal" => total = kib.and_then(|value| value.checked_mul(1024)),
            "MemAvailable" => available = kib.and_then(|value| value.checked_mul(1024)),
            _ => {}
        }
    }
    (total, available)
}

fn parse_uptime(contents: &str) -> Option<u64> {
    contents
        .split_whitespace()
        .next()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        .map(|seconds| seconds as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_files_parse() {
        assert_eq!(
            parse_loadavg("0.42 0.35 0.28 1/234 5678"),
            (Some(0.42), Some(0.35), Some(0.28))
        );
        assert_eq!(
            parse_meminfo("MemTotal:       16384000 kB\nMemAvailable:   8192000 kB\n"),
            (Some(16_384_000 * 1024), Some(8_192_000 * 1024))
        );
        assert_eq!(parse_uptime("123456.78 987654.32"), Some(123456));
        assert_eq!(parse_loadavg(""), (None, None, None));
    }
}
