//! Restore points: a copy of the project from before the agent started, to see what a task
//! changed and to put it back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Bigger files, and whatever goes past the total, are left out of the copy.
const MAX_FILE: u64 = 5 * 1024 * 1024;
const MAX_TOTAL: u64 = 200 * 1024 * 1024;
/// How many restore points are kept, over all projects.
const KEEP: usize = 12;

/// The folders made since Fleece opened.
static MADE: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    New,
    Edited,
    Deleted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Relative to the project.
    pub path: String,
    pub kind: Kind,
}

#[derive(Serialize, Deserialize)]
pub struct RestorePoint {
    pub project: PathBuf,
    pub made: f64,
    /// Path in the project → the number of its copy.
    files: BTreeMap<String, usize>,
    /// Files that were there but weren't copied: too big, links, or past the limit.
    pub skipped: BTreeSet<String>,
    #[serde(skip)]
    dir: PathBuf,
}

impl RestorePoint {
    /// Copies the project's files into a new folder under `store`.
    pub fn make(store: &Path, project: &Path) -> std::io::Result<Self> {
        tidy(store);
        let dir = store.join(crate::new_id());
        std::fs::create_dir_all(dir.join("files"))?;
        MADE.lock().unwrap().push(dir.clone());
        let mut point = Self { project: project.to_path_buf(), made: crate::now(), files: BTreeMap::new(), skipped: BTreeSet::new(), dir };
        let mut total = 0;
        for rel in crate::project_files(project) {
            let from = project.join(&rel);
            let size = std::fs::symlink_metadata(&from).ok().filter(|m| m.is_file()).map(|m| m.len());
            let copied = size.is_some_and(|n| n <= MAX_FILE && total + n <= MAX_TOTAL) && std::fs::copy(&from, point.copy_of(point.files.len())).is_ok();
            if copied {
                total += size.unwrap_or(0);
                point.files.insert(rel, point.files.len());
            } else {
                point.skipped.insert(rel);
            }
        }
        crate::store::write_json(&point.dir.join("index.json"), &point)?;
        Ok(point)
    }

    fn copy_of(&self, n: usize) -> PathBuf {
        self.dir.join("files").join(n.to_string())
    }

    /// The file's text from before the task. None when it wasn't there, or isn't text.
    pub fn before(&self, path: &str) -> Option<String> {
        String::from_utf8(std::fs::read(self.copy_of(*self.files.get(path)?)).ok()?).ok()
    }

    /// What is different now.
    pub fn changes(&self) -> Vec<Change> {
        let mut out = Vec::new();
        for (path, n) in &self.files {
            let kind = match std::fs::read(self.project.join(path)) {
                Err(_) => Kind::Deleted,
                Ok(now) if std::fs::read(self.copy_of(*n)).is_ok_and(|b| b != now) => Kind::Edited,
                Ok(_) => continue,
            };
            out.push(Change { path: path.clone(), kind });
        }
        // Past the file limit there is no telling which files are new.
        let now = crate::project_files(&self.project);
        if now.len() < 8000 && self.files.len() + self.skipped.len() < 8000 {
            let new = now.into_iter().filter(|f| !self.files.contains_key(f) && !self.skipped.contains(f));
            out.extend(new.map(|path| Change { path, kind: Kind::New }));
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// Puts one file back the way it was: a new file is removed, the others are copied back.
    pub fn undo(&self, change: &Change) -> std::io::Result<()> {
        let path = self.project.join(&change.path);
        if change.kind == Kind::New {
            return std::fs::remove_file(path);
        }
        let n = self.files.get(&change.path).ok_or_else(|| std::io::Error::other("There is no copy of this file."))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::copy(self.copy_of(*n), path).map(|_| ())
    }
}

/// Deletes the copies made since Fleece opened: a task can only be undone until it closes.
pub fn forget() {
    for dir in MADE.lock().unwrap().drain(..) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Deletes copies left behind by a crash. Newer ones may belong to another open window.
pub fn sweep(store: &Path) {
    for dir in std::fs::read_dir(store).into_iter().flatten().flatten().map(|e| e.path()) {
        let made = std::fs::metadata(dir.join("index.json")).and_then(|m| m.modified()).ok();
        if made.and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 86_400) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Drops the oldest restore points. Only folders this module made are touched.
fn tidy(store: &Path) {
    let Ok(read) = std::fs::read_dir(store) else { return };
    let mut all: Vec<_> = read
        .flatten()
        .map(|e| e.path())
        .filter_map(|p| Some((std::fs::metadata(p.join("index.json")).ok()?.modified().ok()?, p)))
        .collect();
    all.sort();
    let extra = (all.len() + 1).saturating_sub(KEEP);
    for (_, dir) in all.into_iter().take(extra) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_everything_back() {
        let base = std::env::temp_dir().join(format!("fleece-restore-{}", crate::new_id()));
        let project = base.join("p");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::write(project.join("a.txt"), "one").unwrap();
        std::fs::write(project.join("src/b.txt"), "two").unwrap();
        std::fs::write(project.join("same.txt"), "same").unwrap();
        let point = RestorePoint::make(&base.join("store"), &project).unwrap();
        assert!(point.changes().is_empty());

        std::fs::write(project.join("a.txt"), "changed").unwrap();
        std::fs::remove_dir_all(project.join("src")).unwrap();
        std::fs::write(project.join("new.txt"), "new").unwrap();
        let changes = point.changes();
        let kinds: Vec<_> = changes.iter().map(|c| (c.path.replace('\\', "/"), c.kind)).collect();
        assert_eq!(kinds, [("a.txt".into(), Kind::Edited), ("new.txt".into(), Kind::New), ("src/b.txt".into(), Kind::Deleted)]);
        assert_eq!(point.before("a.txt").as_deref(), Some("one"));

        changes.iter().for_each(|c| point.undo(c).unwrap());
        assert!(point.changes().is_empty());
        assert_eq!(std::fs::read_to_string(project.join("src/b.txt")).unwrap(), "two");
        assert!(!project.join("new.txt").exists());
        std::fs::remove_dir_all(base).unwrap();
    }
}
