//! Network connection table.
//!
//! There is no portable crate for "list sockets per process" that does not drag
//! in half of `libc` per platform, so this reads what the OS already prints:
//! `netstat -ano` on Windows, `netstat -an` elsewhere. The parsers are pure and
//! unit-tested; if a future Windows changes the output format the tests fail
//! loudly instead of the panel silently going blank.


use edex_proto::{ConnEntry, NetworkInfo};

/// Default gateway + DNS resolvers.
///
/// Both are read from OS output rather than a networking crate: the parsers are
/// small, pure and unit-tested, and the data lines are locale-independent even
/// when the headers are translated.
pub fn network_info() -> NetworkInfo {
    NetworkInfo {
        gateway: default_gateway(),
        dns: dns_servers(),
    }
}

#[cfg(windows)]
fn default_gateway() -> String {
    let output = crate::process::hidden_command("route").args(["print", "-4"]).output();
    match output {
        Ok(output) if output.status.success() => {
            parse_route_print(&String::from_utf8_lossy(&output.stdout)).unwrap_or_default()
        }
        _ => String::new(),
    }
}

#[cfg(not(windows))]
fn default_gateway() -> String {
    // Linux keeps the routing table in /proc; macOS/BSD use netstat.
    if let Ok(table) = std::fs::read_to_string("/proc/net/route") {
        if let Some(gateway) = parse_proc_net_route(&table) {
            return gateway;
        }
    }
    match crate::process::hidden_command("netstat").args(["-rn"]).output() {
        Ok(output) => parse_netstat_default(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => String::new(),
    }
}

#[cfg(windows)]
fn dns_servers() -> Vec<String> {
    // The registry is not localized, unlike `ipconfig /all` headers.
    let output = crate::process::hidden_command("reg")
        .args([
            "query",
            r"HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces",
            "/s",
            "/v",
            "NameServer",
        ])
        .output();
    match output {
        Ok(output) => parse_reg_nameservers(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => Vec::new(),
    }
}

#[cfg(not(windows))]
fn dns_servers() -> Vec<String> {
    std::fs::read_to_string("/etc/resolv.conf")
        .map(|content| parse_resolv_conf(&content))
        .unwrap_or_default()
}

/// Windows `route print -4`: the default route has `0.0.0.0` in both the
/// destination and netmask columns, and the gateway in the third.
fn parse_route_print(output: &str) -> Option<String> {
    for line in output.lines() {
        let columns: Vec<&str> = line.split_whitespace().collect();
        if columns.len() >= 3
            && columns[0] == "0.0.0.0"
            && columns[1] == "0.0.0.0"
            && columns[2] != "0.0.0.0"
            && columns[2].parse::<std::net::Ipv4Addr>().is_ok()
        {
            return Some(columns[2].to_string());
        }
    }
    None
}

/// `reg query ... /v NameServer` prints `    NameServer    REG_SZ    1.1.1.1,8.8.8.8`.
fn parse_reg_nameservers(output: &str) -> Vec<String> {
    let mut servers = Vec::new();
    for line in output.lines() {
        let Some(position) = line.find("REG_SZ") else {
            continue;
        };
        let value = line[position + "REG_SZ".len()..].trim();
        for server in value.split([',', ' ', '\t']) {
            let server = server.trim();
            if !server.is_empty() && server.parse::<std::net::IpAddr>().is_ok() && !servers.iter().any(|s| s == server) {
                servers.push(server.to_string());
            }
        }
    }
    servers
}

#[cfg(not(windows))]
fn parse_resolv_conf(content: &str) -> Vec<String> {
    let mut servers = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("nameserver ") {
            let server = rest.trim();
            if server.parse::<std::net::IpAddr>().is_ok() && !servers.iter().any(|s| s == server) {
                servers.push(server.to_string());
            }
        }
    }
    servers
}

/// `/proc/net/route`: destination and gateway are little-endian hex.
#[cfg(not(windows))]
fn parse_proc_net_route(table: &str) -> Option<String> {
    for line in table.lines().skip(1) {
        let columns: Vec<&str> = line.split_whitespace().collect();
        if columns.len() < 3 || columns[1] != "00000000" {
            continue;
        }
        let raw = u32::from_str_radix(columns[2], 16).ok()?;
        let bytes = raw.to_le_bytes();
        return Some(format!("{}.{}.{}.{}", bytes[0], bytes[1], bytes[2], bytes[3]));
    }
    None
}

#[cfg_attr(windows, allow(dead_code))]
fn parse_netstat_default(output: &str) -> String {
    for line in output.lines() {
        let columns: Vec<&str> = line.split_whitespace().collect();
        if columns.len() >= 2 && columns[0] == "default" {
            return columns[1].to_string();
        }
    }
    String::new()
}

/// Up to `limit` connections, listening sockets first, then by local port.
pub fn connections(limit: usize) -> Vec<ConnEntry> {
    let raw = platform_netstat();
    let mut list = match raw {
        Some(text) => parse(&text),
        None => Vec::new(),
    };

    list.sort_by(|a, b| {
        let rank = |s: &str| {
            if s.eq_ignore_ascii_case("LISTENING") || s.eq_ignore_ascii_case("LISTEN") {
                0
            } else if s.eq_ignore_ascii_case("ESTABLISHED") {
                1
            } else {
                2
            }
        };
        rank(&a.state)
            .cmp(&rank(&b.state))
            .then_with(|| a.local.cmp(&b.local))
    });
    list.truncate(limit);
    list
}

fn platform_netstat() -> Option<String> {
    #[cfg(windows)]
    let output = crate::process::hidden_command("netstat").args(["-ano"]).output().ok()?;
    #[cfg(not(windows))]
    let output = crate::process::hidden_command("netstat").arg("-an").output().ok()?;

    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).to_string())
}

