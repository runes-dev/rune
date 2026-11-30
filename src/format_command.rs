use std::process::Command as ProcessCommand;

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
    fn test_arguments_forward_the_check_flag() {
        assert_eq!(
            arguments(&["main.py".to_string()], true),
            vec!["format", "--check", "main.py"]
        );
    }
}
