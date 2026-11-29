//! Per-connection token bucket.

use tokio::time::Instant;

#[derive(Debug)]
pub struct TokenBucket {
    rate: f64,
    burst: f64,
    tokens: f64,
    last: Instant,
}

impl TokenBucket {
    pub fn new(rate_per_sec: f64, burst: f64) -> Self {
        Self {
            rate: rate_per_sec,
            burst,
            tokens: burst,
            last: Instant::now(),
        }
    }

    /// Take one token; false if the bucket is empty.
    pub fn try_take(&mut self) -> bool {
        self.try_take_at(Instant::now())
    }

    /// Take one token, going into debt if empty; returns how long the caller should wait
    /// before acting (zero when a token was available). Used to throttle instead of drop.
    pub fn take_or_delay(&mut self) -> std::time::Duration {
        self.take_or_delay_at(Instant::now())
    }

    fn take_or_delay_at(&mut self, now: Instant) -> std::time::Duration {
        self.refill(now);
        self.tokens -= 1.0;
        if self.tokens >= 0.0 {
            std::time::Duration::ZERO
        } else {
            std::time::Duration::from_secs_f64(-self.tokens / self.rate)
        }
    }

    fn refill(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + dt * self.rate).min(self.burst);
    }

    fn try_take_at(&mut self, now: Instant) -> bool {
        self.refill(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn burst_then_refill() {
        let mut b = TokenBucket::new(10.0, 5.0);
        let t0 = b.last;
        for _ in 0..5 {
            assert!(b.try_take_at(t0));
        }
        assert!(!b.try_take_at(t0));
        // 100ms at 10/s = 1 token.
        assert!(b.try_take_at(t0 + Duration::from_millis(100)));
        assert!(!b.try_take_at(t0 + Duration::from_millis(100)));
    }

    #[test]
    fn debt_delays() {
        let mut b = TokenBucket::new(10.0, 2.0);
        let t0 = b.last;
        assert_eq!(b.take_or_delay_at(t0), Duration::ZERO);
        assert_eq!(b.take_or_delay_at(t0), Duration::ZERO);
        let d = b.take_or_delay_at(t0);
        assert!((d.as_secs_f64() - 0.1).abs() < 1e-9);
    }
}
