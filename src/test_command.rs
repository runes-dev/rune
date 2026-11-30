use std::path::Path;
use std::process::Command as ProcessCommand;

pub fn interpreter(override_value: Option<String>) -> String {
    override_value.unwrap_or_else(|| {
        if cfg!(windows) {
            "python".to_string()
        } else {
            "python3".to_string()
        }
    })
}

pub fn arguments(directory: Option<&Path>) -> Vec<String> {
    let mut arguments = vec![
        "-m".to_string(),
        "unittest".to_string(),
        "discover".to_string(),
    ];
    if let Some(path) = directory {
        arguments.push("-s".to_string());
        arguments.push(path.to_string_lossy().into_owned());
    }
    arguments
}

pub fn run(directory: Option<&Path>) -> Result<(), String> {
    let interpreter = interpreter(std::env::var("RUNE_PYTHON").ok());
    let status = ProcessCommand::new(interpreter)
        .args(arguments(directory))
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("tests failed".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_interpreter_prefers_the_environment_override() {
        assert_eq!(interpreter(Some("py".to_string())), "py");
    }

    #[test]
    fn test_interpreter_uses_the_platform_default() {
        let expected = if cfg!(windows) { "python" } else { "python3" };
        assert_eq!(interpreter(None), expected);
    }

    #[test]
    fn test_arguments_discover_from_the_current_directory() {
        assert_eq!(arguments(None), vec!["-m", "unittest", "discover"]);
    }

    #[test]
    fn test_arguments_discover_from_a_given_directory() {
        assert_eq!(
            arguments(Some(Path::new("tests/unit"))),
            vec!["-m", "unittest", "discover", "-s", "tests/unit"]
        );
    }
}
