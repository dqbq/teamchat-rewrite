//! Per-agent post rate limiting (token bucket).
//!
//! Twenty engineers posting verdicts at once is normal; one runaway
//! loop flooding a room is not. The bucket refills over time so bursts
//! are fine and sustained flooding is refused with a retry hint.

#[derive(Debug, Clone, Copy)]
pub struct TokenBucket {
    capacity: f64,
    refill_per_sec: f64,
    tokens: f64,
    last_refill: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited {
    pub retry_after_secs: u64,
}

impl TokenBucket {
    /// `capacity` posts of burst, refilling at `refill_per_sec`.
    pub fn new(capacity: u32, refill_per_sec: f64, now: i64) -> TokenBucket {
        TokenBucket {
            capacity: f64::from(capacity),
            refill_per_sec,
            tokens: f64::from(capacity),
            last_refill: now,
        }
    }

    /// Default posting budget: burst of 30, then one post every 2s.
    pub fn posting_default(now: i64) -> TokenBucket {
        TokenBucket::new(30, 0.5, now)
    }

    fn refill(&mut self, now: i64) {
        if now > self.last_refill {
            let elapsed = (now - self.last_refill) as f64;
            self.tokens = (self.tokens + elapsed * self.refill_per_sec).min(self.capacity);
            self.last_refill = now;
        }
    }

    pub fn try_take(&mut self, now: i64) -> Result<(), RateLimited> {
        self.refill(now);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            Ok(())
        } else {
            let missing = 1.0 - self.tokens;
            let wait = (missing / self.refill_per_sec).ceil();
            Err(RateLimited {
                retry_after_secs: wait.max(1.0) as u64,
            })
        }
    }

    pub fn available(&mut self, now: i64) -> u32 {
        self.refill(now);
        self.tokens.floor() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_then_limit_then_refill() {
        let mut bucket = TokenBucket::new(3, 1.0, 100);
        assert!(bucket.try_take(100).is_ok());
        assert!(bucket.try_take(100).is_ok());
        assert!(bucket.try_take(100).is_ok());
        assert_eq!(
            bucket.try_take(100),
            Err(RateLimited {
                retry_after_secs: 1
            })
        );
        assert!(bucket.try_take(101).is_ok());
    }

    #[test]
    fn refill_caps_at_capacity() {
        let mut bucket = TokenBucket::new(2, 10.0, 0);
        assert!(bucket.try_take(0).is_ok());
        assert_eq!(bucket.available(10_000), 2);
    }

    #[test]
    fn clock_going_backwards_does_not_drain() {
        let mut bucket = TokenBucket::posting_default(500);
        assert!(bucket.try_take(400).is_ok());
        assert_eq!(bucket.available(400), 29);
    }
}
