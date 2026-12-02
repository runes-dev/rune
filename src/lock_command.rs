use std::path::Path;
use std::process::Command as ProcessCommand;

const HASH_SCRIPT: &str = r#"import hashlib, sys
with open(sys.argv[1], "rb") as handle:
    print(hashlib.sha256(handle.read()).hexdigest())
"#;

#[derive(Clone, Debug, PartialEq)]
pub struct LockEntry {
    pub name: String,
    pub version: String,
    pub hash: String,
    pub kind: String,
}

pub fn lock_text(
    compiler: &str,
    pyproject_sha256: &str,
    uv_lock_sha256: Option<&str>,
    entries: &[LockEntry],
) -> String {
    let mut text = format!(
        "version = 1\ncompiler = \"{compiler}\"\nsource = \"pyproject.toml\"\nsha256 = \"{pyproject_sha256}\"\n"
    );
    if let Some(hash) = uv_lock_sha256 {
        text.push_str(&format!("uv_lock_sha256 = \"{hash}\"\n"));
    }
    for entry in entries {
        text.push_str("\n[[package]]\n");
        text.push_str(&format!("name = \"{}\"\n", entry.name));
        text.push_str(&format!("version = \"{}\"\n", entry.version));
        text.push_str(&format!("hash = \"{}\"\n", entry.hash));
        text.push_str(&format!("kind = \"{}\"\n", entry.kind));
    }
    text
}

pub fn lock_hash(text: &str) -> Option<String> {
    field(text, "sha256")
}

pub fn uv_lock_hash(text: &str) -> Option<String> {
    field(text, "uv_lock_sha256")
}

fn field(text: &str, name: &str) -> Option<String> {
    let prefix = format!("{name} = ");
    text.lines().find_map(|line| {
        let value = line.strip_prefix(&prefix)?;
        let value = value.trim();
        let value = value.strip_prefix('"').unwrap_or(value);
        let value = value.strip_suffix('"').unwrap_or(value);
        Some(value.to_string())
    })
}

pub fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

pub fn hash_file(path: &Path) -> Result<String, String> {
    let interpreter = crate::test_command::interpreter(std::env::var("RUNE_PYTHON").ok());
    let arguments = vec![
        "-c".to_string(),
        HASH_SCRIPT.to_string(),
        path.to_string_lossy().into_owned(),
    ];
    let output = ProcessCommand::new(interpreter)
        .args(arguments)
        .output()
        .map_err(|error| error.to_string())?;
    let hash = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() && valid_hash(&hash) {
        Ok(hash)
    } else {
        Err(format!("rune lock: cannot hash {}", path.display()))
    }
}

fn package_hash(pkg: &toml_edit::Table) -> String {
    if let Some(hash) = pkg
        .get("sdist")
        .and_then(|s| s.get("hash"))
        .and_then(|h| h.as_str())
    {
        return hash.to_string();
    }
    if let Some(wheels) = pkg.get("wheels").and_then(|w| w.as_array_of_tables()) {
        for wheel in wheels.iter() {
            if let Some(hash) = wheel.get("hash").and_then(|h| h.as_str()) {
                return hash.to_string();
            }
        }
    }
    String::new()
}

fn dependency_names(table: &toml_edit::Item, key: &str) -> Vec<String> {
    table
        .get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|s| {
                    s.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_' && c != '.')
                        .next()
                        .unwrap_or(s)
                        .to_ascii_lowercase()
                })
                .collect()
        })
        .unwrap_or_default()
}

fn group_kind(name: &str) -> &str {
    if name.eq_ignore_ascii_case("build") {
        "build"
    } else {
        "dev"
    }
}

