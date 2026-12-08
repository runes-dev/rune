use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub files_read: Vec<String>,
    pub files_write: Vec<String>,
    pub net: Vec<String>,
    pub process: Vec<String>,
    pub env: Vec<String>,
    pub imports: Vec<String>,
}

pub fn parse_capabilities(text: &str) -> Result<Capabilities, String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let Some(cap) = doc
        .get("tool")
        .and_then(|t| t.get("rune"))
        .and_then(|r| r.get("capabilities"))
        .and_then(|c| c.as_table())
    else {
        return Ok(Capabilities::default());
    };
    Ok(Capabilities {
        files_read: string_array(cap, "files.read"),
        files_write: string_array(cap, "files.write"),
        net: string_array(cap, "net"),
        process: string_array(cap, "process"),
        env: string_array(cap, "env"),
        imports: string_array(cap, "imports"),
    })
}

pub fn dev_import_packages(text: &str) -> Result<Vec<String>, String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let Some(packages) = doc
        .get("tool")
        .and_then(|t| t.get("rune"))
        .and_then(|r| r.get("imports"))
        .and_then(|i| i.get("packages"))
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    if let Some(arr) = packages.as_array_of_tables() {
        for pkg in arr.iter() {
            if pkg.get("dev").and_then(|d| d.as_bool()).unwrap_or(false) {
                if let Some(name) = pkg.get("name").and_then(|n| n.as_str()) {
                    out.push(name.to_string());
                }
            }
        }
    } else if let Some(arr) = packages.as_array() {
        for item in arr.iter() {
            let Some(tbl) = item.as_inline_table() else {
                continue;
            };
            if tbl.get("dev").and_then(|d| d.as_bool()).unwrap_or(false) {
                if let Some(name) = tbl.get("name").and_then(|n| n.as_str()) {
                    out.push(name.to_string());
                }
            }
        }
    } else if let Some(tbl) = packages.as_table() {
        for (name, item) in tbl.iter() {
            if item_dev(item) {
                out.push(name.to_string());
            }
        }
    }
    Ok(out)
}

fn item_dev(item: &toml_edit::Item) -> bool {
    match item {
        toml_edit::Item::Value(toml_edit::Value::InlineTable(tbl)) => {
            tbl.get("dev").and_then(|d| d.as_bool()).unwrap_or(false)
        }
        toml_edit::Item::Table(tbl) => tbl.get("dev").and_then(|d| d.as_bool()).unwrap_or(false),
        _ => false,
    }
}

pub fn load_capabilities(path: &Path) -> Result<Capabilities, String> {
    if !path.exists() {
        return Ok(Capabilities::default());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_capabilities(&text)
}

pub fn capabilities_present(text: &str) -> Result<bool, String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    Ok(doc
        .get("tool")
        .and_then(|t| t.get("rune"))
        .and_then(|r| r.get("capabilities"))
        .is_some())
}

pub fn ensure_dev_fetch_net_allowed(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    if !capabilities_present(&text)? {
        return Ok(());
    }
    let cap = parse_capabilities(&text)?;
    if cap.net.is_empty() {
        return Err(
            "fetching dev packages requires [tool.rune.capabilities].net at sync time".to_string(),
        );
    }
    Ok(())
}

pub fn parse_scripts(text: &str) -> Result<BTreeMap<String, String>, String> {
    let doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let Some(scripts) = doc
        .get("tool")
        .and_then(|t| t.get("rune"))
        .and_then(|r| r.get("scripts"))
        .and_then(|s| s.as_table_like())
    else {
        return Ok(BTreeMap::new());
    };
    let mut out = BTreeMap::new();
    for (name, item) in scripts.iter() {
        if let Some(command) = item.as_str() {
            out.insert(name.to_string(), command.to_string());
        }
    }
    Ok(out)
}

pub fn load_scripts(path: &Path) -> Result<BTreeMap<String, String>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_scripts(&text)
}

pub fn reject_legacy_manifest(directory: &Path) -> Result<(), String> {
    if directory.join("rune.toml").exists() {
        return Err(
            "legacy rune.toml is not supported; use [tool.rune] in pyproject.toml".to_string(),
        );
    }
    Ok(())
}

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

