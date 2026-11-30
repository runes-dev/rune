use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, PartialEq, Eq)]
struct Fingerprint {
    modified: Option<SystemTime>,
    length: u64,
}

fn fingerprint(path: &Path) -> Result<Fingerprint, String> {
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    Ok(Fingerprint {
        modified: metadata.modified().ok(),
        length: metadata.len(),
    })
}

pub struct Watcher {
    path: PathBuf,
    current: Fingerprint,
}

impl Watcher {
    pub fn new(path: PathBuf) -> Result<Self, String> {
        let current = fingerprint(&path)?;
        Ok(Self { path, current })
    }

    pub fn changed(&mut self) -> Result<bool, String> {
        let next = fingerprint(&self.path)?;
        if next == self.current {
            return Ok(false);
        }
        self.current = next;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn source(label: &str, content: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("rune-watch-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("main.py");
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn test_watcher_ignores_an_unchanged_file() {
        let path = source("unchanged", "a");
        let mut watcher = Watcher::new(path).unwrap();
        assert!(!watcher.changed().unwrap());
    }

    #[test]
    fn test_watcher_detects_one_change() {
        let path = source("one-change", "a");
        let mut watcher = Watcher::new(path.clone()).unwrap();
        std::fs::write(&path, "bb").unwrap();
        assert!(watcher.changed().unwrap());
        assert!(!watcher.changed().unwrap());
    }

    #[test]
    fn test_watcher_detects_each_change() {
        let path = source("each-change", "a");
        let mut watcher = Watcher::new(path.clone()).unwrap();
        std::fs::write(&path, "bb").unwrap();
        assert!(watcher.changed().unwrap());
        std::fs::write(&path, "ccc").unwrap();
        assert!(watcher.changed().unwrap());
    }

    #[test]
    fn test_watcher_rejects_a_missing_file() {
        let path = std::env::temp_dir().join(format!("rune-watch-missing-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert!(Watcher::new(path).is_err());
    }

    #[test]
    fn test_watcher_reports_a_deleted_file() {
        let path = source("deleted", "a");
        let mut watcher = Watcher::new(path.clone()).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(watcher.changed().is_err());
    }
}
