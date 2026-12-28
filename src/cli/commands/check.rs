use std::path::{Path, PathBuf};

const SCRIPT: &str = r#"import ast, importlib.metadata, re, sys
mode = sys.argv[1]
strict = sys.argv[2] == "1"

def canonical_distribution(name):
    return re.sub(r"[-_.]+", "-", name).lower()

dev_distributions = {canonical_distribution(name) for name in sys.argv[3].split(",") if name}
dev = {name.replace("-", "_").replace(".", "_") for name in dev_distributions}
try:
    packages_distributions = importlib.metadata.packages_distributions()
except Exception:
    packages_distributions = {}
for module, distributions in packages_distributions.items():
    for package in distributions:
        if canonical_distribution(package) in dev_distributions:
            dev.add(module)
problems = 0
syntax = 0
for path in sys.argv[4:]:
    try:
        with open(path, encoding="utf-8") as handle:
            tree = ast.parse(handle.read(), path)
    except (OSError, SyntaxError, ValueError) as error:
        line = getattr(error, "lineno", 0) or 0
        message = error.msg if isinstance(error, SyntaxError) else str(error)
        print(f"{path}:{line}: S0001: {message}")
        syntax += 1
        continue
    for node in ast.walk(tree):
        if mode == "all" and isinstance(node, ast.FunctionDef) and node.returns is None:
            print(f"{path}:{node.lineno}: R0101: missing return type on {node.name}, add a return annotation")
            problems += 1
        if mode == "all" and isinstance(node, (ast.Import, ast.ImportFrom)) and node.col_offset:
            print(f"{path}:{node.lineno}: R0401: dynamic import blocks native compilation, move it to module scope")
            problems += 1
        if isinstance(node, ast.Import):
            for alias in node.names:
                top = alias.name.split(".")[0]
                if top in dev:
                    print(f"{path}:{node.lineno}: R0501: dev-only package {top} is not available in a production build")
                    problems += 1
        elif isinstance(node, ast.ImportFrom) and node.level == 0 and node.module:
            top = node.module.split(".")[0]
            if top in dev:
                print(f"{path}:{node.lineno}: R0501: dev-only package {top} is not available in a production build")
                problems += 1
sys.exit(1 if syntax or (strict and problems) else 0)
"#;

pub fn arguments(mode: &str, strict: bool, dev: &str, paths: &[PathBuf]) -> Vec<String> {
    let mut arguments = vec![
        "-c".to_string(),
        SCRIPT.to_string(),
        mode.to_string(),
        if strict { "1" } else { "0" }.to_string(),
        dev.to_string(),
    ];
    arguments.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
    arguments
}

pub fn python_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            collect(path, &mut files);
        } else {
            files.push(path.clone());
        }
    }
    files.sort();
    files
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if !name.starts_with('.') && name != "@rune" && name != "__pycache__" {
                collect(&path, files);
            }
        } else if path.extension().is_some_and(|extension| extension == "py") {
            files.push(path.to_path_buf());
        }
    }
}

fn dev_import_names() -> Result<Vec<String>, String> {
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    let Some(manifest_path) = crate::helpers::paths::project::find_project_manifest(&directory)
    else {
        return Ok(Vec::new());
    };
    let root = manifest_path.parent().unwrap_or(&directory);
    let lock_path = root.join("rune.lock");
    let names = if lock_path.exists() {
        let lock = std::fs::read_to_string(&lock_path).map_err(|error| error.to_string())?;
        crate::project::lock::dev_packages(&lock)?
    } else {
        let text = std::fs::read_to_string(&manifest_path).map_err(|error| error.to_string())?;
        crate::project::lock::dev_roots(&text)
    };
    let mut packages = names;
    packages.sort();
    packages.dedup();
    Ok(packages)
}

pub fn dev_imports(path: &Path) -> Result<Vec<String>, String> {
    let dev = dev_import_names()?.join(",");
    if dev.is_empty() {
        return Ok(Vec::new());
    }
    let interpreter = crate::helpers::runtime::interpreter()?;
    let output = crate::helpers::cache::python::command(interpreter)
        .args(arguments("dev", true, &dev, &[path.to_path_buf()]))
        .output()
        .map_err(|error| error.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<String> = stdout
        .lines()
        .filter(|line| line.contains(": R0501: "))
        .map(|line| line.to_string())
        .collect();
    if !lines.is_empty() || output.status.success() || stdout.contains(": S0001: ") {
        return Ok(lines);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = format!("{stdout}{stderr}");
    let message = message.trim();
    if message.is_empty() {
        return Err("cannot check imports".to_string());
    }
    Err(message.to_string())
}

pub fn run(strict: bool, paths: &[PathBuf]) -> Result<(), String> {
    let paths = if paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        paths.to_vec()
    };
    let files = python_files(&paths);
    let dev = dev_import_names()?.join(",");
    let interpreter = crate::helpers::runtime::interpreter()?;
    let status = crate::helpers::cache::python::command(interpreter)
        .args(arguments("all", strict, &dev, &files))
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("check failed".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn project(label: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("rune-check-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn test_arguments_pass_the_mode_strict_flag_and_dev_packages() {
        let arguments = arguments("all", true, "pytest", &[PathBuf::from("a.py")]);
        assert_eq!(arguments[0], "-c");
        assert!(arguments[1].contains("R0101"));
        assert!(arguments[1].contains("R0501"));
        assert_eq!(arguments[2], "all");
        assert_eq!(arguments[3], "1");
        assert_eq!(arguments[4], "pytest");
        assert_eq!(arguments[5], "a.py");
    }

    #[test]
    fn test_arguments_disable_strict_by_default() {
        let arguments = arguments("dev", false, "", &[]);
        assert_eq!(arguments[2], "dev");
        assert_eq!(arguments[3], "0");
        assert_eq!(arguments[4], "");
    }

    #[test]
    fn test_script_maps_distribution_names_to_installed_modules() {
        assert!(SCRIPT.contains("importlib.metadata.packages_distributions()"));
        assert!(SCRIPT.contains("canonical_distribution(package) in dev_distributions"));
    }

    #[test]
    fn test_python_files_discover_a_directory() {
        let directory = project("discover");
        std::fs::write(directory.join("a.py"), "").unwrap();
        std::fs::create_dir_all(directory.join("sub")).unwrap();
        std::fs::write(directory.join("sub/b.py"), "").unwrap();
        std::fs::write(directory.join("sub/note.txt"), "").unwrap();
        assert_eq!(
            python_files(std::slice::from_ref(&directory)),
            vec![directory.join("a.py"), directory.join("sub/b.py")]
        );
    }

    #[test]
    fn test_python_files_skip_generated_and_hidden_directories() {
        let directory = project("skip");
        std::fs::write(directory.join("a.py"), "").unwrap();
        for name in ["@rune", ".git", "__pycache__"] {
            let path = directory.join(name);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("b.py"), "").unwrap();
        }
        assert_eq!(
            python_files(std::slice::from_ref(&directory)),
            vec![directory.join("a.py")]
        );
    }

    #[test]
    fn test_python_files_keep_an_explicit_path() {
        let directory = project("explicit");
        let path = directory.join("main.txt");
        std::fs::write(&path, "").unwrap();
        assert_eq!(python_files(std::slice::from_ref(&path)), vec![path]);
    }

    #[test]
    fn test_python_files_returns_nothing_for_no_paths() {
        assert!(python_files(&[]).is_empty());
    }
}