fn string_array(table: &toml_edit::Table, key: &str) -> Vec<String> {
    let item = if let Some((head, tail)) = key.split_once('.') {
        table
            .get(head)
            .and_then(|v| v.as_table())
            .and_then(|t| t.get(tail))
    } else {
        table.get(key)
    };
    item.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_capabilities_reads_arrays() {
        let text = r#"
[tool.rune.capabilities]
files.read = ["src", "public"]
files.write = ["dist"]
net = ["api.example.com"]
process = []
env = ["PATH", "HOME"]
imports = ["rune", "math"]
"#;
        let cap = parse_capabilities(text).unwrap();
        assert_eq!(cap.files_read, vec!["src", "public"]);
        assert_eq!(cap.files_write, vec!["dist"]);
        assert_eq!(cap.net, vec!["api.example.com"]);
        assert!(cap.process.is_empty());
        assert_eq!(cap.env, vec!["PATH", "HOME"]);
        assert_eq!(cap.imports, vec!["rune", "math"]);
    }

    #[test]
    fn test_parse_capabilities_defaults_when_missing() {
        let cap = parse_capabilities("[project]\nname='x'\n").unwrap();
        assert_eq!(cap, Capabilities::default());
    }

    #[test]
    fn test_dev_import_packages_filters_dev_true() {
        let text = r#"
[tool.rune.imports]
[[tool.rune.imports.packages]]
name = "vite"
dev = true

[[tool.rune.imports.packages]]
name = "react"
dev = false

[[tool.rune.imports.packages]]
name = "solid-js"
"#;
        let dev = dev_import_packages(text).unwrap();
        assert_eq!(dev, vec!["vite"]);
    }

    #[test]
    fn test_capabilities_present_detects_section() {
        assert!(capabilities_present("[tool.rune.capabilities]\nnet = []\n").unwrap());
        assert!(!capabilities_present("[project]\nname = \"x\"\n").unwrap());
    }

    #[test]
    fn test_ensure_dev_fetch_net_allowed_rejects_empty_net() {
        let dir = std::env::temp_dir().join(format!("rune-net-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("pyproject.toml"),
            "[tool.rune.capabilities]\nnet = []\n",
        )
        .unwrap();
        let err = ensure_dev_fetch_net_allowed(&dir.join("pyproject.toml")).unwrap_err();
        assert!(err.contains("[tool.rune.capabilities].net"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_ensure_dev_fetch_net_allowed_allows_missing_file() {
        let path = std::env::temp_dir().join("rune-missing-pyproject.toml");
        let _ = std::fs::remove_file(&path);
        assert!(ensure_dev_fetch_net_allowed(&path).is_ok());
    }

    #[test]
    fn test_ensure_dev_fetch_net_allowed_allows_without_capabilities() {
        let dir = std::env::temp_dir().join(format!("rune-nocap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pyproject.toml"), "[project]\nname = \"x\"\n").unwrap();
        assert!(ensure_dev_fetch_net_allowed(&dir.join("pyproject.toml")).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_dev_import_packages_accepts_inline_tables() {
        let text = r#"
[tool.rune.imports]
packages = [{name = "vite", dev = true}, {name = "react", dev = false}]
"#;
        let dev = dev_import_packages(text).unwrap();
        assert_eq!(dev, vec!["vite"]);
    }

    #[test]
    fn test_dev_import_packages_reads_keyed_tables() {
        let text = r#"
[tool.rune.imports.packages]
react = { version = "19.0.0", integrity = "sha512-a" }
typescript = { version = "5.7.0", integrity = "sha512-b", dev = true }
"#;
        let dev = dev_import_packages(text).unwrap();
        assert_eq!(dev, vec!["typescript"]);
    }

    #[test]
    fn test_parse_scripts_reads_the_table() {
        let text = r#"
[tool.rune.scripts]
dev = "rune serve app.py --watch"
start = "rune serve app.py"
"#;
        let scripts = parse_scripts(text).unwrap();
        assert_eq!(scripts.get("dev").unwrap(), "rune serve app.py --watch");
        assert_eq!(scripts.get("start").unwrap(), "rune serve app.py");
    }

    #[test]
    fn test_parse_scripts_defaults_when_missing() {
        let scripts = parse_scripts("[project]\nname = \"demo\"\n").unwrap();
        assert!(scripts.is_empty());
    }

    #[test]
    fn test_parse_scripts_reads_the_inline_table() {
        let text = r#"
[tool.rune]
scripts = { hello = "echo hello" }
"#;
        let scripts = parse_scripts(text).unwrap();
        assert_eq!(scripts.get("hello").unwrap(), "echo hello");
    }

    #[test]
    fn test_parse_scripts_ignores_non_string_entries() {
        let text = r#"
[tool.rune.scripts]
hello = "echo hello"
broken = 7
"#;
        let scripts = parse_scripts(text).unwrap();
        assert_eq!(scripts.len(), 1);
    }

    #[test]
    fn test_load_scripts_returns_empty_for_a_missing_file() {
        let path = std::env::temp_dir().join("rune-missing-scripts.toml");
        let _ = std::fs::remove_file(&path);
        assert!(load_scripts(&path).unwrap().is_empty());
    }

    #[test]
    fn test_reject_legacy_manifest_detects_the_file() {
        let directory =
            std::env::temp_dir().join(format!("rune-legacy-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("rune.toml"), "").unwrap();
        let error = reject_legacy_manifest(&directory).unwrap_err();
        assert!(error.contains("[tool.rune]"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_reject_legacy_manifest_allows_a_modern_project() {
        let directory =
            std::env::temp_dir().join(format!("rune-modern-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("pyproject.toml"), "[project]\n").unwrap();
        assert!(reject_legacy_manifest(&directory).is_ok());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_find_project_manifest_walks_up_from_a_subdirectory() {
        let directory = std::env::temp_dir().join(format!("rune-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let nested = directory.join("src").join("app");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(directory.join("pyproject.toml"), "[project]\n").unwrap();
        let found = find_project_manifest(&nested).unwrap();
        assert_eq!(found, directory.join("pyproject.toml"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_find_project_manifest_returns_none_without_a_manifest() {
        let directory =
            std::env::temp_dir().join(format!("rune-no-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        assert!(find_project_manifest(&directory).is_none());
        let _ = std::fs::remove_dir_all(&directory);
    }
}
