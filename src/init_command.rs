use std::path::Path;

pub fn project_name(name: Option<String>, directory_name: &str) -> String {
    name.unwrap_or_else(|| directory_name.to_string())
}

pub fn directory_name(directory: &Path) -> String {
    directory
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn main_source() -> String {
    "def fib(n: int) -> int:\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n\n\nprint(fib(10))\n"
        .to_string()
}

pub fn pyproject(name: &str) -> String {
    format!(
        "[project]\nname = \"{name}\"\nversion = \"0.1.0\"\nrequires-python = \">=3.12\"\n\n[tool.rune]\npython = \"3.12\"\ncompiler = \"0.3.0\"\n"
    )
}

pub fn tool_rune_section() -> String {
    "[tool.rune]\npython = \"3.12\"\ncompiler = \"0.3.0\"\n".to_string()
}

pub fn merge_tool_rune(existing: &str, _name: &str) -> String {
    if has_tool_rune_table(existing) {
        return existing.to_string();
    }
    let section = tool_rune_section();
    let mut out = existing.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&section);
    out
}

fn has_tool_rune_table(existing: &str) -> bool {
    let Ok(document) = existing.parse::<toml_edit::DocumentMut>() else {
        return false;
    };
    document
        .get("tool")
        .and_then(|tool| tool.get("rune"))
        .is_some()
}

pub fn reject_legacy_rune_toml(directory: &Path) -> Result<(), String> {
    if directory.join("rune.toml").exists() {
        return Err(
            "legacy rune.toml is not supported; use [tool.rune] in pyproject.toml".to_string(),
        );
    }
    Ok(())
}

pub fn run(name: Option<String>) -> Result<(), String> {
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    reject_legacy_rune_toml(&directory).map_err(|e| format!("rune init: {e}"))?;
    let project = project_name(name, &directory_name(&directory));
    let main_path = directory.join("main.py");
    let pyproject_path = directory.join("pyproject.toml");

    if main_path.exists() {
        return Err(format!("rune init: {} already exists", main_path.display()));
    }

    let pyproject_content = if pyproject_path.exists() {
        let existing =
            std::fs::read_to_string(&pyproject_path).map_err(|error| error.to_string())?;
        merge_tool_rune(&existing, &project)
    } else {
        pyproject(&project)
    };

    std::fs::write(&main_path, main_source()).map_err(|error| error.to_string())?;
    println!("created {}", main_path.display());
    std::fs::write(&pyproject_path, pyproject_content).map_err(|error| error.to_string())?;
    println!("created {}", pyproject_path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_project_name_prefers_the_given_name() {
        assert_eq!(project_name(Some("demo".to_string()), "fallback"), "demo");
    }

    #[test]
    fn test_project_name_uses_the_directory_name() {
        assert_eq!(project_name(None, "demo"), "demo");
    }

    #[test]
    fn test_directory_name_uses_the_last_component() {
        assert_eq!(directory_name(Path::new("/tmp/demo")), "demo");
    }

    #[test]
    fn test_directory_name_handles_a_root_path() {
        assert_eq!(directory_name(Path::new("/")), "");
    }

    #[test]
    fn test_main_source_is_the_supported_subset() {
        assert_eq!(
            main_source(),
            "def fib(n: int) -> int:\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n\n\nprint(fib(10))\n"
        );
    }

    #[test]
    fn test_pyproject_declares_the_project_name() {
        let config = pyproject("demo");
        assert!(config.contains("[project]"));
        assert!(config.contains("name = \"demo\""));
        assert!(config.contains("[tool.rune]"));
    }

    #[test]
    fn test_merge_tool_rune_ignores_tool_rune_in_comments() {
        let existing = "[project]\nname = \"demo\"\n# [tool.rune]\n";
        let merged = merge_tool_rune(existing, "demo");
        assert!(merged.lines().any(|line| line.trim() == "[tool.rune]"));
    }

    #[test]
    fn test_merge_tool_rune_keeps_parent_for_subtables() {
        let existing = "[project]\nname = \"demo\"\n\n[tool.rune.scripts]\ntest = \"rune test\"\n";
        assert!(has_tool_rune_table(existing));
        let merged = merge_tool_rune(existing, "demo");
        assert_eq!(merged, existing);
    }

    #[test]
    fn test_merge_tool_rune_does_not_duplicate_dotted_key() {
        let existing = "[project]\nname = \"demo\"\n\n[tool]\nrune.python = \"3.12\"\n";
        let merged = merge_tool_rune(existing, "demo");
        assert_eq!(merged, existing);
        let document = merged.parse::<toml_edit::DocumentMut>().unwrap();
        let rune = document
            .get("tool")
            .and_then(|tool| tool.get("rune"))
            .unwrap();
        assert_eq!(
            rune.get("python").and_then(|value| value.as_str()),
            Some("3.12")
        );
    }

    #[test]
    fn test_merge_tool_rune_ignores_tool_rune_in_multiline_strings() {
        let existing = "[project]\nname = \"demo\"\ndescription = \"\"\"\n[tool.rune]\n\"\"\"\n";
        assert!(!has_tool_rune_table(existing));
        let merged = merge_tool_rune(existing, "demo");
        assert!(has_tool_rune_table(&merged));
    }

    #[test]
    fn test_reject_legacy_rune_toml_detects_legacy_file() {
        let dir = std::env::temp_dir().join(format!("rune-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rune.toml"), "").unwrap();
        let err = reject_legacy_rune_toml(&dir).unwrap_err();
        assert!(err.contains("[tool.rune]"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_reject_legacy_rune_toml_allows_missing_file() {
        let dir = std::env::temp_dir().join(format!("rune-nolegacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(reject_legacy_rune_toml(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
