use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

const SCRIPT: &str = r#"import ast, sys
strict = sys.argv[1] == "1"
problems = 0
syntax = 0
for path in sys.argv[2:]:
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
        if isinstance(node, ast.FunctionDef) and node.returns is None:
            print(f"{path}:{node.lineno}: R0101: missing return type on {node.name}, add a return annotation")
            problems += 1
        if isinstance(node, (ast.Import, ast.ImportFrom)) and node.col_offset:
            print(f"{path}:{node.lineno}: R0401: dynamic import blocks native compilation, move it to module scope")
            problems += 1
sys.exit(1 if syntax or (strict and problems) else 0)
"#;

pub fn arguments(strict: bool, paths: &[PathBuf]) -> Vec<String> {
    let mut arguments = vec![
        "-c".to_string(),
        SCRIPT.to_string(),
        if strict { "1" } else { "0" }.to_string(),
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

pub fn run(strict: bool, paths: &[PathBuf]) -> Result<(), String> {
    let paths = if paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        paths.to_vec()
    };
    let files = python_files(&paths);
    let interpreter = crate::test_command::interpreter(std::env::var("RUNE_PYTHON").ok());
    let status = ProcessCommand::new(interpreter)
        .args(arguments(strict, &files))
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
    fn test_arguments_pass_the_script_and_strict_flag() {
        let arguments = arguments(true, &[PathBuf::from("a.py")]);
        assert_eq!(arguments[0], "-c");
        assert!(arguments[1].contains("R0101"));
        assert_eq!(arguments[2], "1");
        assert_eq!(arguments[3], "a.py");
    }

    #[test]
    fn test_arguments_disable_strict_by_default() {
        let arguments = arguments(false, &[]);
        assert_eq!(arguments[2], "0");
    }

    #[test]
    fn test_python_files_discover_a_directory() {
        let directory = project("discover");
        std::fs::write(directory.join("a.py"), "").unwrap();
        std::fs::create_dir_all(directory.join("sub")).unwrap();
        std::fs::write(directory.join("sub/b.py"), "").unwrap();
        std::fs::write(directory.join("sub/note.txt"), "").unwrap();
        assert_eq!(
            python_files(&[directory.clone()]),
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
            python_files(&[directory.clone()]),
            vec![directory.join("a.py")]
        );
    }

    #[test]
    fn test_python_files_keep_an_explicit_path() {
        let directory = project("explicit");
        let path = directory.join("main.txt");
        std::fs::write(&path, "").unwrap();
        assert_eq!(python_files(&[path.clone()]), vec![path]);
    }

    #[test]
    fn test_python_files_returns_nothing_for_no_paths() {
        assert!(python_files(&[]).is_empty());
    }
}
