use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub fn output_path(source: &Path, directory: &Path) -> PathBuf {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    directory.join(format!("{stem}{}", std::env::consts::EXE_SUFFIX))
}

pub fn run(source: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(source)
        .map_err(|error| format!("rune build: {}: {error}", source.display()))?;
    if !crate::core::template::extract(&text).templates.is_empty() {
        return Err(
            "rune build: element templates run in the interpreter; use rune <file.py>".to_string(),
        );
    }
    let imports = crate::cli::commands::check::dev_imports(source)
        .map_err(|error| format!("rune build: {error}"))?;
    if !imports.is_empty() {
        return Err(format!("rune build: {}", imports.join("\n")));
    }
    let runtime_version = crate::helpers::runtime::cache_version();
    let build = crate::engine::native::build::build(
        &text,
        &crate::helpers::cache::user_cache_dir(),
        false,
        &runtime_version,
    );
    let directory = Path::new("dist");
    std::fs::create_dir_all(directory).map_err(|error| format!("rune build: {error}"))?;
    let output = output_path(source, directory);
    match build {
        Ok(build) => {
            std::fs::copy(&build.binary, &output)
                .map_err(|error| format!("rune build: {error}"))?;
            eprintln!("rune: native binary: no CPython extension support yet (issue #155)");
        }
        Err(_) => {
            build_cpython_launcher(source, &output)?;
            eprintln!("rune: CPython launcher: CPython C API and ctypes available");
        }
    }
    println!("{}", output.display());
    Ok(())
}

const CPYTHON_LAUNCHER: &str = r#"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <process.h>
#else
#include <unistd.h>
#endif

#ifdef _WIN32
static char *windows_quote(const char *argument) {
    char *output = (char *)malloc(strlen(argument) * 4 + 3);
    if (output == NULL) return NULL;
    char *write = output;
    const char *read = argument;
    size_t backslashes = 0;
    *write++ = '"';
    while (*read) {
        if (*read == '\\') {
            backslashes++;
            read++;
            continue;
        }
        if (*read == '"') {
            for (size_t i = 0; i < backslashes * 2; ++i) *write++ = '\\';
            backslashes = 0;
            *write++ = '\\';
            *write++ = '"';
            read++;
            continue;
        }
        for (size_t i = 0; i < backslashes; ++i) *write++ = '\\';
        backslashes = 0;
        *write++ = *read++;
    }
    for (size_t i = 0; i < backslashes * 2; ++i) *write++ = '\\';
    *write++ = '"';
    *write = '\0';
    return output;
}
#endif

