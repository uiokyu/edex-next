//! Per-OS locations for mutable state. Mirrors the old Electron app's
//! `app.getPath("userData")` idea without pulling in a runtime.

use std::path::PathBuf;

/// Root of everything the app writes. macOS keeps config under
/// `~/Library/Application Support`, Windows under `%APPDATA%`.
pub fn data_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("edex")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

/// Where settings may live, in priority order: the per-user profile first, then
/// a portable file next to the binary. A read-only profile (locked-down account,
/// roaming policy, USB stick) must not make the app forget everything.
pub fn settings_candidates() -> Vec<PathBuf> {
    let mut candidates = vec![settings_path()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("settings.json"));
        }
    }
    candidates
}

pub fn window_state_path() -> PathBuf {
    data_dir().join("window-state.json")
}

pub fn geoip_cache_dir() -> PathBuf {
    data_dir().join("geoip")
}

/// Scratch space for tests and one-off diagnostics.
///
/// Deliberately *not* under `%TEMP%`: some CI/sandbox setups hand child
/// processes a temp directory they cannot create directories in, which turns a
/// settings round-trip test into a permission-denied mystery. The build target
/// directory is always writable and always disposable.
pub fn scratch_dir(tag: &str) -> PathBuf {
    let base = std::env::var_os("EDEX_SCRATCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/scratch")
        });
    let dir = base.join(format!("{tag}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}
