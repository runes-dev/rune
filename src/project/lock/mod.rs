use std::collections::BTreeMap;
use std::path::Path;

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
    python: &str,
    pyproject_sha256: &str,
    uv_lock_sha256: Option<&str>,
    entries: &[LockEntry],
) -> String {
    let mut text = format!(
        "version = 1\ncompiler = \"{compiler}\"\npython = \"{python}\"\nsource = \"pyproject.toml\"\nsha256 = \"{pyproject_sha256}\"\n"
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

pub fn python_version(text: &str) -> Option<String> {
    field(text, "python")
}

pub fn verify_runtime(text: &str, current: &str) -> Result<(), String> {
    let Some(expected) = python_version(text) else {
        return Ok(());
    };
    if expected == current {
        return Ok(());
    }
    Err(format!(
        "rune.lock: Python runtime changed from {expected} to {current}, run rune lock"
    ))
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
    let interpreter = crate::helpers::runtime::interpreter()?;
    let arguments = vec![
        "-c".to_string(),
        HASH_SCRIPT.to_string(),
        path.to_string_lossy().into_owned(),
    ];
    let output = crate::helpers::cache::python::command(interpreter)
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
        .map(array_dependency_names)
        .unwrap_or_default()
}

fn array_dependency_names(array: &toml_edit::Array) -> Vec<String> {
    array
        .iter()
        .filter_map(|v| v.as_str())
        .map(requirement_name)
        .collect()
}

fn requirement_name(value: &str) -> String {
    value
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_' && c != '.')
        .next()
        .unwrap_or(value)
        .to_ascii_lowercase()
}

fn normalize_group_name(name: &str) -> String {
    let mut normalized = String::new();
    let mut separator = false;
    for ch in name.chars() {
        if ch == '-' || ch == '_' || ch == '.' {
            if !separator {
                normalized.push('-');
            }
            separator = true;
        } else {
            normalized.push(ch.to_ascii_lowercase());
            separator = false;
        }
    }
    normalized
}

fn group_requirements(item: &toml_edit::Item) -> (Vec<String>, Vec<String>) {
    let mut packages = Vec::new();
    let mut includes = Vec::new();
    let Some(array) = item.as_array() else {
        return (packages, includes);
    };
    for value in array.iter() {
        if let Some(value) = value.as_str() {
            packages.push(requirement_name(value));
        } else if let Some(table) = value.as_inline_table() {
            if let Some(name) = table.get("include-group").and_then(|v| v.as_str()) {
                includes.push(normalize_group_name(name));
            }
        }
    }
    (packages, includes)
}

fn expand_group(
    name: &str,
    packages: &BTreeMap<String, Vec<String>>,
    includes: &BTreeMap<String, Vec<String>>,
    seen: &mut std::collections::HashSet<String>,
) -> Vec<String> {
    if !seen.insert(name.to_string()) {
        return Vec::new();
    }
    let mut expanded = packages.get(name).cloned().unwrap_or_default();
    for include in includes.get(name).cloned().unwrap_or_default() {
        expanded.extend(expand_group(&include, packages, includes, seen));
    }
    expanded
}

fn group_kind(name: &str) -> &str {
    if name.eq_ignore_ascii_case("build") {
        "build"
    } else {
        "dev"
    }
}

fn transitive_closure(
    roots: &[String],
    graph: &std::collections::HashMap<String, Vec<String>>,
) -> std::collections::HashSet<String> {
    let mut seen = std::collections::HashSet::new();
    let mut stack: Vec<String> = roots.to_vec();
    while let Some(name) = stack.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Some(deps) = graph.get(&name) {
            for dep in deps {
                if !seen.contains(dep) {
                    stack.push(dep.clone());
                }
            }
        }
    }
    seen
}

fn project_roots(py_doc: &toml_edit::DocumentMut) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut runtime: Vec<String> = Vec::new();
    let mut dev: Vec<String> = Vec::new();
    let mut build: Vec<String> = Vec::new();

    if let Some(project) = py_doc.get("project") {
        runtime.extend(dependency_names(project, "dependencies"));
        if let Some(optional) = project
            .get("optional-dependencies")
            .and_then(|value| value.as_table())
        {
            for (_, item) in optional.iter() {
                if let Some(array) = item.as_array() {
                    runtime.extend(array_dependency_names(array));
                }
            }
        }
    }
    if let Some(groups) = py_doc.get("dependency-groups").and_then(|g| g.as_table()) {
        let mut packages_by_group = BTreeMap::new();
        let mut includes_by_group = BTreeMap::new();
        for (name, item) in groups.iter() {
            let (packages, includes) = group_requirements(item);
            packages_by_group.insert(normalize_group_name(name), packages);
            includes_by_group.insert(normalize_group_name(name), includes);
        }
        let group_names: Vec<String> = packages_by_group.keys().cloned().collect();
        for name in group_names {
            let mut seen = std::collections::HashSet::new();
            let names = expand_group(&name, &packages_by_group, &includes_by_group, &mut seen);
            if group_kind(&name) == "build" {
                build.extend(names);
            } else {
                dev.extend(names);
            }
        }
    }
    (runtime, dev, build)
}

