//! The server's edge ([ADR 0041](../../docs/adr/0041-web-sign-in-and-hardening.md)):
//! who a request comes from, how often they may try, and the headers every
//! answer carries. TLS and HSTS are the reverse proxy's.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use axum::extract::{ConnectInfo, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use clockblock_model::time::MonotonicNanos;
use ipnet::IpNet;

use crate::AppState;

/// How long a request may take, its body included.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Bodies, unless a route says otherwise: codes and small forms.
pub const BODY_LIMIT: usize = 16 * 1024;
/// A whole scope: rules, categories and their matchers.
pub const SYNC_BODY_LIMIT: usize = 2 * 1024 * 1024;

/// Nothing but the page's own stylesheet and forms.
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; style-src 'self'; form-action 'self'; \
     base-uri 'none'; frame-ancestors 'none'";

/// Headers for every answer, errors included.
pub async fn secure_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    // Tokens, codes and personal pages: nothing keeps a copy.
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    res
}

/// The client a request comes from. Only a trusted proxy is believed about
/// who is behind it: each one adds the address it saw at the end of
/// `X-Forwarded-For`, so the list is read from the end, up to the first
/// address that is not a trusted proxy. What comes before is the client's
/// own claim.
fn client_address(peer: IpAddr, headers: &HeaderMap, trusted: &[IpNet]) -> IpAddr {
    let forwarded: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .collect();
    let mut client = peer.to_canonical();
    for hop in forwarded.into_iter().rev() {
        if !trusted.iter().any(|net| net.contains(&client)) {
            break;
        }
        let Some(address) = hop
            .parse::<IpAddr>()
            .or_else(|_| hop.parse::<SocketAddr>().map(|a| a.ip()))
            .ok()
        else {
            break;
        };
        client = address.to_canonical();
    }
    client
}

/// Tries per client address: each may use `per_minute` at once, and gets
/// them back over a minute. In memory, so per server process.
pub struct Limiter {
    per_minute: u32,
    buckets: Mutex<HashMap<IpAddr, Bucket>>,
}

struct Bucket {
    left: f64,
    at: MonotonicNanos,
}

/// Addresses remembered at most, so that many of them can't fill the memory.
const MAX_BUCKETS: usize = 10_000;

impl Limiter {
    fn new(per_minute: u32) -> Self {
        Self {
            per_minute,
            buckets: Mutex::default(),
        }
    }

    /// Uses one try, or says how long until the next one.
    fn try_now(&self, client: IpAddr, now: MonotonicNanos) -> Result<(), Duration> {
        let full = f64::from(self.per_minute);
        let per_second = full / 60.0;
        let refilled = |b: &Bucket| {
            let waited = Duration::from_nanos(now.0.saturating_sub(b.at.0)).as_secs_f64();
            (b.left + waited * per_second).min(full)
        };
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        if buckets.len() >= MAX_BUCKETS {
            buckets.retain(|_, b| refilled(b) < full);
            if buckets.len() >= MAX_BUCKETS {
                buckets.clear();
            }
        }
        let bucket = buckets.entry(one_household(client)).or_insert(Bucket {
            left: full,
            at: now,
        });
        bucket.left = refilled(bucket);
        bucket.at = now;
        if bucket.left < 1.0 {
            return Err(Duration::from_secs_f64((1.0 - bucket.left) / per_second));
        }
        bucket.left -= 1.0;
        Ok(())
    }
}

/// One IPv6 connection gets a whole /64 to pick addresses from.
fn one_household(client: IpAddr) -> IpAddr {
    match client {
        IpAddr::V4(_) => client,
        IpAddr::V6(a) => {
            let [a, b, c, d, ..] = a.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
    }
}

/// What is limited, each on its own count.
pub struct Limits {
    /// Enrollment attempts: 40-bit codes stay out of reach of guessing.
    pub enroll: Limiter,
    /// Signing in and the page's forms.
    pub web: Limiter,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            enroll: Limiter::new(10),
            web: Limiter::new(30),
        }
    }
}

/// Too many tries: how long to wait.
#[derive(Debug, PartialEq, Eq)]
pub struct TooMany(pub Duration);

impl TooMany {
    /// For `Retry-After`: whole seconds, at least one.
    pub fn seconds(&self) -> u64 {
        self.0.as_secs_f64().ceil().max(1.0) as u64
    }
}

