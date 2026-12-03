use std::process::Command as ProcessCommand;

pub fn uv(override_value: Option<String>) -> String {
    override_value.unwrap_or_else(|| "uv".to_string())
}

pub fn translate_add_args(values: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(values.len() + 1);
    let mut i = 0;
    while i < values.len() {
        if values[i] == "--dev" {
            out.push("--group".to_string());
            out.push("dev".to_string());
        } else {
            out.push(values[i].clone());
        }
        i += 1;
    }
    out
}

pub fn arguments(command: &str, values: &[String]) -> Vec<String> {
    let mut arguments = vec![command.to_string()];
    let effective = if command == "add" {
        translate_add_args(values)
    } else {
        values.to_vec()
    };
    arguments.extend(effective);
    arguments
}

fn uv_project_environment() -> String {
    std::env::var("UV_PROJECT_ENVIRONMENT").unwrap_or_else(|_| crate::venv::ENV_NAME.to_string())
}

fn is_dev_fetch(command: &str, values: &[String]) -> bool {
    if command == "sync" {
        return values.iter().any(|v| v == "--dev");
    }
    if command == "add" {
        if values.iter().any(|v| v == "--dev") {
            return true;
        }
        let mut i = 0;
        while i < values.len() {
            if values[i] == "--group" {
                if let Some(group) = values.get(i + 1) {
                    if group == "dev" || group == "test" {
                        return true;
                    }
                }
            }
            i += 1;
        }
    }
    false
}

pub fn run(command: &str, values: &[String]) -> Result<(), String> {
    crate::init_command::reject_legacy_rune_toml(std::path::Path::new("."))
        .map_err(|e| format!("rune {command}: {e}"))?;
    if command == "sync" {
        crate::lock_command::verify_if_present()?;
    }
    if is_dev_fetch(command, values) {
        crate::manifest::ensure_dev_fetch_net_allowed(std::path::Path::new("pyproject.toml"))?;
    }
    let uv = uv(std::env::var("RUNE_UV").ok());
    let status = ProcessCommand::new(uv)
        .args(arguments(command, values))
        .env("UV_PROJECT_ENVIRONMENT", uv_project_environment())
        .status()
        .map_err(|error| format!("rune {command}: {error}, install uv or set RUNE_UV"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("rune {command} failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_uv_prefers_the_environment_override() {
        assert_eq!(uv(Some("my-uv".to_string())), "my-uv");
    }

    #[test]
    fn test_uv_uses_the_default_binary() {
        assert_eq!(uv(None), "uv");
    }

    #[test]
    fn test_arguments_forward_the_command_and_packages() {
        assert_eq!(
            arguments("add", &["requests".to_string(), "ruff".to_string()]),
            vec!["add", "requests", "ruff"]
        );
    }

    #[test]
    fn test_arguments_build_a_bare_command() {
        assert_eq!(arguments("sync", &[]), vec!["sync"]);
    }
}
