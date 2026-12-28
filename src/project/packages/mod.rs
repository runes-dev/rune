use std::path::PathBuf;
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
    std::env::var("UV_PROJECT_ENVIRONMENT")
        .unwrap_or_else(|_| crate::helpers::paths::venv::ENV_NAME.to_string())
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
    run_package(command, values, false)
}

pub fn run_add(values: &[String], global: bool) -> Result<(), String> {
    run_package("add", values, global)
}

pub fn global_arguments(values: &[String]) -> Vec<String> {
    let mut out = vec![
        "pip".to_string(),
        "install".to_string(),
        "--system".to_string(),
    ];
    out.extend(values.iter().cloned());
    out
}

fn run_package(command: &str, values: &[String], global: bool) -> Result<(), String> {
    if command == "sync" {
        crate::project::lock::verify_if_present()?;
    }
    if is_dev_fetch(command, values) {
        crate::project::manifest::ensure_dev_fetch_net_allowed(std::path::Path::new(
            "pyproject.toml",
        ))?;
    }
    let uv = uv(std::env::var("RUNE_UV").ok());
    let mut process = ProcessCommand::new(uv);
    if global {
        process
            .args(global_arguments(values))
            .env_remove("UV_PROJECT_ENVIRONMENT");
    } else {
        let root = package_project_root()?;
        if command == "add" {
            create_at_rune(&root)?;
        }
        let project_environment = if command == "add" {
            crate::helpers::paths::venv::environment_dir(&root)
                .to_string_lossy()
                .into_owned()
        } else {
            uv_project_environment()
        };
        let command_arguments = arguments(command, values);
        process
            .args(command_arguments)
            .env("UV_PROJECT_ENVIRONMENT", project_environment);
    }
    let status = process
        .status()
        .map_err(|error| format!("rune {command}: {error}, install uv or set RUNE_UV"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("rune {command} failed"))
    }
}

fn package_project_root() -> Result<PathBuf, String> {
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    if let Some(manifest) = crate::helpers::paths::project::find_project_manifest(&directory) {
        return Ok(manifest
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| directory.clone()));
    }
    if let Some(root) = crate::helpers::paths::venv::find_root(&directory) {
        return Ok(root);
    }
    Ok(directory)
}

fn create_at_rune(root: &std::path::Path) -> Result<(), String> {
    let environment = crate::helpers::paths::venv::environment_dir(root);
    if environment.join("pyvenv.cfg").is_file() {
        return Ok(());
    }
    crate::helpers::paths::venv::create(root)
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
