//! Login-shell environment capture.
//!
//! The old app depended on the npm `shell-env` package for one reason: a GUI
//! launched from Explorer/Finder has a different `PATH` than a terminal, so
//! `node`/`cargo`/`code` etc. are invisible to the spawned shell. We reproduce
//! that here, minus the dependency: ask the user's login shell what its
//! environment looks like, then hand it to the PTY.

use std::collections::HashMap;

/// Best-effort environment of the user's login shell.
///
/// Never fails: if the shell cannot be interrogated we return the current
/// process environment, which is what a naive implementation would have done
/// anyway.
pub fn login_shell_env(shell: &str) -> Vec<(String, String)> {
    let captured = capture(shell);
    if captured.is_empty() {
        return std::env::vars().collect();
    }
    captured
}

#[cfg(windows)]
fn capture(_shell: &str) -> Vec<(String, String)> {
    // `cmd /c set` dumps the merged machine+user environment as KEY=VALUE lines.
    let out = crate::process::hidden_command("cmd.exe")
        .args(["/C", "set"])
        .output();
    match out {
        Ok(out) if out.status.success() => parse_env_block(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

#[cfg(not(windows))]
fn capture(shell: &str) -> Vec<(String, String)> {
    let out = crate::process::hidden_command(shell)
        .args(["-ilc", "env"])
        .output();
    match out {
        Ok(out) if out.status.success() => parse_env_block(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

/// Parse `KEY=VALUE` lines, keeping the last occurrence of each key.
///
/// Windows' `set` also prints pseudo-variables such as `=C:=C:\work` (a leading
/// `=`); those cannot be passed to a child process and are dropped.
fn parse_env_block(raw: &str) -> Vec<(String, String)> {
    let mut merged: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('=') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.is_empty() || key.contains('\0') || key.contains('=') {
            continue;
        }
        if merged.insert(key.to_string(), value.to_string()).is_none() {
            order.push(key.to_string());
        }
    }

    order
        .into_iter()
        .filter_map(|k| merged.remove(&k).map(|v| (k, v)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_block() {
        let env = parse_env_block("PATH=/usr/bin\nHOME=/root\n");
        assert_eq!(env.len(), 2);
        assert!(env.contains(&("PATH".to_string(), "/usr/bin".to_string())));
    }

    #[test]
    fn last_duplicate_wins() {
        let env = parse_env_block("A=1\nB=2\nA=3\n");
        let a: Vec<_> = env.iter().filter(|(k, _)| k == "A").collect();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].1, "3");
    }

    #[test]
    fn drops_windows_pseudo_variables() {
        let env = parse_env_block("=C:=C:\\work\r\nPATH=C:\\Windows\r\n");
        assert_eq!(env, vec![("PATH".to_string(), "C:\\Windows".to_string())]);
    }

    #[test]
    fn ignores_malformed_lines() {
        let env = parse_env_block("NOEQUALS\n=orphan\nOK=yes\n");
        assert_eq!(env, vec![("OK".to_string(), "yes".to_string())]);
    }

    #[test]
    fn live_capture_matches_process_env_shape() {
        let env = login_shell_env(&crate::config::default_shell());
        assert!(!env.is_empty());
        assert!(env.iter().any(|(k, _)| k.eq_ignore_ascii_case("PATH")));
    }
}
