use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

pub const ENV_NAME: &str = "@rune";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    PowerShell,
}

pub fn environment_dir(root: &Path) -> PathBuf {
    root.join(ENV_NAME)
}

pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|candidate| marker(candidate).is_file())
        .map(Path::to_path_buf)
}

pub fn venv_args(root: &Path) -> Vec<String> {
    vec![
        "-m".to_string(),
        "venv".to_string(),
        environment_dir(root).to_string_lossy().into_owned(),
    ]
}

pub fn venv_args_without_pip(root: &Path) -> Vec<String> {
    vec![
        "-m".to_string(),
        "venv".to_string(),
        "--without-pip".to_string(),
        environment_dir(root).to_string_lossy().into_owned(),
    ]
}

pub fn python() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
}

pub fn create(root: &Path) -> Result<(), String> {
    if run_venv(venv_args(root))?.success() {
        return Ok(());
    }
    eprintln!("rune: pip bootstrap unavailable, creating the environment without pip");
    let status = run_venv(venv_args_without_pip(root))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("venv creation failed with {status}"))
    }
}

fn run_venv(arguments: Vec<String>) -> Result<std::process::ExitStatus, String> {
    ProcessCommand::new(python())
        .args(arguments)
        .status()
        .map_err(|error| error.to_string())
}

pub fn parse_shell(value: &str) -> Result<Shell, String> {
    match value {
        "bash" | "sh" => Ok(Shell::Bash),
        "zsh" => Ok(Shell::Zsh),
        "fish" => Ok(Shell::Fish),
        "powershell" | "pwsh" => Ok(Shell::PowerShell),
        other => Err(format!("unsupported shell: {other}")),
    }
}

pub fn shell_from_environment(value: Option<&str>) -> Shell {
    let Some(value) = value else {
        return default_shell();
    };
    let name = Path::new(value)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(value);
    parse_shell(name).unwrap_or_else(|_| default_shell())
}

fn default_shell() -> Shell {
    if cfg!(windows) {
        Shell::PowerShell
    } else {
        Shell::Bash
    }
}

pub fn activation(shell: Shell, directory: &Path) -> String {
    let path = directory.to_string_lossy();
    match shell {
        Shell::Bash | Shell::Zsh => activation_posix(&path),
        Shell::Fish => activation_fish(&path),
        Shell::PowerShell => activation_powershell(&path),
    }
}

pub fn deactivation(shell: Shell, directory: &Path) -> String {
    let path = directory.to_string_lossy();
    match shell {
        Shell::Bash | Shell::Zsh => deactivation_posix(&path),
        Shell::Fish => deactivation_fish(),
        Shell::PowerShell => deactivation_powershell(&path),
    }
}

fn marker(candidate: &Path) -> PathBuf {
    environment_dir(candidate).join("pyvenv.cfg")
}

fn activation_posix(path: &str) -> String {
    let root = quote_if_needed(path);
    format!("export VIRTUAL_ENV={root}\nexport PATH={root}/bin:$PATH\nunset PYTHONHOME\n")
}

fn activation_fish(path: &str) -> String {
    let root = quote_fish(path);
    format!("set -gx VIRTUAL_ENV {root}\nset -gx PATH {root}/bin $PATH\nset -e PYTHONHOME\n")
}

fn activation_powershell(path: &str) -> String {
    format!(
        "$env:VIRTUAL_ENV = '{path}'\n$env:PATH = '{path}/Scripts;' + $env:PATH\nRemove-Item Env:PYTHONHOME -ErrorAction SilentlyContinue\n"
    )
}

fn deactivation_posix(path: &str) -> String {
    let pattern = quote_single(&format!("{path}/bin:"));
    format!("export PATH=${{PATH#{pattern}}}\nunset VIRTUAL_ENV\nunset PYTHONHOME\n")
}

fn deactivation_fish() -> String {
    "set -e PATH[1]\nset -e VIRTUAL_ENV\nset -e PYTHONHOME\n".to_string()
}

fn deactivation_powershell(path: &str) -> String {
    format!(
        "$env:PATH = $env:PATH.Replace('{path}/Scripts;', '')\nRemove-Item Env:VIRTUAL_ENV -ErrorAction SilentlyContinue\nRemove-Item Env:PYTHONHOME -ErrorAction SilentlyContinue\n"
    )
}

