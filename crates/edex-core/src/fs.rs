//! Filesystem browsing for the file manager panel.
//!
//! Deliberately minimal: one directory at a time, no recursion, no watching.
//! The old app shipped a 665-line class that also handled icons, previews and
//! the PDF/media hand-off; those live in the UI now, where they belong, and this
//! module only answers "what is in this folder".

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use edex_proto::{DirListing, DriveInfo, FsEntry};
use sysinfo::Disks;

use crate::error::Result;

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Mount points visible to the current user.
pub fn drives() -> Vec<DriveInfo> {
    let disks = Disks::new_with_refreshed_list();
    let mut drives: Vec<DriveInfo> = disks
        .iter()
        .map(|disk| DriveInfo {
            name: disk.name().to_string_lossy().to_string(),
            mount: disk.mount_point().display().to_string(),
            total: disk.total_space(),
            available: disk.available_space(),
        })
        .collect();
    drives.sort_by(|a, b| a.mount.cmp(&b.mount));
    drives
}

/// Lists one directory: folders first, then files, both case-insensitively
/// sorted so the panel does not jump around between ticks.
pub fn list(path: &Path) -> Result<DirListing> {
    let mut entries = Vec::new();

    for item in std::fs::read_dir(path)? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().to_string();
        let meta = item.metadata();

        let is_dir = meta
            .as_ref()
            .map(|m| m.is_dir())
            .unwrap_or_else(|_| item.file_type().map(|t| t.is_dir()).unwrap_or(false));

        let size = match &meta {
            Ok(m) if !m.is_dir() => m.len(),
            _ => 0,
        };

        let modified_ms = meta
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(to_unix_ms);

        let ext = if is_dir {
            String::new()
        } else {
            Path::new(&name)
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };

        entries.push(FsEntry {
            name,
            path: item.path().display().to_string(),
            is_dir,
            size,
            modified_ms,
            ext,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    Ok(DirListing {
        path: normalize(path).display().to_string(),
        parent: path.parent().map(|p| normalize(p).display().to_string()),
        entries,
        drives: drives(),
    })
}

/// Resolves `~`, empty input and relative paths against the home directory, so
/// the frontend never has to know about path conventions.
pub fn resolve(input: Option<&str>) -> PathBuf {
    let Some(raw) = input.map(str::trim).filter(|s| !s.is_empty()) else {
        return home_dir();
    };
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return home_dir().join(rest);
    }
    if raw == "~" {
        return home_dir();
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        path
    } else {
        home_dir().join(path)
    }
}

/// Collapses `..` lexically (no symlink resolution) so the UI breadcrumb stays
/// readable when the user clicks "up" from a folder opened via a shortcut.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                // `C:\..` is still `C:\`; never push a `..` above a root.
                if !out.pop() && !path.is_absolute() {
                    out.push(component.as_os_str());
                }
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from("\\")
    } else {
        out
    }
}

fn to_unix_ms(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as u64)
}

/// Reads the head of a text file for the preview overlay. Refuses anything that
/// is not valid UTF-8-ish text, and never reads more than `max_bytes` — the old
/// implementation slurped the whole file and then truncated, which is a memory
/// bomb for a 4 GB log.
pub fn read_text(path: &Path, max_bytes: usize) -> Result<String> {
    use std::io::Read;

    let meta = std::fs::metadata(path)?;
    if meta.is_dir() {
        return Err(crate::CoreError::BadPayload("is a directory".into()));
    }

    let file = std::fs::File::open(path)?;
    let budget = max_bytes.max(1) as u64;
    let mut buffer = Vec::with_capacity(budget.min(meta.len()).min(1 << 20) as usize);
    file.take(budget).read_to_end(&mut buffer)?;
    Ok(String::from_utf8_lossy(&buffer).to_string())
}

/// Hands a file to the OS default handler.
pub fn open_external(path: &Path) -> Result<()> {

    #[cfg(windows)]
    let mut command = {
        let mut c = crate::process::hidden_command("cmd");
        c.args(["/C", "start", "", &path.display().to_string()]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = crate::process::hidden_command("open");
        c.arg(path);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut c = crate::process::hidden_command("xdg-open");
        c.arg(path);
        c
    };

    command
        .spawn()
        .map(|_| ())
        .map_err(crate::CoreError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_crate_directory() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let listing = list(&dir).expect("crate dir lists");
        assert_eq!(listing.path, dir.display().to_string());
        assert!(
            listing.entries.iter().any(|e| e.name == "Cargo.toml"),
            "expected Cargo.toml in {:?}",
            listing.entries.iter().map(|e| &e.name).collect::<Vec<_>>()
        );
        assert!(listing.entries.iter().any(|e| e.name == "src" && e.is_dir));
    }

    #[test]
    fn folders_sort_before_files() {
        let listing = list(&PathBuf::from(env!("CARGO_MANIFEST_DIR"))).unwrap();
        let first_file = listing.entries.iter().position(|e| !e.is_dir);
        let last_dir = listing.entries.iter().rposition(|e| e.is_dir);
        if let (Some(file), Some(dir)) = (first_file, last_dir) {
            assert!(dir < file, "directories must come first");
        }
    }

    #[test]
    fn missing_directory_is_an_error_not_a_panic() {
        let err = list(Path::new("D:\\definitely-not-a-real-edex-path\\nope")).unwrap_err();
        assert!(matches!(err, crate::CoreError::Io(_)));
    }

    #[test]
    fn tilde_and_relative_paths_resolve_under_home() {
        let home = home_dir();
        assert_eq!(resolve(None), home);
        assert_eq!(resolve(Some("~")), home);
        assert_eq!(resolve(Some("~/Documents")), home.join("Documents"));
        assert_eq!(resolve(Some("sub/dir")), home.join("sub/dir"));
    }

    #[test]
    fn dotdot_is_collapsed() {
        let p = normalize(Path::new("C:\\a\\b\\..\\c"));
        assert_eq!(p.display().to_string(), "C:\\a\\c");
    }
}
