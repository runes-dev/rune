//! The `rune new` command: ask for a project name and create the project.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use crate::cli::commands::init;
use crate::helpers::text::highlight::{ansi, paint};

pub const PROMPT: &str = "Project name";

pub fn run(name: Option<String>) -> Result<(), String> {
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    let color = std::io::IsTerminal::is_terminal(&std::io::stdout())
        && crate::helpers::text::highlight::colors_enabled();
    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    let mut writer = std::io::stdout();
    run_in(&directory, name, color, &mut reader, &mut writer)
}

/// Creates `name` under `directory`, asking for the name when it is missing.
pub fn run_in(
    directory: &Path,
    name: Option<String>,
    color: bool,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
) -> Result<(), String> {
    let name = match name {
        Some(name) => name,
        None => {
            let default = crate::cli::commands::init::directory_name(directory);
            ask_name(&default, reader, writer, color).map_err(|error| error.to_string())?
        }
    };
    let name = validate(&name)?;
    let project = directory.join(name);
    prepare(&project)?;
    let created = crate::cli::commands::init::create(&project, Some(name.to_string()))?;
    report(&project, &created, writer, color).map_err(|error| error.to_string())
}

/// Rejects names that would escape `directory` or hide as a flag.
pub fn validate(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("rune new: the project name is required".to_string());
    }
    if name == "."
        || name == ".."
        || name.starts_with('-')
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
    {
        return Err(format!("rune new: {name} is not a valid project name"));
    }
    Ok(name)
}

/// Asks for the project name, using `default` on an empty answer.
pub fn ask_name(
    default: &str,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
    color: bool,
) -> std::io::Result<String> {
    let question = paint("?", ansi::GREEN, color);
    let label = paint(PROMPT, ansi::BOLD, color);
    let hint = paint(&format!("({default})"), ansi::DIM, color);
    write!(writer, "{question} {label} {hint}: ")?;
    writer.flush()?;
    let mut answer = String::new();
    reader.read_line(&mut answer)?;
    let answer = answer.trim();
    Ok(if answer.is_empty() {
        default.to_string()
    } else {
        answer.to_string()
    })
}

fn prepare(directory: &Path) -> Result<(), String> {
    if !directory.exists() {
        return std::fs::create_dir_all(directory)
            .map_err(|error| format!("rune new: cannot create {}: {error}", directory.display()));
    }
    let mut entries = std::fs::read_dir(directory)
        .map_err(|error| format!("rune new: cannot read {}: {error}", directory.display()))?;
    if entries.next().is_some() {
        return Err(format!(
            "rune new: {} already exists and is not empty",
            directory.display()
        ));
    }
    Ok(())
}

fn report(
    project: &Path,
    created: &[PathBuf],
    writer: &mut impl Write,
    color: bool,
) -> std::io::Result<()> {
    let name = project.file_name().unwrap_or_default().to_string_lossy();
    writeln!(
        writer,
        "{} {}",
        paint("Created", ansi::GREEN, color),
        paint(&name, ansi::BOLD, color)
    )?;
    writeln!(writer)?;
    for path in created {
        let relative = path.strip_prefix(project).unwrap_or(path);
        writeln!(writer, "  {}", relative.display())?;
    }
    writeln!(writer)?;
    writeln!(writer, "{}", paint("Next steps:", ansi::BOLD, color))?;
    writeln!(writer, "  cd {name}")?;
    writeln!(writer, "  rune main.py")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn directory(label: &str) -> PathBuf {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tmp")
            .join(format!("rune-new-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn test_validate_accepts_a_plain_name() {
        assert_eq!(validate(" demo ").unwrap(), "demo");
    }

    #[test]
    fn test_validate_rejects_an_empty_name() {
        assert!(validate("  ").is_err());
    }

    #[test]
    fn test_validate_rejects_a_path() {
        assert!(validate("a/b").is_err());
        assert!(validate("a\\b").is_err());
    }

    #[test]
    fn test_validate_rejects_dot_names() {
        assert!(validate(".").is_err());
        assert!(validate("..").is_err());
        assert!(validate(".hidden").is_err());
    }

    #[test]
    fn test_validate_rejects_a_flag_like_name() {
        assert!(validate("--force").is_err());
    }

    #[test]
    fn test_ask_name_reads_the_answer() {
        let mut input = Cursor::new("demo\n");
        let mut output = Vec::new();
        assert_eq!(
            ask_name("default", &mut input, &mut output, false).unwrap(),
            "demo"
        );
    }

    #[test]
    fn test_ask_name_uses_the_default() {
        let mut input = Cursor::new("\n");
        let mut output = Vec::new();
        assert_eq!(
            ask_name("default", &mut input, &mut output, false).unwrap(),
            "default"
        );
    }

    #[test]
    fn test_ask_name_paints_when_colors_are_enabled() {
        let mut input = Cursor::new("demo\n");
        let mut output = Vec::new();
        ask_name("default", &mut input, &mut output, true).unwrap();
        assert!(String::from_utf8(output).unwrap().contains("\x1b["));
    }

    #[test]
    fn test_ask_name_stays_plain_without_colors() {
        let mut input = Cursor::new("demo\n");
        let mut output = Vec::new();
        ask_name("default", &mut input, &mut output, false).unwrap();
        assert!(!String::from_utf8(output).unwrap().contains("\x1b["));
    }

    #[test]
    fn test_run_in_asks_for_the_name() {
        let directory = directory("prompt");
        let mut input = Cursor::new("demo\n");
        let mut output = Vec::new();
        run_in(&directory, None, false, &mut input, &mut output).unwrap();
        assert!(directory.join("demo").join("main.py").is_file());
        assert!(directory.join("demo").join("pyproject.toml").is_file());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_run_in_accepts_the_name_argument() {
        let directory = directory("named");
        let mut input = Cursor::new("");
        let mut output = Vec::new();
        run_in(
            &directory,
            Some("given".to_string()),
            false,
            &mut input,
            &mut output,
        )
        .unwrap();
        let config =
            std::fs::read_to_string(directory.join("given").join("pyproject.toml")).unwrap();
        assert!(config.contains("name = \"given\""));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_run_in_reports_the_created_files() {
        let directory = directory("report");
        let mut input = Cursor::new("demo\n");
        let mut output = Vec::new();
        run_in(&directory, None, false, &mut input, &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("Created demo"));
        assert!(text.contains("  main.py"));
        assert!(text.contains("  pyproject.toml"));
        assert!(text.contains("Next steps:"));
        assert!(text.contains("  cd demo"));
        assert!(text.contains("  rune main.py"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_run_in_rejects_a_non_empty_directory() {
        let directory = directory("exists");
        let project = directory.join("demo");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("keep.txt"), "keep\n").unwrap();
        let mut input = Cursor::new("");
        let mut output = Vec::new();
        let error = run_in(
            &directory,
            Some("demo".to_string()),
            false,
            &mut input,
            &mut output,
        )
        .unwrap_err();
        assert!(error.contains("already exists and is not empty"));
        assert!(project.join("keep.txt").is_file());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_run_in_reuses_an_empty_directory() {
        let directory = directory("empty");
        std::fs::create_dir_all(directory.join("demo")).unwrap();
        let mut input = Cursor::new("");
        let mut output = Vec::new();
        run_in(
            &directory,
            Some("demo".to_string()),
            false,
            &mut input,
            &mut output,
        )
        .unwrap();
        assert!(directory.join("demo").join("main.py").is_file());
        let _ = std::fs::remove_dir_all(&directory);
    }
}
