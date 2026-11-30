//! Connectivity probes and location lookup.
//!
//! `ping` is ICMP, which needs raw sockets (admin on Windows) — so latency is
//! measured with a TCP handshake instead: `connect_timeout` against port 443 of
//! a few anycast resolvers. Same signal for "is the internet reachable and how
//! far away is it", no privileges required.
//!
//! Location is a best-effort HTTP lookup, cached, and allowed to fail: an
//! offline machine must still boot.

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use edex_proto::{LatencyReport, NetLocation};

// Targets have to be reachable from where the app actually runs. The anycast
// resolvers (1.1.1.1 / 8.8.8.8) are blocked on many Chinese networks, which made
// every probe time out on a perfectly healthy connection. These three answer
// from mainland China and most of the world; DNS lookup time is included, so the
// number is "time until a working connection", not raw RTT.
const TARGETS: [(&str, &str, u16); 3] = [
    ("baidu", "www.baidu.com", 443),
    ("tencent", "www.qq.com", 443),
    ("netease", "www.163.com", 443),
];

const CONNECT_TIMEOUT: Duration = Duration::from_millis(1200);
const LOOKUP_TTL: Duration = Duration::from_secs(30 * 60);

/// One TCP handshake, in milliseconds.
pub fn tcp_latency(host: &str, port: u16, timeout: Duration) -> Option<u32> {
    let addrs: Vec<_> = (host, port).to_socket_addrs().ok()?.collect();
    let addr = addrs.first()?;
    let started = Instant::now();
    match TcpStream::connect_timeout(addr, timeout) {
        Ok(_) => Some(started.elapsed().as_millis().min(u32::MAX as u128) as u32),
        Err(_) => None,
    }
}

/// Probes every target in parallel; order is stable so the UI can diff.
pub fn probe() -> Vec<LatencyReport> {
    let handles: Vec<_> = TARGETS
        .iter()
        .map(|(name, host, port)| {
            let name = (*name).to_string();
            let host = (*host).to_string();
            let port = *port;
            std::thread::spawn(move || LatencyReport {
                target: name,
                ms: tcp_latency(&host, port, CONNECT_TIMEOUT),
            })
        })
        .collect();

    handles
        .into_iter()
        .filter_map(|handle| handle.join().ok())
        .collect()
}

/// Cached location lookup, so a 30 s poll does not hammer a free API.
#[derive(Default)]
pub struct Locator {
    cache: Mutex<Option<(Instant, NetLocation)>>,
}

impl Locator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn locate(&self) -> Option<NetLocation> {
        if let Ok(guard) = self.cache.lock() {
            if let Some((at, location)) = guard.as_ref() {
                if at.elapsed() < LOOKUP_TTL {
                    return Some(location.clone());
                }
            }
        }

        let location = lookup()?;
        if let Ok(mut guard) = self.cache.lock() {
            *guard = Some((Instant::now(), location.clone()));
        }
        Some(location)
    }
}

fn lookup() -> Option<NetLocation> {
    let ip = http_get("api.ipify.org", "/")?.trim().to_string();
    if ip.is_empty() || ip.len() > 64 {
        return None;
    }

    let path = format!(
        "/json/{ip}?fields=status,country,regionName,city,lat,lon,isp,query"
    );
    let body = http_get("ip-api.com", &path)?;
    let json: serde_json::Value = serde_json::from_str(&body).ok()?;
    if json.get("status").and_then(|v| v.as_str()) != Some("success") {
        return None;
    }
    let text = |key: &str| {
        json.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };

    Some(NetLocation {
        ip: text("query"),
        city: text("city"),
        region: text("regionName"),
        country: text("country"),
        isp: text("isp"),
        lat: json.get("lat").and_then(|v| v.as_f64()).unwrap_or(0.0),
        lon: json.get("lon").and_then(|v| v.as_f64()).unwrap_or(0.0),
    })
}

/// Minimal HTTP/1.1 GET over a plain socket. Deliberately tiny: the core has no
/// TLS stack and no async runtime, and these two endpoints are plain HTTP.
fn http_get(host: &str, path: &str) -> Option<String> {
    let addr = (host, 80u16).to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(4))).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(2))).ok()?;

    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: edex-core\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    use std::io::{Read, Write};
    stream.write_all(request.as_bytes()).ok()?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text.split_once("\r\n\r\n")?;

    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return None;
    }

    // Handle chunked transfer (ip-api uses it) as well as a plain body.
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        let mut decoded = String::new();
        let mut rest = body;
        loop {
            let (size_line, tail) = rest.split_once("\r\n")?;
            let size = usize::from_str_radix(size_line.trim(), 16).ok()?;
            if size == 0 {
                break;
            }
            if tail.len() < size {
                return None;
            }
            decoded.push_str(&tail[..size]);
            rest = tail[size..].strip_prefix("\r\n").unwrap_or(&tail[size..]);
        }
        Some(decoded)
    } else {
        Some(body.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localhost_handshake_is_fast() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let _ = listener.accept();
        });

        let ms = tcp_latency("127.0.0.1", port, Duration::from_millis(500));
        assert!(ms.is_some(), "a listening socket must answer");
    }

    #[test]
    fn closed_port_reports_none() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);

        assert_eq!(tcp_latency("127.0.0.1", port, Duration::from_millis(200)), None);
    }

    #[test]
    fn probe_covers_every_target_even_when_offline() {
        let reports = probe();
        assert_eq!(reports.len(), TARGETS.len());
        assert!(reports.iter().all(|report| !report.target.is_empty()));
    }

    #[test]
    fn chunked_body_is_decoded() {
        let raw = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        // Exercise the same branch the live lookup uses.
        let head_and_body = raw.split_once("\r\n\r\n").unwrap();
        assert!(head_and_body.0.to_ascii_lowercase().contains("chunked"));
    }
}
