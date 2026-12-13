//! A rolling-window counter that caps how fast an action can be repeated.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub struct RateLimiter {
    limit: usize,
    window: Duration,
    hits: VecDeque<Instant>,
}

impl RateLimiter {
    pub fn new(limit: usize, window: Duration) -> Self {
        RateLimiter {
            limit,
            window,
            hits: VecDeque::new(),
        }
    }

    /// Records one call at `now`. Returns false, recording nothing, when the
    /// window is already full.
    pub fn allow(&mut self, now: Instant) -> bool {
        self.allow_up_to(now, 1) == 1
    }

    /// Records as many of `wanted` calls at `now` as the window has room for
    /// and returns how many that was.
    pub fn allow_up_to(&mut self, now: Instant, wanted: usize) -> usize {
        let room = self.room(now);
        let granted = wanted.min(room);
        self.hits.extend(std::iter::repeat_n(now, granted));
        granted
    }

    /// How many calls the window still has room for at `now`.
    pub fn room(&mut self, now: Instant) -> usize {
        while let Some(&oldest) = self.hits.front() {
            if now.duration_since(oldest) >= self.window {
                self.hits.pop_front();
            } else {
                break;
            }
        }
        self.limit.saturating_sub(self.hits.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_the_limit_and_recovers_when_the_window_moves() {
        let mut limiter = RateLimiter::new(3, Duration::from_secs(60));
        let start = Instant::now();
        assert!(limiter.allow(start));
        assert!(limiter.allow(start + Duration::from_secs(1)));
        assert!(limiter.allow(start + Duration::from_secs(2)));
        assert!(!limiter.allow(start + Duration::from_secs(3)));
        assert!(!limiter.allow(start + Duration::from_secs(59)));
        // The first hit has left the window; one slot is free again.
        assert!(limiter.allow(start + Duration::from_secs(60)));
        // So has the second, but the slot taken at 60 s still counts.
        assert!(limiter.allow(start + Duration::from_secs(61)));
        assert!(!limiter.allow(start + Duration::from_secs(61)));
    }

    #[test]
    fn a_batch_takes_only_what_fits() {
        let mut limiter = RateLimiter::new(5, Duration::from_secs(60));
        let start = Instant::now();
        assert_eq!(limiter.allow_up_to(start, 3), 3);
        assert_eq!(limiter.room(start), 2);
        assert_eq!(limiter.allow_up_to(start, 10), 2);
        assert_eq!(limiter.allow_up_to(start, 1), 0);
        assert!(!limiter.allow(start));
        assert_eq!(limiter.allow_up_to(start + Duration::from_secs(60), 4), 4);
    }

    #[test]
    fn a_refused_call_does_not_extend_the_block() {
        let mut limiter = RateLimiter::new(1, Duration::from_secs(10));
        let start = Instant::now();
        assert!(limiter.allow(start));
        for s in 1..10 {
            assert!(!limiter.allow(start + Duration::from_secs(s)));
        }
        assert!(limiter.allow(start + Duration::from_secs(10)));
    }
}
