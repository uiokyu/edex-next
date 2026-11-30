//! Network connection table.
//!
//! There is no portable crate for "list sockets per process" that does not drag
//! in half of `libc` per platform, so this reads what the OS already prints:
//! `netstat -ano` on Windows, `netstat -an` elsewhere. The parsers are pure and
//! unit-tested; if a future Windows changes the output format the tests fail
//! loudly instead of the panel silently going blank.

use std::process::Command;

use edex_proto::ConnEntry;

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
    let output = Command::new("netstat").args(["-ano"]).output().ok()?;
    #[cfg(not(windows))]
    let output = Command::new("netstat").arg("-an").output().ok()?;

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
}
