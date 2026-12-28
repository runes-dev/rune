use crate::project::manifest;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command as ProcessCommand, ExitCode};

pub fn run(name: Option<&str>, arguments: &[String]) -> Result<ExitCode, String> {
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    let manifest = manifest::find_project_manifest(&directory);
    let scripts = match &manifest {
        Some(path) => {
            manifest::load_scripts(path).map_err(|error| format!("rune task: {error}"))?
        }
        None => BTreeMap::new(),
    };
    let root = manifest
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or(directory);
    match name {
        None => {
            list(&scripts);
            Ok(ExitCode::SUCCESS)
        }
        Some(name) => execute(&root, &scripts, name, arguments),
    }
}

fn list(scripts: &BTreeMap<String, String>) {
    for (name, command) in scripts {
        println!("{name}: {command}");
    }
}

fn execute(
    root: &Path,
    scripts: &BTreeMap<String, String>,
    name: &str,
    arguments: &[String],
) -> Result<ExitCode, String> {
    let Some(command) = scripts.get(name) else {
        return Err(format!(
            "rune task: no script named {name}{}",
            available(scripts)
        ));
    };
    if let Some(hook) = scripts.get(&format!("pre{name}")) {
        let code = run_script(root, hook, &[])?;
        if code != 0 {
            return Ok(exit_code(code));
        }
    }
    let code = run_script(root, command, arguments)?;
    if code != 0 {
        return Ok(exit_code(code));
    }
    if let Some(hook) = scripts.get(&format!("post{name}")) {
        let code = run_script(root, hook, &[])?;
        if code != 0 {
            return Ok(exit_code(code));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn available(scripts: &BTreeMap<String, String>) -> String {
    if scripts.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = scripts.keys().map(String::as_str).collect();
    format!("; available: {}", names.join(", "))
}

fn run_script(root: &Path, command: &str, arguments: &[String]) -> Result<i32, String> {
    let line = command_line(command, arguments);
    let status = shell(&line)
        .current_dir(root)
        .status()
        .map_err(|error| format!("rune task: cannot start the shell: {error}"))?;
    Ok(status.code().unwrap_or(1))
}

fn shell(line: &str) -> ProcessCommand {
    if cfg!(windows) {
        let mut command = ProcessCommand::new("cmd");
        command.arg("/C").arg(line);
        command
    } else {
        let mut command = ProcessCommand::new("/bin/sh");
        command.arg("-c").arg(line);
        command
    }
}

fn command_line(command: &str, arguments: &[String]) -> String {
    if arguments.is_empty() {
        return command.to_string();
    }
    let quoted: Vec<String> = arguments.iter().map(|argument| quote(argument)).collect();
    format!("{command} {}", quoted.join(" "))
}

fn quote(argument: &str) -> String {
    if cfg!(windows) {
        quote_windows(argument)
    } else {
        quote_unix(argument)
    }
}

fn quote_unix(argument: &str) -> String {
    let safe = !argument.is_empty()
        && argument
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@".contains(c));
    if safe {
        return argument.to_string();
    }
    format!("'{}'", argument.replace('\'', "'\\''"))
}

fn quote_windows(argument: &str) -> String {
    let safe = !argument.is_empty()
        && !argument
            .chars()
            .any(|c| c.is_whitespace() || "\"&|<>^".contains(c));
    if safe {
        return argument.to_string();
    }
    format!("\"{}\"", argument.replace('"', "\"\""))
}

fn exit_code(code: i32) -> ExitCode {
    ExitCode::from((code & 0xff) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_command_line_keeps_the_command_without_arguments() {
        assert_eq!(command_line("echo hello", &[]), "echo hello");
    }

    #[test]
    fn test_command_line_appends_a_safe_argument() {
        assert_eq!(command_line("echo", &["hello".to_string()]), "echo hello");
    }

    #[test]
    fn test_command_line_quotes_an_argument_with_a_space() {
        let line = command_line("echo", &["hello world".to_string()]);
        if cfg!(windows) {
            assert_eq!(line, "echo \"hello world\"");
        } else {
            assert_eq!(line, "echo 'hello world'");
        }
    }

    #[test]
    fn test_quote_unix_escapes_a_single_quote() {
        assert_eq!(quote_unix("it's"), "'it'\\''s'");
    }

    #[test]
    fn test_quote_windows_wraps_an_unsafe_argument() {
        assert_eq!(quote_windows("a&b"), "\"a&b\"");
    }
}