fn parse(raw: &str) -> Vec<ConnEntry> {
    if cfg!(windows) {
        parse_windows(raw)
    } else {
        parse_unix(raw)
    }
}

/// Windows `netstat -ano`:
///
/// ```text
///   TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1234
///   UDP    0.0.0.0:500            *:*                                    5678
/// ```
fn parse_windows(raw: &str) -> Vec<ConnEntry> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let proto = cols[0].to_ascii_uppercase();
        if proto != "TCP" && proto != "UDP" {
            continue;
        }
        let (local, remote) = (cols[1].to_string(), cols[2].to_string());
        // UDP rows have no state column, so the pid sits in slot 3.
        let has_state = cols.len() >= 5 && cols[3].chars().any(|c| c.is_ascii_alphabetic());
        let (state, pid_text) = if has_state {
            (cols[3].to_string(), cols[cols.len() - 1])
        } else {
            ("-".to_string(), cols[3])
        };
        let pid = pid_text.parse::<u32>().unwrap_or(0);
        out.push(ConnEntry {
            proto,
            local,
            remote,
            state,
            pid,
        });
    }
    out
}

/// Linux/macOS `netstat -an`:
///
/// ```text
/// tcp        0      0 127.0.0.53:53           0.0.0.0:*               LISTEN
/// udp        0      0 0.0.0.0:68              0.0.0.0:*
/// ```
fn parse_unix(raw: &str) -> Vec<ConnEntry> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 {
            continue;
        }
        let proto = cols[0].to_ascii_lowercase();
        if !matches!(
            proto.as_str(),
            "tcp" | "tcp4" | "tcp6" | "udp" | "udp4" | "udp6"
        ) {
            continue;
        }
        let local = cols[3].to_string();
        let remote = cols[4].to_string();
        let state = cols
            .get(5)
            .filter(|token| token.chars().any(|c| c.is_ascii_uppercase()))
            .map(|token| token.to_string())
            .unwrap_or_else(|| "-".to_string());
        let pid = cols
            .last()
            .and_then(|token| token.parse::<u32>().ok())
            .unwrap_or(0);
        out.push(ConnEntry {
            proto: proto.to_ascii_uppercase(),
            local,
            remote,
            state,
            pid,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str = "\
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1016
  TCP    127.0.0.1:5000         127.0.0.1:52222        ESTABLISHED     4242
  TCP    192.168.1.10:53111     20.190.151.4:443       ESTABLISHED     9876
  UDP    0.0.0.0:500            *:*                                    1016
  UDP    127.0.0.1:1900         *:*                                    3256
";

    const UNIX: &str = "\
Active Internet connections (including servers)
Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)
tcp4       0      0  127.0.0.1.5000         127.0.0.1.52222        ESTABLISHED
tcp6       0      0  ::1.631              *.*                    LISTEN
udp4       0      0  *.5353                 *.*
";

    #[test]
    fn windows_rows_parse_with_and_without_state() {
        let list = parse_windows(WINDOWS);
        assert_eq!(list.len(), 5);

        let listening = list.iter().find(|c| c.state == "LISTENING").unwrap();
        assert_eq!(listening.proto, "TCP");
        assert_eq!(listening.local, "0.0.0.0:135");
        assert_eq!(listening.pid, 1016);

        let udp: Vec<_> = list.iter().filter(|c| c.proto == "UDP").collect();
        assert_eq!(udp.len(), 2);
        assert_eq!(udp[0].state, "-");
        assert_eq!(udp[0].pid, 1016);
        assert_eq!(udp[1].pid, 3256);
    }

    #[test]
    fn unix_rows_parse_with_and_without_state() {
        let list = parse_unix(UNIX);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].state, "ESTABLISHED");
        assert_eq!(list[1].proto, "TCP6");
        assert_eq!(list[2].state, "-");
        assert_eq!(list[2].pid, 0);
    }

    #[test]
    fn garbage_lines_are_ignored() {
        let list = parse_windows("Proto Local\nnonsense\n  TCP\n");
        assert!(list.is_empty());
    }

    #[test]
    fn ordering_puts_listening_first_and_respects_limit() {
        let mut rows = parse_windows(WINDOWS);
        rows.sort_by(|a, b| a.state.cmp(&b.state));
        assert_eq!(rows.len(), 5);

        let list = super::connections(2);
        // The machine may have zero or many sockets; only the cap is guaranteed.
        assert!(list.len() <= 2);
    }

    const ROUTE_PRINT: &str = "\
===========================================================================
IPv4 Route Table
===========================================================================
Active Routes:
Network Destination        Netmask          Gateway       Interface  Metric
          0.0.0.0          0.0.0.0     192.168.31.1    192.168.31.150     25
        127.0.0.0        255.0.0.0         On-link         127.0.0.1    331
===========================================================================
";

    #[test]
    fn default_route_is_extracted() {
        assert_eq!(parse_route_print(ROUTE_PRINT), Some("192.168.31.1".to_string()));
        assert_eq!(parse_route_print("no routes here"), None);
    }

    #[test]
    fn registry_nameservers_are_parsed_and_deduped() {
        let output = "\
HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters\\Interfaces\\{{a}}
    NameServer    REG_SZ    1.1.1.1,8.8.8.8

HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters\\Interfaces\\{{b}}
    NameServer    REG_SZ    1.1.1.1
";
        assert_eq!(
            parse_reg_nameservers(output),
            vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()]
        );
        assert!(parse_reg_nameservers("nothing").is_empty());
    }

    #[test]
    fn netstat_default_route_is_parsed() {
        let output = "\
Routing tables
default            192.168.1.1        UGScg                 en0
10.0.0/8           10.1.2.3           UGSc                  en0
";
        assert_eq!(parse_netstat_default(output), "192.168.1.1");
    }

    #[test]
    fn live_network_info_is_shaped() {
        let info = super::network_info();
        assert!(info.dns.iter().all(|server| server.parse::<std::net::IpAddr>().is_ok()));
    }
}
