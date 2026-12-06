//! Pairing credentials and brute-force protection.

use rand::Rng;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    /// 6-digit PIN typed by hand on the phone.
    pub pin: String,
    /// Long random token embedded in the QR code.
    pub token: String,
}

impl Credentials {
    pub fn generate() -> Self {
        let mut rng = rand::rng();
        let pin = format!("{:06}", rng.random_range(0..1_000_000u32));
        let bytes: [u8; 16] = rng.random();
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Self { pin, token }
    }

    /// True if either the PIN or the token matches (compared in constant time).
    pub fn check(&self, pin: Option<&str>, token: Option<&str>) -> bool {
        let pin_ok = pin
            .map(|p| {
                let p = p.trim();
                !p.is_empty() && ct_eq(p.as_bytes(), self.pin.as_bytes())
            })
            .unwrap_or(false);
        let token_ok = token
            .map(|t| {
                let t = t.trim();
                !t.is_empty() && ct_eq(t.as_bytes(), self.token.as_bytes())
            })
            .unwrap_or(false);
        pin_ok | token_ok
    }
}

pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b) {
        d |= x ^ y;
    }
    d == 0
}

/// Blocks an IP after `max` failed attempts until `window` has passed since the first failure.
pub struct RateLimiter {
    map: HashMap<IpAddr, (u32, Instant)>,
    max: u32,
    window: Duration,
}

impl RateLimiter {
    pub fn new(max: u32, window: Duration) -> Self {
        Self {
            map: HashMap::new(),
            max,
            window,
        }
    }

    pub fn allowed(&mut self, ip: IpAddr, now: Instant) -> bool {
        match self.map.get(&ip) {
            Some((_, first)) if now.duration_since(*first) >= self.window => {
                self.map.remove(&ip);
                true
            }
            Some((count, _)) => *count < self.max,
            None => true,
        }
    }

    pub fn fail(&mut self, ip: IpAddr, now: Instant) {
        let e = self.map.entry(ip).or_insert((0, now));
        if now.duration_since(e.1) >= self.window {
            *e = (0, now);
        }
        e.0 += 1;
    }

    pub fn ok(&mut self, ip: IpAddr) {
        self.map.remove(&ip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn generated_credentials_have_expected_shape() {
        let c = Credentials::generate();
        assert_eq!(c.pin.len(), 6);
        assert!(c.pin.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(c.token.len(), 32);
        assert_ne!(Credentials::generate().token, c.token);
    }

    #[test]
    fn check_accepts_pin_or_token_only() {
        let c = Credentials {
            pin: "012345".into(),
            token: "abc123".into(),
        };
        assert!(c.check(Some("012345"), None));
        assert!(c.check(Some(" 012345 "), None));
        assert!(c.check(None, Some("abc123")));
        assert!(!c.check(Some("012346"), None));
        assert!(!c.check(None, Some("abc12")));
        assert!(!c.check(None, None));
        assert!(!c.check(Some(""), Some("")));
    }

    #[test]
    fn rate_limiter_locks_then_recovers() {
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9));
        let other = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10));
        let mut rl = RateLimiter::new(3, Duration::from_secs(60));
        let t0 = Instant::now();
        for _ in 0..3 {
            assert!(rl.allowed(ip, t0));
            rl.fail(ip, t0);
        }
        assert!(!rl.allowed(ip, t0 + Duration::from_secs(10)));
        assert!(rl.allowed(other, t0));
        assert!(rl.allowed(ip, t0 + Duration::from_secs(61)));
        rl.fail(ip, t0 + Duration::from_secs(62));
        rl.ok(ip);
        assert!(rl.allowed(ip, t0 + Duration::from_secs(63)));
    }
}
