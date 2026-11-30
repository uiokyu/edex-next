//! Spawning helper.
//!
//! A GUI-subsystem binary (our Tauri shell is `windows_subsystem = "windows"`)
//! has no console, so every `Command::new("netstat")` makes Windows allocate a
//! new *visible* console window for the child. The socket table refresh runs
//! every few seconds, which showed up as a command prompt flashing and the
//! taskbar popping in and out. `CREATE_NO_WINDOW` suppresses it entirely.

use std::ffi::OsStr;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `Command::new` with no console window attached on Windows.
pub fn hidden_command<S: AsRef<OsStr>>(program: S) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawns_without_a_window_and_captures_output() {
        #[cfg(windows)]
        let program = "cmd";
        #[cfg(windows)]
        let args = ["/C", "echo hidden"];

        #[cfg(not(windows))]
        let program = "echo";
        #[cfg(not(windows))]
        let args = ["hidden"];

        let mut command = hidden_command(program);
        command.args(args);
        let output = command.output().expect("child runs");
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("hidden"));
    }
}
