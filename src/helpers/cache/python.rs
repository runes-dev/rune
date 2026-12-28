use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;

pub const PREFIX_ENV: &str = "PYTHONPYCACHEPREFIX";

pub fn directory() -> PathBuf {
    crate::helpers::cache::user_cache_dir().join("pycache")
}

pub fn command(interpreter: impl AsRef<OsStr>) -> Command {
    let inherited = std::env::var_os(PREFIX_ENV);
    let mut command = Command::new(interpreter);
    if use_default_prefix(inherited.as_deref()) {
        command.env(PREFIX_ENV, directory());
    }
    command
}

pub fn project_command(interpreter: impl AsRef<OsStr>) -> Command {
    let mut command = command(interpreter);
    command.env_remove("PYTHONHOME");
    command
}

pub fn use_default_prefix(inherited: Option<&OsStr>) -> bool {
    !matches!(inherited, Some(value) if !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_directory_is_under_the_rune_user_cache() {
        assert_eq!(
            directory(),
            crate::helpers::cache::user_cache_dir().join("pycache")
        );
    }

    #[test]
    fn test_use_default_prefix_when_no_prefix_is_inherited() {
        assert!(use_default_prefix(None));
    }

    #[test]
    fn test_use_default_prefix_when_the_inherited_prefix_is_empty() {
        assert!(use_default_prefix(Some(OsStr::new(""))));
    }

    #[test]
    fn test_keep_an_inherited_prefix() {
        assert!(!use_default_prefix(Some(OsStr::new("elsewhere"))));
    }

    #[test]
    fn test_project_command_removes_inherited_python_home() {
        let command = project_command("python");
        assert!(command
            .get_envs()
            .any(|(key, value)| key == OsStr::new("PYTHONHOME") && value.is_none()));
    }
}
