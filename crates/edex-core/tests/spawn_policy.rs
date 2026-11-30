//! Guard rail for the bug that made a command prompt flash every few seconds.
//!
//! A GUI-subsystem binary gives every console child a *visible* console window
//! unless `CREATE_NO_WINDOW` is passed. Spawning is therefore centralised in
//! `edex_core::process::hidden_command`, and this test fails the build if any
//! other file starts a process directly.

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // Skip build output and dependency caches.
            if matches!(name, "target" | "node_modules" | "gen" | ".git") {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn only_the_process_module_spawns_children() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf();

    let mut files = Vec::new();
    for folder in ["crates", "apps"] {
        rust_files(&root.join(folder), &mut files);
    }
    assert!(!files.is_empty(), "no Rust sources found under {}", root.display());

    // Built at runtime so this file does not match its own scan.
    let needle = concat!("Command", "::", "new(");

    let offenders: Vec<String> = files
        .iter()
        .filter(|path| path.file_name().and_then(|n| n.to_str()) != Some("process.rs"))
        .filter(|path| {
            std::fs::read_to_string(path)
                .map(|text| text.contains(needle))
                .unwrap_or(false)
        })
        .map(|path| {
            path.strip_prefix(&root)
                .unwrap_or(path)
                .display()
                .to_string()
        })
        .collect();

    assert!(
        offenders.is_empty(),
        "spawn through edex_core::process::hidden_command (CREATE_NO_WINDOW), not Command::new: {offenders:#?}"
    );
}
