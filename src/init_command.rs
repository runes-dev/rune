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
        "[project]\nname = \"{name}\"\nversion = \"0.1.0\"\nrequires-python = \">=3.12\"\n\n[tool.rune]\npython = \"3.12\"\ncompiler = \"0.2.0\"\n"
    )
}

pub fn tool_rune_section() -> String {
    "[tool.rune]\npython = \"3.12\"\ncompiler = \"0.2.0\"\n".to_string()
}

pub fn merge_tool_rune(existing: &str, _name: &str) -> String {
    let section = tool_rune_section();
    if let Some(start) = existing.find("[tool.rune]") {
        let tail = &existing[start + "[tool.rune]".len()..];
        let end = tail
            .find("\n[")
            .map(|i| start + "[tool.rune]".len() + i + 1);
        match end {
            Some(end_idx) => {
                let mut out = String::new();
                out.push_str(&existing[..start]);
                out.push_str(&section);
                if !section.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&existing[end_idx..]);
                out
            }
            None => {
                let mut out = String::new();
                out.push_str(&existing[..start]);
                out.push_str(&section);
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out
            }
        }
    } else {
        let mut out = existing.to_string();
        if !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&section);
        out
    }
}

pub fn run(name: Option<String>) -> Result<(), String> {
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    let legacy = directory.join("rune.toml");
    if legacy.exists() {
        return Err(
            "rune init: legacy rune.toml is not supported; use [tool.rune] in pyproject.toml"
                .to_string(),
        );
    }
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
}
