use std::io::Write;
use std::path::Path;
use std::process::{Command as ProcessCommand, Stdio};

pub fn formatter(override_value: Option<String>) -> String {
    override_value.unwrap_or_else(|| "ruff".to_string())
}

pub fn arguments(paths: &[String], check: bool) -> Vec<String> {
    let mut arguments = vec!["format".to_string()];
    if check {
        arguments.push("--check".to_string());
    }
    arguments.extend(paths.iter().cloned());
    arguments
}

pub fn run(paths: &[String], check: bool) -> Result<(), String> {
    let formatter = formatter(std::env::var("RUNE_RUFF").ok());
    let mut remaining = Vec::new();
    for path in paths {
        if is_template_file(path) {
            format_template(&formatter, Path::new(path), check)?;
        } else {
            remaining.push(path.clone());
        }
    }
    if !paths.is_empty() && remaining.is_empty() {
        return Ok(());
    }
    delegate(&formatter, &remaining, check)
}

fn delegate(formatter: &str, paths: &[String], check: bool) -> Result<(), String> {
    let status = ProcessCommand::new(formatter)
        .args(arguments(paths, check))
        .status()
        .map_err(|error| format!("rune format: {error}, install ruff or set RUNE_RUFF"))?;
    if status.success() {
        Ok(())
    } else {
        Err("format failed".to_string())
    }
}

fn is_template_file(path: &str) -> bool {
    if !path.ends_with(".py") {
        return false;
    }
    match std::fs::read_to_string(path) {
        Ok(source) => !crate::core::template::extract(&source).templates.is_empty(),
        Err(_) => false,
    }
}

/// Formats the Python around the templates, then puts the templates back.
fn format_template(formatter: &str, path: &Path, check: bool) -> Result<(), String> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| format!("rune format: {}: {error}", path.display()))?;
    let extracted = crate::core::template::extract(&source);
    let formatted = format_source(formatter, &extracted.source)?;
    let templates: Vec<String> = extracted
        .raw
        .iter()
        .enumerate()
        .map(|(index, raw)| crate::core::template::tidy_at(raw, marker_indent(&formatted, index)))
        .collect();
    let result = restore(&formatted, &templates)?;
    if check {
        if result != source {
            return Err(format!("would reformat {}", path.display()));
        }
        return Ok(());
    }
    if result != source {
        std::fs::write(path, result)
            .map_err(|error| format!("rune format: {}: {error}", path.display()))?;
    }
    Ok(())
}

/// Indentation of the line that holds a marker in the formatted Python.
fn marker_indent(formatted: &str, index: usize) -> usize {
    let marker = crate::core::template::marker(index);
    formatted
        .lines()
        .find(|line| line.contains(&marker))
        .map(|line| line.len() - line.trim_start_matches(' ').len())
        .unwrap_or(0)
}

fn format_source(formatter: &str, source: &str) -> Result<String, String> {
    let mut child = ProcessCommand::new(formatter)
        .args(["format", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| format!("rune format: {error}, install ruff or set RUNE_RUFF"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or("rune format: cannot write to the formatter")?;
    stdin
        .write_all(source.as_bytes())
        .map_err(|error| format!("rune format: {error}"))?;
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|error| format!("rune format: {error}"))?;
    if !output.status.success() {
        return Err("format failed".to_string());
    }
    String::from_utf8(output.stdout).map_err(|error| format!("rune format: {error}"))
}

/// Puts each raw template back where its marker is.
pub fn restore(formatted: &str, templates: &[String]) -> Result<String, String> {
    let mut result = formatted.to_string();
    for (index, template) in templates.iter().enumerate() {
        let marker = crate::core::template::marker(index);
        if !result.contains(&marker) {
            return Err(format!(
                "rune format: cannot place element {index} back, the formatter moved it"
            ));
        }
        result = result.replacen(&marker, template, 1);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_formatter_prefers_the_environment_override() {
        assert_eq!(formatter(Some("my-ruff".to_string())), "my-ruff");
    }

    #[test]
    fn test_formatter_uses_ruff_by_default() {
        assert_eq!(formatter(None), "ruff");
    }

    #[test]
    fn test_arguments_format_the_current_directory_by_default() {
        assert_eq!(arguments(&[], false), vec!["format"]);
    }

    #[test]
    fn test_arguments_forward_paths() {
        assert_eq!(
            arguments(&["main.py".to_string(), "tests".to_string()], false),
            vec!["format", "main.py", "tests"]
        );
    }

    #[test]
    fn test_marker_indent_reads_the_line_indent() {
        let formatted = "def f():\n    return __rune_element_0__(0)\n";
        assert_eq!(marker_indent(formatted, 0), 4);
        assert_eq!(marker_indent("x = 1\n", 0), 0);
    }

    #[test]
    fn test_restore_puts_a_template_back() {
        let formatted = "x = __rune_element_0__(0)\n";
        assert_eq!(
            restore(formatted, &["<p>hi</p>".to_string()]).unwrap(),
            "x = <p>hi</p>\n"
        );
    }

    #[test]
    fn test_restore_puts_several_templates_back() {
        let formatted = "a = __rune_element_0__(0)\nb = __rune_element_1__(0)\n";
        let templates = vec!["<p>1</p>".to_string(), "<q>2</q>".to_string()];
        assert_eq!(
            restore(formatted, &templates).unwrap(),
            "a = <p>1</p>\nb = <q>2</q>\n"
        );
    }

    #[test]
    fn test_restore_reports_a_moved_template() {
        let error = restore("x = 1\n", &["<p>hi</p>".to_string()]).unwrap_err();
        assert!(error.contains("cannot place element 0 back"));
    }

    #[test]
    fn test_is_template_file_accepts_a_template() {
        let directory = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tmp")
            .join(format!("rune-format-template-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let template = directory.join("template.py");
        std::fs::write(&template, "x = <p>hi</p>\n").unwrap();
        let plain = directory.join("plain.py");
        std::fs::write(&plain, "x = 1\n").unwrap();
        assert!(is_template_file(template.to_str().unwrap()));
        assert!(!is_template_file(plain.to_str().unwrap()));
        assert!(!is_template_file("missing.py"));
        assert!(!is_template_file("README.md"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_arguments_forward_the_check_flag() {
        assert_eq!(
            arguments(&["main.py".to_string()], true),
            vec!["format", "--check", "main.py"]
        );
    }
}
