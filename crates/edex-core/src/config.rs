//! Persistent settings, shaped after the old Electron `settings.json` so that
//! existing user files keep working after the rewrite.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{error::Result, paths};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Theme id, i.e. the file stem inside `assets/themes`.
    pub theme: String,
    /// Absolute path to the shell binary to spawn.
    pub shell: String,
    /// Keyboard layout id, i.e. the file stem inside `assets/kb_layouts`.
    pub keyboard: String,
    /// Working directory handed to new terminals.
    pub cwd: String,
    pub term_font_size: u16,
    pub audio: bool,
    pub force_fullscreen: bool,
    pub kiosk: bool,
    /// How often the sampler publishes a snapshot.
    pub sample_interval_ms: u64,
    /// How many processes the snapshot carries.
    pub top_processes: usize,
    pub boot_intro: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "tron".to_string(),
            shell: default_shell(),
            keyboard: "en-US".to_string(),
            cwd: default_cwd(),
            term_font_size: 15,
            audio: true,
            force_fullscreen: true,
            kiosk: false,
            sample_interval_ms: 1000,
            top_processes: 12,
            boot_intro: true,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    /// Missing or unreadable file falls back to defaults instead of failing the
    /// boot: a shell app that refuses to start because of a bad config is worse
    /// than one that starts clean. A missing file is also written back, so the
    /// first run leaves something to edit.
    pub fn load_or_default(path: &Path) -> Self {
        match Self::load(path) {
            Ok(settings) => settings,
            Err(err) => {
                if !path.exists() {
                    let defaults = Self::default();
                    if let Err(save_err) = defaults.save(path) {
                        tracing::debug!(?save_err, "could not persist default settings");
                    }
                    return defaults;
                }
                tracing::warn!(?err, path = %path.display(), "using default settings");
                Self::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn data_dir() -> PathBuf {
        paths::data_dir()
    }
}

/// Windows ships PowerShell everywhere; on Unix honour `$SHELL`.
pub fn default_shell() -> String {
    if cfg!(windows) {
        "powershell.exe".to_string()
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string())
    }
}

pub fn default_cwd() -> String {
    dirs::home_dir()
        .or_else(|| std::env::current_dir().ok())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| ".".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_usable() {
        let s = Settings::default();
        assert!(!s.shell.is_empty());
        assert!(!s.cwd.is_empty());
        assert!(s.term_font_size > 0);
        assert!(s.sample_interval_ms >= 100);
    }

    #[test]
    fn round_trips_through_disk() {
        let dir = crate::paths::scratch_dir("cfg-roundtrip");
        let path = dir.join("settings.json");

        let mut s = Settings::default();
        s.theme = "interstellar".into();
        s.kiosk = true;
        s.save(&path).unwrap();

        let back = Settings::load(&path).unwrap();
        assert_eq!(back.theme, "interstellar");
        assert!(back.kiosk);

        // Unknown keys from a future/older version must not break parsing.
        std::fs::write(&path, r#"{"theme":"nord","somethingNew":true}"#).unwrap();
        let lenient = Settings::load(&path).unwrap();
        assert_eq!(lenient.theme, "nord");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults() {
        let dir = crate::paths::scratch_dir("cfg-corrupt");
        let path = dir.join("settings.json");
        std::fs::write(&path, "{ not json").unwrap();

        let s = Settings::load_or_default(&path);
        assert_eq!(s.theme, Settings::default().theme);
        std::fs::remove_dir_all(&dir).ok();
    }
}