pub fn dev_roots(pyproject_text: &str) -> Vec<String> {
    let Ok(document) = pyproject_text.parse::<toml_edit::DocumentMut>() else {
        return Vec::new();
    };
    let (_, mut dev, _) = project_roots(&document);
    dev.sort();
    dev.dedup();
    dev
}

pub fn dev_packages(lock_text: &str) -> Result<Vec<String>, String> {
    let document: toml_edit::DocumentMut = lock_text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.to_string())?;
    let mut names = Vec::new();
    if let Some(packages) = document
        .get("package")
        .and_then(|packages| packages.as_array_of_tables())
    {
        for package in packages.iter() {
            if package.get("kind").and_then(|kind| kind.as_str()) == Some("dev") {
                if let Some(name) = package.get("name").and_then(|name| name.as_str()) {
                    names.push(name.to_ascii_lowercase());
                }
            }
        }
    }
    names.sort();
    names.dedup();
    Ok(names)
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

    let (runtime, dev, build) = project_roots(&py_doc);

    let mut dep_graph: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut pkg_info: Vec<(String, String, String)> = Vec::new();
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
            let deps = pkg
                .get("dependencies")
                .and_then(|d| d.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| {
                            v.as_inline_table()
                                .and_then(|t| t.get("name"))
                                .and_then(|n| n.as_str())
                                .or_else(|| v.as_str())
                        })
                        .map(|n| n.to_ascii_lowercase())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            dep_graph.insert(lower.clone(), deps);
            pkg_info.push((name, version, hash));
        }
    }

    let runtime_set = transitive_closure(&runtime, &dep_graph);
    let build_set = transitive_closure(&build, &dep_graph);
    let dev_set = transitive_closure(&dev, &dep_graph);

    let mut entries = Vec::new();
    for (name, version, hash) in pkg_info {
        let lower = name.to_ascii_lowercase();
        let kind = if runtime_set.contains(&lower) {
            "runtime"
        } else if build_set.contains(&lower) {
            "build"
        } else if dev_set.contains(&lower) {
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
    if python_version(&text).is_some() {
        let runtime =
            crate::helpers::runtime::resolve().map_err(|error| format!("rune lock: {error}"))?;
        verify_runtime(&text, &runtime.version)?;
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
    let runtime =
        crate::helpers::runtime::resolve().map_err(|error| format!("rune lock: {error}"))?;
    crate::project::packages::run("lock", &[])?;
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
            &runtime.version,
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
        let text = lock_text("0.1.0", "3.12.7", &hash, None, &[]);
        assert!(text.contains("version = 1"));
        assert!(text.contains("compiler = \"0.1.0\""));
        assert!(text.contains("source = \"pyproject.toml\""));
        assert!(text.contains(&format!("sha256 = \"{hash}\"")));
    }

    #[test]
    fn test_lock_text_records_the_python_runtime() {
        let hash = "a".repeat(64);
        let text = lock_text("0.1.0", "3.12.7", &hash, None, &[]);
        assert!(text.contains("python = \"3.12.7\""));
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
    fn test_verify_runtime_accepts_a_matching_version() {
        assert!(verify_runtime("python = \"3.12.7\"\n", "3.12.7").is_ok());
    }

    #[test]
    fn test_verify_runtime_rejects_a_changed_version() {
        let error = verify_runtime("python = \"3.12.7\"\n", "3.13.0").unwrap_err();
        assert!(error.contains("Python runtime changed"));
    }

    #[test]
    fn test_verify_runtime_accepts_a_lock_without_the_field() {
        assert!(verify_runtime("version = 1\n", "3.13.0").is_ok());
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

    #[test]
    fn test_entries_resolves_pep735_include_groups() {
        let pyproject = "[project]\nname = \"demo\"\n\n[dependency-groups]\nbuild = [{ include-group = \"build-common\" }]\nbuild-common = [\"cffi\"]\n";
        let uv_lock = "version = 1\n\n[[package]]\nname = \"cffi\"\nversion = \"2.0.0\"\nsdist = { url = \"https://x\", hash = \"sha256:aaa\" }\n";
        let entries = entries_from_uv_lock(uv_lock, pyproject);
        let kind = entries
            .iter()
            .find(|e| e.name == "cffi")
            .unwrap()
            .kind
            .as_str();
        assert_eq!(kind, "build");
    }

    #[test]
    fn test_entries_normalizes_pep735_group_names() {
        let pyproject = "[project]\nname = \"demo\"\n\n[dependency-groups]\nbuild = [{ include-group = \"Build_Common\" }]\nBuild-Common = [\"cffi\"]\n";
        let uv_lock = "version = 1\n\n[[package]]\nname = \"cffi\"\nversion = \"2.0.0\"\nsdist = { url = \"https://x\", hash = \"sha256:aaa\" }\n";
        let entries = entries_from_uv_lock(uv_lock, pyproject);
        let kind = entries
            .iter()
            .find(|e| e.name == "cffi")
            .unwrap()
            .kind
            .as_str();
        assert_eq!(kind, "build");
    }

    #[test]
    fn test_entries_ignores_invalid_dependency_group() {
        let pyproject = "[project]\nname = \"demo\"\n\n[dependency-groups]\ndev = \"pytest\"\n";
        let entries = entries_from_uv_lock("version = 1\n", pyproject);
        assert!(entries.is_empty());
    }

    #[test]
    fn test_entries_terminates_on_pep735_include_group_cycles() {
        let pyproject = "[project]\nname = \"demo\"\n\n[dependency-groups]\nbuild = [{ include-group = \"build-common\" }]\nbuild-common = [{ include-group = \"build\" }, \"cffi\"]\n";
        let uv_lock = "version = 1\n\n[[package]]\nname = \"cffi\"\nversion = \"2.0.0\"\nsdist = { url = \"https://x\", hash = \"sha256:aaa\" }\n";
        let entries = entries_from_uv_lock(uv_lock, pyproject);
        let kind = entries
            .iter()
            .find(|e| e.name == "cffi")
            .unwrap()
            .kind
            .as_str();
        assert_eq!(kind, "build");
    }

    #[test]
    fn test_dev_roots_expands_groups_and_ignores_build() {
        let pyproject = "[project]\nname = \"demo\"\n\n[dependency-groups]\ndev = [{ include-group = \"lint\" }, \"pytest>=8\"]\nlint = [\"ruff\"]\nbuild = [\"cffi\"]\n";
        assert_eq!(dev_roots(pyproject), vec!["pytest", "ruff"]);
    }

    #[test]
    fn test_dev_packages_reads_only_dev_entries() {
        let lock = "version = 1\n\n[[package]]\nname = \"requests\"\nversion = \"2.31.0\"\nkind = \"runtime\"\n\n[[package]]\nname = \"pytest\"\nversion = \"8.0.0\"\nkind = \"dev\"\n\n[[package]]\nname = \"cffi\"\nversion = \"1.17.0\"\nkind = \"build\"\n";
        assert_eq!(dev_packages(lock).unwrap(), vec!["pytest"]);
    }

    #[test]
    fn test_dev_packages_rejects_invalid_toml() {
        assert!(dev_packages("not toml").is_err());
    }

    #[test]
    fn test_entries_classify_project_optional_dependencies_as_runtime() {
        let pyproject = "[project]\nname = \"demo\"\n\n[project.optional-dependencies]\ndocs = [\"sphinx\"]\n\n[dependency-groups]\ndev = [\"sphinx\"]\n";
        let uv_lock = "version = 1\n\n[[package]]\nname = \"sphinx\"\nversion = \"9.0.0\"\nsdist = { url = \"https://x\", hash = \"sha256:aaa\" }\n";
        let entries = entries_from_uv_lock(uv_lock, pyproject);
        let kind = entries
            .iter()
            .find(|e| e.name == "sphinx")
            .unwrap()
            .kind
            .as_str();
        assert_eq!(kind, "runtime");
    }

    #[test]
    fn test_entries_classify_transitive_dependencies() {
        let pyproject = "[project]\nname = \"demo\"\ndependencies = [\"requests>=2\"]\n\n[dependency-groups]\ndev = [\"pytest>=8\"]\n";
        let uv_lock = "version = 1\n\n[[package]]\nname = \"requests\"\nversion = \"2.31.0\"\nsdist = { url = \"https://x\", hash = \"sha256:aaa\" }\ndependencies = [{ name = \"urllib3\" }]\n\n[[package]]\nname = \"urllib3\"\nversion = \"2.0.0\"\nsdist = { url = \"https://x\", hash = \"sha256:bbb\" }\n\n[[package]]\nname = \"pytest\"\nversion = \"8.0.0\"\nsdist = { url = \"https://x\", hash = \"sha256:ccc\" }\ndependencies = [{ name = \"pluggy\" }]\n\n[[package]]\nname = \"pluggy\"\nversion = \"1.5.0\"\nsdist = { url = \"https://x\", hash = \"sha256:ddd\" }\n";
        let entries = entries_from_uv_lock(uv_lock, pyproject);
        let kind = |name: &str| {
            entries
                .iter()
                .find(|e| e.name == name)
                .unwrap()
                .kind
                .as_str()
        };
        assert_eq!(kind("requests"), "runtime");
        assert_eq!(kind("urllib3"), "runtime");
        assert_eq!(kind("pytest"), "dev");
        assert_eq!(kind("pluggy"), "dev");
    }
}