int main(int argc, char **argv) {
    const char *python = getenv("RUNE_PYTHON");
    if (python == NULL || python[0] == '\0') {
        python = @PYTHON@;
    }
    const char *pycache = getenv("PYTHONPYCACHEPREFIX");
    if (pycache == NULL || pycache[0] == '\0') {
#ifdef _WIN32
        _putenv_s("PYTHONPYCACHEPREFIX", @PYCACHE@);
#else
        setenv("PYTHONPYCACHEPREFIX", @PYCACHE@, 1);
#endif
    }
    int main_mode = @RUN_MAIN@;
    int offset = main_mode ? 3 : 1;
    char **args = (char **)calloc((size_t)argc + (size_t)offset + 1, sizeof(char *));
    if (args == NULL) return 1;
    args[0] = (char *)python;
    if (main_mode) {
        args[1] = (char *)"-c";
        args[2] = (char *)@RUNNER@;
        args[3] = (char *)@SOURCE@;
    } else {
        args[1] = (char *)@SOURCE@;
    }
    for (int i = 1; i < argc; ++i) args[i + offset] = argv[i];
    args[argc + offset] = NULL;
#ifdef _WIN32
    int argument_count = 0;
    while (args[argument_count] != NULL) argument_count++;
    char **exec_args = (char **)calloc((size_t)argument_count + 1, sizeof(char *));
    if (exec_args == NULL) return 1;
    exec_args[0] = args[0];
    for (int i = 1; i < argument_count; ++i) {
        exec_args[i] = windows_quote(args[i]);
        if (exec_args[i] == NULL) return 1;
    }
    exec_args[argument_count] = NULL;
    if (_execvp(python, (const char *const *)exec_args) == -1) {
#else
    if (execvp(python, args) == -1) {
#endif
        perror("rune: cannot start Python");
        return 1;
    }
    return 0;
}
"#;

fn build_cpython_launcher(source: &Path, output: &Path) -> Result<(), String> {
    let source = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    let python = crate::helpers::runtime::resolve()
        .map(|runtime| runtime.path.to_string_lossy().into_owned())
        .unwrap_or_else(|_| crate::helpers::runtime::host_python().to_string());
    let pycache = crate::helpers::cache::python::directory();
    let source_text = std::fs::read_to_string(&source).unwrap_or_default();
    let run_main = crate::project::python::defines_main(&source_text);
    let launcher = CPYTHON_LAUNCHER
        .replace("@SOURCE@", &c_string_literal(&source.to_string_lossy()))
        .replace("@PYTHON@", &c_string_literal(&python))
        .replace("@PYCACHE@", &c_string_literal(&pycache.to_string_lossy()))
        .replace("@RUN_MAIN@", if run_main { "1" } else { "0" })
        .replace(
            "@RUNNER@",
            &c_string_literal(crate::project::python::CPYTHON_RUNNER),
        );
    compile_launcher(&launcher, output)
}

fn compile_launcher(launcher: &str, output: &Path) -> Result<(), String> {
    let mut child = std::process::Command::new("clang")
        .arg("-O2")
        .arg("-x")
        .arg("c")
        .arg("-")
        .arg("-o")
        .arg(output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("rune build: cannot start clang: {error}"))?;
    let mut input = child
        .stdin
        .take()
        .ok_or("rune build: cannot write to clang")?;
    input
        .write_all(launcher.as_bytes())
        .map_err(|error| format!("rune build: {error}"))?;
    drop(input);
    let result = child
        .wait_with_output()
        .map_err(|error| format!("rune build: {error}"))?;
    if result.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&result.stderr);
    Err(format!(
        "rune build: cannot build CPython launcher: {stderr}"
    ))
}

fn c_string_literal(value: &str) -> String {
    let mut literal = String::from("\"");
    for character in value.chars() {
        match character {
            '\\' => literal.push_str("\\\\"),
            '"' => literal.push_str("\\\""),
            '\n' => literal.push_str("\\n"),
            '\r' => literal.push_str("\\r"),
            other => literal.push(other),
        }
    }
    literal.push('"');
    literal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_c_string_literal_escapes_quotes_backslashes_and_newlines() {
        assert_eq!(c_string_literal("a\"b\\c\nd\r"), "\"a\\\"b\\\\c\\nd\\r\"");
    }

    #[test]
    fn test_output_path_uses_the_source_stem() {
        let path = output_path(Path::new("examples/fib.py"), Path::new("dist"));
        assert_eq!(
            path,
            PathBuf::from(format!("dist/fib{}", std::env::consts::EXE_SUFFIX))
        );
    }

    #[test]
    fn test_run_reports_a_missing_source() {
        let path = std::env::temp_dir().join(format!("rune-build-missing-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let error = run(&path).unwrap_err();
        assert!(error.starts_with("rune build"));
    }

    #[test]
    fn test_run_rejects_an_element_template() {
        let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tmp")
            .join(format!("rune-build-elements-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("main.py");
        std::fs::write(&source, "def G(label: str):\n    return <p>{label}</p>\n").unwrap();
        let error = run(&source).unwrap_err();
        let _ = std::fs::remove_dir_all(&directory);
        assert!(error.contains("element templates run in the interpreter"));
    }
}
