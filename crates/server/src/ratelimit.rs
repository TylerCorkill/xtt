//! Token buckets: one per connection, and [`KeyedLimiter`] for one per key.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Mutex;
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

    /// No whole token left.
    pub fn is_empty(&mut self) -> bool {
        self.refill(Instant::now());
        self.tokens < 1.0
    }

    /// Refilled back to its burst, so as good as a fresh bucket.
    pub fn is_full(&mut self) -> bool {
        self.refill(Instant::now());
        self.tokens >= self.burst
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

/// Counts failures per key in a token bucket each (`burst` failures, refilling at `rate`
/// per second) and reports when a key has used them all up.
pub struct KeyedLimiter<K> {
    rate: f64,
    burst: f64,
    buckets: Mutex<HashMap<K, TokenBucket>>,
}

/// Above this many tracked keys, buckets that have refilled completely are dropped.
const PRUNE_ABOVE: usize = 4096;

impl<K: Hash + Eq + Clone> KeyedLimiter<K> {
    pub fn new(rate_per_sec: f64, burst: f64) -> Self {
        Self {
            rate: rate_per_sec,
            burst,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Record a failure for `key`; true when that exhausts its allowance. The key is then
    /// forgotten, so the caller is expected to revoke whatever it stands for.
    pub fn fail(&self, key: &K) -> bool {
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= PRUNE_ABOVE && !map.contains_key(key) {
            map.retain(|_, b| !b.is_full());
        }
        let bucket = map
            .entry(key.clone())
            .or_insert_with(|| TokenBucket::new(self.rate, self.burst));
        let exhausted = !bucket.try_take() || bucket.is_empty();
        if exhausted {
            map.remove(key);
        }
        exhausted
    }

    /// Forget `key`'s failures (after a success).
    pub fn clear(&self, key: &K) {
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(key);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.buckets.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn keyed_limiter_exhausts_per_key() {
        let l = KeyedLimiter::new(1.0 / 600.0, 5.0);
        for _ in 0..4 {
            assert!(!l.fail(&1));
        }
        // Another key is independent.
        assert!(!l.fail(&2));
        // The fifth failure exhausts key 1, which is then forgotten.
        assert!(l.fail(&1));
        assert_eq!(l.len(), 1);
        assert!(!l.fail(&1));
        // A success clears the count.
        for _ in 0..3 {
            assert!(!l.fail(&2));
        }
        l.clear(&2);
        for _ in 0..4 {
            assert!(!l.fail(&2));
        }
        assert!(l.fail(&2));
    }

    #[test]
    fn many_keys_prune_the_refilled_ones() {
        // Refills instantly: every bucket but the one just failed is back to full.
        let l = KeyedLimiter::new(1e9, 5.0);
        for k in 0..PRUNE_ABOVE {
            assert!(!l.fail(&k));
        }
        assert_eq!(l.len(), PRUNE_ABOVE);
        assert!(!l.fail(&PRUNE_ABOVE));
        assert_eq!(l.len(), 1);
    }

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