/// Counts this request against `limiter`.
pub fn check(state: &AppState, parts: &Parts, limiter: &Limiter) -> Result<(), TooMany> {
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |c| c.0.ip());
    let client = client_address(peer, &parts.headers, &state.trusted_proxies);
    limiter
        .try_now(client, state.clock.now().mono)
        .map_err(|wait| {
            tracing::warn!(%client, path = parts.uri.path(), "too many tries");
            TooMany(wait)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn client(peer: &str, forwarded: &[&'static str], trusted: &[&str]) -> String {
        let mut headers = HeaderMap::new();
        for f in forwarded {
            headers.append("x-forwarded-for", HeaderValue::from_static(f));
        }
        let trusted: Vec<IpNet> = trusted.iter().map(|t| t.parse().unwrap()).collect();
        client_address(ip(peer), &headers, &trusted).to_string()
    }

    #[test]
    fn only_trusted_proxies_say_who_is_behind_them() {
        let pods = &["10.42.0.0/16"][..];
        // Nobody is trusted: the header is just something the client wrote.
        assert_eq!(client("203.0.113.9", &["1.2.3.4"], &[]), "203.0.113.9");
        assert_eq!(client("203.0.113.9", &["1.2.3.4"], pods), "203.0.113.9");
        // Through the proxy, it is what the proxy saw.
        assert_eq!(client("10.42.0.7", &["192.168.1.30"], pods), "192.168.1.30");
        // A client's own entries come first and are not believed.
        assert_eq!(
            client("10.42.0.7", &["1.2.3.4, 192.168.1.30"], pods),
            "192.168.1.30"
        );
        assert_eq!(
            client("10.42.0.7", &["1.2.3.4", "192.168.1.30"], pods),
            "192.168.1.30"
        );
        // Two proxies in a row, and one that adds ports.
        assert_eq!(
            client("10.42.0.7", &["192.168.1.30:5123, 10.42.0.9"], pods),
            "192.168.1.30"
        );
        // Nothing usable: the proxy itself.
        assert_eq!(client("10.42.0.7", &[], pods), "10.42.0.7");
        assert_eq!(
            client("10.42.0.7", &["1.2.3.4, unknown"], pods),
            "10.42.0.7"
        );
        // A dual-stack listener shows IPv4 peers as IPv6.
        assert_eq!(
            client("::ffff:10.42.0.7", &["192.168.1.30"], pods),
            "192.168.1.30"
        );
    }

    #[test]
    fn tries_run_out_and_come_back() {
        let limiter = Limiter::new(10);
        let at = |secs: u64| MonotonicNanos(secs * 1_000_000_000);
        let a = ip("192.168.1.30");
        for _ in 0..10 {
            assert_eq!(limiter.try_now(a, at(0)), Ok(()));
        }
        assert_eq!(limiter.try_now(a, at(0)), Err(Duration::from_secs(6)));
        // Someone else is not concerned.
        assert_eq!(limiter.try_now(ip("192.168.1.31"), at(0)), Ok(()));
        // One comes back every six seconds, and waiting longer than a minute
        // gives no more than ten.
        assert_eq!(limiter.try_now(a, at(7)), Ok(()));
        assert!(limiter.try_now(a, at(7)).is_err());
        for _ in 0..10 {
            assert_eq!(limiter.try_now(a, at(3600)), Ok(()));
        }
        assert!(limiter.try_now(a, at(3600)).is_err());
    }

    #[test]
    fn an_ipv6_household_counts_as_one() {
        let limiter = Limiter::new(1);
        let now = MonotonicNanos(0);
        assert!(limiter.try_now(ip("2001:db8:1:2::1"), now).is_ok());
        assert!(limiter.try_now(ip("2001:db8:1:2:abcd::9"), now).is_err());
        assert!(limiter.try_now(ip("2001:db8:1:3::1"), now).is_ok());
    }

    #[test]
    fn memory_stays_bounded() {
        let limiter = Limiter::new(1);
        for i in 0..(MAX_BUCKETS as u32 * 2 + 5) {
            let client = IpAddr::V4(Ipv4Addr::from(i));
            assert!(limiter.try_now(client, MonotonicNanos(0)).is_ok());
        }
        assert!(limiter.buckets.lock().unwrap().len() <= MAX_BUCKETS);
    }

    #[test]
    fn waits_are_whole_seconds() {
        assert_eq!(TooMany(Duration::from_millis(5_200)).seconds(), 6);
        assert_eq!(TooMany(Duration::ZERO).seconds(), 1);
    }
}