pub fn entries_from_uv_lock(uv_lock_text: &str, pyproject_text: &str) -> Vec<LockEntry> {
    let uv_doc: toml_edit::DocumentMut = match uv_lock_text.parse() {
        Ok(d) => d,
        Err(_) => return Vec::new(),
    };
    let py_doc: toml_edit::DocumentMut = match pyproject_text.parse() {
        Ok(d) => d,
        Err(_) => toml_edit::DocumentMut::new(),
    };

    let mut runtime: Vec<String> = Vec::new();
    let mut dev: Vec<String> = Vec::new();
    let mut build: Vec<String> = Vec::new();

    if let Some(project) = py_doc.get("project") {
        runtime.extend(dependency_names(project, "dependencies"));
    }
    if let Some(groups) = py_doc.get("dependency-groups").and_then(|g| g.as_table()) {
        for (name, item) in groups.iter() {
            let names: Vec<String> = item
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str())
                        .map(|s| {
                            s.split(|c: char| {
                                !c.is_alphanumeric() && c != '-' && c != '_' && c != '.'
                            })
                            .next()
                            .unwrap_or(s)
                            .to_ascii_lowercase()
                        })
                        .collect()
                })
                .unwrap_or_default();
            if group_kind(name) == "build" {
                build.extend(names);
            } else {
                dev.extend(names);
            }
        }
    }

    let mut entries = Vec::new();
    if let Some(packages) = uv_doc.get("package").and_then(|p| p.as_array_of_tables()) {
        for pkg in packages.iter() {
            let name = pkg
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string();
            let version = pkg
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let hash = package_hash(pkg);
            let lower = name.to_ascii_lowercase();
            let kind = if runtime.iter().any(|n| n == &lower) {
                "runtime"
            } else if build.iter().any(|n| n == &lower) {
                "build"
            } else if dev.iter().any(|n| n == &lower) {
                "dev"
            } else {
                "runtime"
            };
            entries.push(LockEntry {
                name,
                version,
                hash,
                kind: kind.to_string(),
            });
        }
    }
    entries
}

pub fn verify() -> Result<(), String> {
    let text =
        std::fs::read_to_string("rune.lock").map_err(|error| format!("rune.lock: {error}"))?;
    let expected = lock_hash(&text).ok_or("rune.lock: missing sha256")?;
    if !valid_hash(&expected) {
        return Err("rune.lock: invalid sha256".to_string());
    }
    let actual = hash_file(Path::new("pyproject.toml"))?;
    if actual != expected {
        return Err("rune.lock: pyproject.toml changed, run rune lock".to_string());
    }
    if let Some(expected_uv) = uv_lock_hash(&text) {
        if !valid_hash(&expected_uv) {
            return Err("rune.lock: invalid uv_lock_sha256".to_string());
        }
        let actual_uv = hash_file(Path::new("uv.lock"))?;
        if actual_uv != expected_uv {
            return Err("rune.lock: uv.lock changed, run rune lock".to_string());
        }
    }
    Ok(())
}

pub fn verify_if_present() -> Result<(), String> {
    if Path::new("rune.lock").exists() {
        verify()?;
    }
    Ok(())
}

pub fn run(check: bool) -> Result<(), String> {
    if check {
        verify()?;
        println!("rune.lock: ok");
        return Ok(());
    }
    crate::package_command::run("lock", &[])?;
    let pyproject_hash = hash_file(Path::new("pyproject.toml"))?;
    let uv_hash = if Path::new("uv.lock").exists() {
        Some(hash_file(Path::new("uv.lock"))?)
    } else {
        None
    };
    let pyproject_text =
        std::fs::read_to_string("pyproject.toml").map_err(|error| error.to_string())?;
    let uv_text = std::fs::read_to_string("uv.lock").unwrap_or_default();
    let entries = if uv_text.is_empty() {
        Vec::new()
    } else {
        entries_from_uv_lock(&uv_text, &pyproject_text)
    };
    std::fs::write(
        "rune.lock",
        lock_text(
            env!("CARGO_PKG_VERSION"),
            &pyproject_hash,
            uv_hash.as_deref(),
            &entries,
        ),
    )
    .map_err(|error| error.to_string())?;
    println!("created rune.lock");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lock_text_records_the_compiler_and_hash() {
        let hash = "a".repeat(64);
        let text = lock_text("0.1.0", &hash, None, &[]);
        assert!(text.contains("version = 1"));
        assert!(text.contains("compiler = \"0.1.0\""));
        assert!(text.contains("source = \"pyproject.toml\""));
        assert!(text.contains(&format!("sha256 = \"{hash}\"")));
    }

    #[test]
    fn test_lock_hash_reads_the_recorded_hash() {
        assert_eq!(lock_hash("sha256 = abc\n"), Some("abc".to_string()));
        assert_eq!(lock_hash("sha256 = \"abc\"\n"), Some("abc".to_string()));
    }

    #[test]
    fn test_lock_hash_returns_none_without_a_hash() {
        assert_eq!(lock_hash("version = 1\n"), None);
    }

    #[test]
    fn test_valid_hash_accepts_a_sha256() {
        assert!(valid_hash(&"a".repeat(64)));
    }

    #[test]
    fn test_valid_hash_rejects_a_short_value() {
        assert!(!valid_hash("abc"));
    }

    #[test]
    fn test_valid_hash_rejects_a_non_hex_value() {
        assert!(!valid_hash(&"z".repeat(64)));
    }

    #[test]
    fn test_hash_file_rejects_a_missing_source() {
        assert!(hash_file(Path::new("no-such-uv.lock")).is_err());
    }
}