fn quote_single(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn quote_if_needed(value: &str) -> String {
    if value.chars().any(char::is_whitespace) {
        format!("'{value}'")
    } else {
        value.to_string()
    }
}

fn quote_fish(value: &str) -> String {
    if value.chars().any(char::is_whitespace) {
        format!("\"{value}\"")
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_environment_dir_uses_at_rune() {
        assert_eq!(
            environment_dir(Path::new("/project")),
            PathBuf::from("/project/@rune")
        );
    }

    #[test]
    fn test_find_root_walks_parent_directories() {
        let base = std::env::temp_dir().join(format!("rune-root-test-{}", std::process::id()));
        let nested = base.join("a/b");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(base.join("a/@rune")).unwrap();
        std::fs::write(base.join("a/@rune/pyvenv.cfg"), "home = /usr/bin\n").unwrap();
        assert_eq!(find_root(&nested), Some(base.join("a")));
    }

    #[test]
    fn test_find_root_returns_none_without_an_environment() {
        let directory = std::env::temp_dir().join(format!("rune-no-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        assert_eq!(find_root(&directory), None);
    }

    #[test]
    fn test_venv_args_target_the_named_environment() {
        assert_eq!(
            venv_args(Path::new("/project")),
            vec!["-m", "venv", "/project/@rune"]
        );
    }

    #[test]
    fn test_venv_args_without_pip_adds_the_flag() {
        assert_eq!(
            venv_args_without_pip(Path::new("/project")),
            vec!["-m", "venv", "--without-pip", "/project/@rune"]
        );
    }

    #[test]
    fn test_parse_shell_accepts_fish() {
        assert_eq!(parse_shell("fish"), Ok(Shell::Fish));
    }

    #[test]
    fn test_parse_shell_accepts_powershell_alias() {
        assert_eq!(parse_shell("pwsh"), Ok(Shell::PowerShell));
    }

    #[test]
    fn test_parse_shell_rejects_unknown_shell() {
        assert!(parse_shell("tcsh").is_err());
    }

    #[test]
    fn test_shell_from_environment_detects_fish() {
        assert_eq!(shell_from_environment(Some("/usr/bin/fish")), Shell::Fish);
    }

    #[test]
    fn test_shell_from_environment_falls_back_without_a_value() {
        let expected = if cfg!(windows) {
            Shell::PowerShell
        } else {
            Shell::Bash
        };
        assert_eq!(shell_from_environment(None), expected);
    }

    #[test]
    fn test_activation_exports_virtual_env() {
        let script = activation(Shell::Bash, Path::new("/project/@rune"));
        assert!(script.contains("VIRTUAL_ENV=/project/@rune"));
    }

    #[test]
    fn test_activation_uses_scripts_on_windows() {
        let script = activation(Shell::PowerShell, Path::new("C:/project/@rune"));
        assert!(script.contains("C:/project/@rune/Scripts"));
    }

    #[test]
    fn test_activation_quotes_a_path_with_spaces() {
        let script = activation(Shell::Bash, Path::new("/tmp/my project/@rune"));
        assert!(script.contains("VIRTUAL_ENV='/tmp/my project/@rune'"));
    }

    #[test]
    fn test_fish_activation_uses_set_gx() {
        let script = activation(Shell::Fish, Path::new("/project/@rune"));
        assert!(script.contains("set -gx VIRTUAL_ENV /project/@rune"));
    }

    #[test]
    fn test_deactivation_removes_the_environment_from_path() {
        let script = deactivation(Shell::Bash, Path::new("/project/@rune"));
        assert!(script.contains("${PATH#'/project/@rune/bin:'}"));
    }

    #[test]
    fn test_deactivation_unsets_the_environment_variable() {
        let script = deactivation(Shell::Bash, Path::new("/project/@rune"));
        assert!(script.contains("unset VIRTUAL_ENV"));
    }

    #[test]
    fn test_deactivation_uses_scripts_on_windows() {
        let script = deactivation(Shell::PowerShell, Path::new("C:/project/@rune"));
        assert!(script.contains("C:/project/@rune/Scripts;"));
    }

    #[test]
    fn test_fish_deactivation_removes_the_first_path_entry() {
        let script = deactivation(Shell::Fish, Path::new("/project/@rune"));
        assert!(script.contains("set -e PATH[1]"));
    }
}
