use std::path::{Path, PathBuf};

pub fn find_project_manifest(start: &Path) -> Option<PathBuf> {
    let mut directory = start.to_path_buf();
    loop {
        let candidate = directory.join("pyproject.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !directory.pop() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_finds_the_project_manifest() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/find-project-manifest-test");
        let nested = base.join("a/b");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(base.join("pyproject.toml"), "").unwrap();
        assert_eq!(
            find_project_manifest(&nested),
            Some(base.join("pyproject.toml"))
        );
        assert!(find_project_manifest(&base).is_some());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
