//! Login throttling, in memory: one instance, so the state lives in this
//! process (as in Converge).
//!
//! Only failures count. More than `PER_ADDR` failures from one address, or
//! `PER_ACCOUNT` for one email, within `WINDOW` blocks that address or email
//! for `BLOCK`. Accounts are never locked for good: the cost of guessing goes
//! up, and the owner can always get in again after five minutes.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const WINDOW: Duration = Duration::from_secs(60);
pub const BLOCK: Duration = Duration::from_secs(300);
pub const PER_ADDR: u32 = 10;
pub const PER_ACCOUNT: u32 = 5;
/// Past this many tracked keys, expired entries are swept on the next write.
const SWEEP_AT: usize = 10_000;

#[derive(Clone, Copy)]
struct Entry {
    window_start: Instant,
    failures: u32,
    blocked_until: Option<Instant>,
}

#[derive(Default)]
pub struct LoginLimiter {
    entries: Mutex<HashMap<String, Entry>>,
}

fn addr_key(addr: Option<IpAddr>) -> Option<String> {
    addr.map(|a| format!("ip:{a}"))
}

fn account_key(email: &str) -> String {
    format!("email:{}", email.trim().to_lowercase())
}

impl LoginLimiter {
    /// Whether a login attempt may go ahead at all.
    pub fn allowed(&self, addr: Option<IpAddr>, email: &str, now: Instant) -> bool {
        let map = self.entries.lock().expect("limiter lock");
        let blocked = |k: &str| map.get(k).and_then(|e| e.blocked_until).is_some_and(|t| now < t);
        !(addr_key(addr).is_some_and(|k| blocked(&k)) || blocked(&account_key(email)))
    }

    pub fn failed(&self, addr: Option<IpAddr>, email: &str, now: Instant) {
        let mut map = self.entries.lock().expect("limiter lock");
        if map.len() > SWEEP_AT {
            map.retain(|_, e| now.duration_since(e.window_start) < WINDOW || e.blocked_until.is_some_and(|t| now < t));
        }
        let mut bump = |key: String, limit: u32| {
            let e = map.entry(key).or_insert(Entry { window_start: now, failures: 0, blocked_until: None });
            if now.duration_since(e.window_start) >= WINDOW {
                *e = Entry { window_start: now, failures: 0, blocked_until: e.blocked_until };
            }
            e.failures += 1;
            if e.failures > limit {
                e.blocked_until = Some(now + BLOCK);
            }
        };
        if let Some(k) = addr_key(addr) {
            bump(k, PER_ADDR);
        }
        bump(account_key(email), PER_ACCOUNT);
    }

    /// A successful login clears the account's failures (not the address's:
    /// one right password must not reset a spray across many accounts).
    pub fn succeeded(&self, email: &str) {
        self.entries.lock().expect("limiter lock").remove(&account_key(email));
    }
}

/// Requests per key per minute, for routes anyone with a link may call:
/// share views and the API. Over the limit answers 429 until the minute
/// is over.
pub struct Throttle {
    per_minute: u32,
    entries: Mutex<HashMap<String, (Instant, u32)>>,
}

impl Default for Throttle {
    fn default() -> Self {
        Throttle { per_minute: 240, entries: Mutex::default() }
    }
}

impl Throttle {
    pub fn with_limit(per_minute: u32) -> Self {
        Throttle { per_minute, entries: Mutex::default() }
    }

    pub fn allow(&self, key: &str, now: Instant) -> bool {
        let mut map = self.entries.lock().expect("throttle lock");
        if map.len() > SWEEP_AT {
            map.retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
        }
        let e = map.entry(key.to_string()).or_insert((now, 0));
        if now.duration_since(e.0) >= WINDOW {
            *e = (now, 0);
        }
        e.1 += 1;
        e.1 <= self.per_minute
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    #[test]
    fn account_blocks_after_five_failures_then_recovers() {
        let l = LoginLimiter::default();
        let t = Instant::now();
        for i in 0..PER_ACCOUNT {
            assert!(l.allowed(ip("10.0.0.1"), "a@x.nl", t), "attempt {i}");
            l.failed(ip("10.0.0.1"), "A@x.nl ", t);
        }
        assert!(l.allowed(ip("10.0.0.1"), "a@x.nl", t), "five failures are still allowed");
        l.failed(ip("10.0.0.1"), "a@x.nl", t);
        assert!(!l.allowed(ip("10.0.0.2"), "a@x.nl", t), "blocked for that email from anywhere");
        assert!(l.allowed(ip("10.0.0.1"), "b@x.nl", t), "the address itself is not blocked yet");
        assert!(l.allowed(ip("10.0.0.1"), "a@x.nl", t + BLOCK + Duration::from_secs(1)));
    }

    #[test]
    fn address_blocks_a_spray_across_accounts() {
        let l = LoginLimiter::default();
        let t = Instant::now();
        for i in 0..=PER_ADDR {
            l.failed(ip("10.0.0.9"), &format!("u{i}@x.nl"), t);
        }
        assert!(!l.allowed(ip("10.0.0.9"), "new@x.nl", t));
        assert!(l.allowed(ip("10.0.0.8"), "new@x.nl", t));
        l.succeeded("u1@x.nl");
        assert!(!l.allowed(ip("10.0.0.9"), "new@x.nl", t), "success elsewhere keeps the address blocked");
    }

    #[test]
    fn the_throttle_counts_per_key_per_minute() {
        let t = Throttle::with_limit(3);
        let now = Instant::now();
        assert!((0..3).all(|_| t.allow("ip:a", now)));
        assert!(!t.allow("ip:a", now));
        assert!(t.allow("ip:b", now));
        assert!(t.allow("ip:a", now + WINDOW));
    }

    #[test]
    fn failures_spread_over_windows_never_block() {
        let l = LoginLimiter::default();
        let mut t = Instant::now();
        for _ in 0..20 {
            l.failed(None, "slow@x.nl", t);
            assert!(l.allowed(None, "slow@x.nl", t), "4 per window stays under 5");
            t += WINDOW / 4;
        }
    }
}
