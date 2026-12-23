//! Fleece without a window: the Ollama client, saved chats and settings, how suggested code
//! changes are found and placed, what Run does for a file, and the live preview server.
//!
//! Everything here is plain Rust and works the same on Linux, Windows and Mac.

pub mod agent;
pub mod assistant;
pub mod edits;
pub mod files;
pub mod folder;
pub mod hub;
pub mod machine;
pub mod ollama;
pub mod preview;
pub mod restore;
pub mod runner;
pub mod store;
pub mod updater;

pub use ollama::{Client, ModelInfo, OllamaError};
pub use store::{Chat, ChatStore, ChatSummary, Config, Message, Paths, ProjectSettings};

/// Shortens a path under the home folder to `~/…` for display.
pub fn short(path: &str) -> String {
    if let Some(home) = dirs::home_dir() {
        let home = home.to_string_lossy();
        if !home.is_empty() && path.starts_with(home.as_ref()) {
            return format!("~{}", &path[home.len()..]);
        }
    }
    path.to_string()
}

/// Folders and files that the file tree and Go to file leave out.
pub const HIDDEN: &[&str] = &[
    ".git", "__pycache__", ".venv", ".mypy_cache", ".pytest_cache", ".idea", ".DS_Store", ".ruff_cache", ".cache",
];

/// Every file in a project, relative to it, for Go to file. Stops at 8000.
pub fn project_files(root: &std::path::Path) -> Vec<String> {
    fn walk(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
        let Ok(read) = std::fs::read_dir(dir) else { return };
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if HIDDEN.contains(&name.as_str()) {
                continue;
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() => {
                    if name != "node_modules" && name != "target" {
                        dirs.push(entry.path());
                    }
                }
                Ok(_) => files.push(entry.path()),
                Err(_) => {}
            }
        }
        files.sort();
        dirs.sort();
        for f in files {
            if out.len() >= 8000 {
                return;
            }
            if let Ok(rel) = f.strip_prefix(root) {
                out.push(rel.to_string_lossy().to_string());
            }
        }
        for d in dirs {
            if out.len() >= 8000 {
                return;
            }
            walk(root, &d, out);
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

/// Go to file matching: every typed letter must appear in order. Names that contain the
/// query come first, then shorter paths. At most 60.
pub fn fuzzy(files: &[String], query: &str) -> Vec<String> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    let qs: String = q.iter().collect();
    let mut out: Vec<(u8, usize, &String)> = Vec::new();
    for f in files {
        let low = f.to_lowercase();
        let mut chars = low.chars();
        if q.iter().all(|c| chars.any(|x| x == *c)) {
            let name = std::path::Path::new(&low).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            out.push((if name.contains(&qs) { 0 } else { 1 }, f.len(), f));
        }
    }
    out.sort();
    out.into_iter().take(60).map(|(_, _, f)| f.clone()).collect()
}

/// A random 32-character hex id, like Python's uuid4().hex.
pub fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..2u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Sizes the way the model list shows them: "512 KB", "4.7 GB".
pub fn human(size: u64) -> String {
    let mut s = size as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if s < 1000.0 || unit == "GB" {
            return if unit == "B" || unit == "KB" { format!("{s:.0} {unit}") } else { format!("{s:.1} {unit}") };
        }
        s /= 1000.0;
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_order() {
        let files = vec!["src/main.rs".to_string(), "static/style.css".into(), "README.md".into()];
        assert_eq!(fuzzy(&files, "main")[0], "src/main.rs");
        assert_eq!(fuzzy(&files, "sty").len(), 1);
        assert_eq!(fuzzy(&files, "").len(), 3);
    }

    #[test]
    fn sizes() {
        assert_eq!(human(500), "500 B");
        assert_eq!(human(5_000_000_000), "5.0 GB");
        assert_eq!(new_id().len(), 32);
    }
}
