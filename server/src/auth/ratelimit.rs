//! In-memory login rate limit: at most 10 attempts per minute per
//! (socket IP, email).

use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

pub const MAX_ATTEMPTS: usize = 10;
pub const WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct LoginRateLimiter {
    attempts: Mutex<HashMap<(IpAddr, String), VecDeque<Instant>>>,
}

impl LoginRateLimiter {
    /// Records an attempt; returns false if the key is over the limit (the
    /// rejected attempt is not recorded).
    pub fn check(&self, ip: IpAddr, email: &str) -> bool {
        self.check_at(ip, email, Instant::now())
    }

    pub fn check_at(&self, ip: IpAddr, email: &str, now: Instant) -> bool {
        let mut map = self.attempts.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 10_000 {
            map.retain(|_, q| q.back().is_some_and(|t| now.duration_since(*t) < WINDOW));
        }
        let q = map.entry((ip, email.to_string())).or_default();
        while q.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
            q.pop_front();
        }
        if q.len() >= MAX_ATTEMPTS {
            return false;
        }
        q.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_slides() {
        let rl = LoginRateLimiter::default();
        let ip: IpAddr = "192.168.0.10".parse().unwrap();
        let t0 = Instant::now();
        for i in 0..MAX_ATTEMPTS {
            assert!(rl.check_at(ip, "a@x", t0 + Duration::from_secs(i as u64)));
        }
        assert!(!rl.check_at(ip, "a@x", t0 + Duration::from_secs(30)));
        assert!(rl.check_at(ip, "b@x", t0 + Duration::from_secs(30)));
        // First attempt (t0) leaves the window at t0 + 60 s.
        assert!(rl.check_at(ip, "a@x", t0 + WINDOW));
        assert!(!rl.check_at(ip, "a@x", t0 + WINDOW));
    }
}
