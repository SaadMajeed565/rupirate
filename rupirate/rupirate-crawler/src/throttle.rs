//! Throttles: pace requests, optionally adapting to server speed.
//!
//! A throttle takes precedence over the crawler's fixed `delay`.
//! The built-in [`AdaptiveThrottle`] starts at a minimum delay and
//! moves it towards the measured response time after each request,
//! clamped to `[min, max]`.

use std::time::Duration;

/// Pace requests. `sleep` pauses before or after a request;
/// `record_response_time` feeds the last response time in seconds
/// back in so the throttle can adapt.
pub trait Throttle: Send {
    /// Pause before the next request.
    fn sleep(&mut self);
    /// Record how long the last response took, in seconds.
    fn record_response_time(&mut self, seconds: f64);
}

/// A throttle that adapts to server latency: the delay starts at
/// `min_delay` and after each response becomes the average of the
/// current delay and the measured latency, clamped to
/// `[min_delay, max_delay]`. Defaults are 50ms and 5s.
#[derive(Debug, Clone)]
pub struct AdaptiveThrottle {
    min_delay: Duration,
    max_delay: Duration,
    current_delay: Duration,
}

impl Default for AdaptiveThrottle {
    fn default() -> Self {
        Self::new(Duration::from_millis(50), Duration::from_secs(5))
    }
}

impl AdaptiveThrottle {
    /// Create a throttle with the given delay bounds.
    pub fn new(min_delay: Duration, max_delay: Duration) -> Self {
        let max_delay = max_delay.max(min_delay);
        Self {
            min_delay,
            max_delay,
            current_delay: min_delay,
        }
    }

    /// The delay the next `sleep` will use.
    pub fn current_delay(&self) -> Duration {
        self.current_delay
    }
}

impl Throttle for AdaptiveThrottle {
    fn sleep(&mut self) {
        if !self.current_delay.is_zero() {
            std::thread::sleep(self.current_delay);
        }
    }

    fn record_response_time(&mut self, seconds: f64) {
        // `Duration::from_secs_f64` panics on infinite or negative
        // input; a hostile or buggy measurement must not.
        let seconds = if seconds.is_finite() {
            seconds.clamp(0.0, 3600.0)
        } else {
            0.0
        };
        let latency = Duration::from_secs_f64(seconds);
        let average = (self.current_delay + latency) / 2;
        self.current_delay = average.clamp(self.min_delay, self.max_delay);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_throttle_moves_towards_latency() {
        let mut throttle = AdaptiveThrottle::new(Duration::from_millis(50), Duration::from_secs(5));
        assert_eq!(throttle.current_delay(), Duration::from_millis(50));
        // (50ms + 1000ms) / 2 = 525ms.
        throttle.record_response_time(1.0);
        assert_eq!(throttle.current_delay(), Duration::from_millis(525));
        // (525ms + 0ms) / 2 = 262.5ms (Duration keeps nanosecond precision).
        throttle.record_response_time(0.0);
        assert_eq!(throttle.current_delay(), Duration::from_secs_f64(0.2625));
    }

    #[test]
    fn adaptive_throttle_clamps_to_bounds() {
        let mut throttle =
            AdaptiveThrottle::new(Duration::from_millis(100), Duration::from_millis(200));
        throttle.record_response_time(60.0);
        assert_eq!(throttle.current_delay(), Duration::from_millis(200));
        throttle.record_response_time(0.0);
        throttle.record_response_time(0.0);
        throttle.record_response_time(0.0);
        assert_eq!(throttle.current_delay(), Duration::from_millis(100));
    }

    #[test]
    fn adaptive_throttle_min_above_max_is_corrected() {
        let throttle = AdaptiveThrottle::new(Duration::from_secs(5), Duration::from_millis(50));
        assert_eq!(throttle.current_delay(), Duration::from_secs(5));
    }
}
