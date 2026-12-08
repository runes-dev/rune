use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;

pub const PREFIX_ENV: &str = "PYTHONPYCACHEPREFIX";

pub fn directory() -> PathBuf {
    crate::cache::user_cache_dir().join("pycache")
}

pub fn command(interpreter: impl AsRef<OsStr>) -> Command {
    let inherited = std::env::var_os(PREFIX_ENV);
    let mut command = Command::new(interpreter);
    if use_default_prefix(inherited.as_deref()) {
        command.env(PREFIX_ENV, directory());
    }
    command
}

pub fn use_default_prefix(inherited: Option<&OsStr>) -> bool {
    match inherited {
        Some(value) if !value.is_empty() => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_directory_is_under_the_rune_user_cache() {
        assert_eq!(directory(), crate::cache::user_cache_dir().join("pycache"));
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
}
