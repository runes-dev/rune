pub mod cli {
    pub mod commands;
    mod options;
    pub mod serve;
    #[cfg(test)]
    mod tests;
    pub mod watch;

    pub use crate::cli::commands::{build, check, format, init, new, search, test};
    pub use crate::core::element::Renderer;
    use crate::core::syntax::parser;
    use crate::engine::interp;
    use crate::helpers::{cache, paths::venv, process, runtime, text::prompt};
    use crate::project::{lock, manifest, packages, tasks, upgrade};
    pub use std::path::{Path, PathBuf};
    pub use std::process::{Command as ProcessCommand, ExitCode};
    pub use std::thread;
    pub use std::time::Duration;

    #[derive(Debug, PartialEq)]
    enum Command {
        Run(RunOptions),
        Shorthand(RunOptions),
        Task(TaskOptions),
        Build(PathBuf),
        Init(Option<String>),
        New(Option<String>),
        Test(Option<PathBuf>),
        Check(CheckOptions),
        Format(FormatOptions),
        Package(PackageOptions),
        Lock(bool),
        Search(String),
        Serve(ServeOptions),
        Venv(VenvAction),
        Upgrade,
        Python(Vec<String>),
        Help,
        Version,
    }

    #[derive(Debug, PartialEq)]
    struct TaskOptions {
        name: Option<String>,
        arguments: Vec<String>,
    }

    #[derive(Debug, PartialEq)]
    struct PackageOptions {
        command: &'static str,
        arguments: Vec<String>,
        global: bool,
    }

    #[derive(Debug, PartialEq)]
    struct ServeOptions {
        path: PathBuf,
        host: String,
        port: u16,
        watch: bool,
        fallback: bool,
    }

    #[derive(Debug, PartialEq)]
    struct CheckOptions {
        paths: Vec<PathBuf>,
        strict: bool,
    }

    #[derive(Debug, PartialEq)]
    struct FormatOptions {
        paths: Vec<String>,
        check: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum VenvAction {
        Create,
        Active(venv::Shell),
        Desactive(venv::Shell),
    }

    struct VenvFlags {
        active: bool,
        desactive: bool,
        shell: venv::Shell,
    }

    #[derive(Debug, PartialEq)]
    struct RunOptions {
        path: PathBuf,
        fallback: bool,
        cpython: bool,
        no_cache: bool,
        emit_ir: bool,
        watch: bool,
        program_arguments: Vec<String>,
    }

    pub fn run(args: impl Iterator<Item = String>) -> Result<ExitCode, String> {
        let command = parse(args)?;
        if is_project_command(&command) {
            manifest::reject_legacy_manifest(Path::new("."))?;
        }
        match command {
            Command::Run(options) if options.watch => watch_mode(&options),
            Command::Run(options) => run_file(&options),
            Command::Shorthand(options) => run_shorthand(&options),
            Command::Task(options) => {
                crate::project::tasks::run(options.name.as_deref(), &options.arguments)
            }
            Command::Build(path) => ok(crate::cli::commands::build::run(&path)),
            Command::Init(name) => ok(crate::cli::commands::init::run(name)),
            Command::New(name) => ok(crate::cli::commands::new::run(name)),
            Command::Test(directory) => ok(crate::cli::commands::test::run(directory.as_deref())),
            Command::Check(options) => ok(crate::cli::commands::check::run(
                options.strict,
                &options.paths,
            )),
            Command::Format(options) => ok(crate::cli::commands::format::run(
                &options.paths,
                options.check,
            )),
            Command::Package(options) if options.command == "add" => ok(
                crate::project::packages::run_add(&options.arguments, options.global),
            ),
            Command::Package(options) => ok(crate::project::packages::run(
                options.command,
                &options.arguments,
            )),
            Command::Lock(check) => ok(crate::project::lock::run(check)),
            Command::Search(query) => ok(crate::cli::commands::search::run(&query)),
            Command::Serve(options) if options.watch => watch_serve(&options),
            Command::Serve(options) => ok(crate::cli::serve::run(
                &options.path,
                &options.host,
                options.port,
                options.fallback,
            )),
            Command::Venv(VenvAction::Create) => ok(create_venv()),
            Command::Venv(VenvAction::Active(shell)) => ok(activate(shell)),
            Command::Venv(VenvAction::Desactive(shell)) => ok(desactivate(shell)),
            Command::Upgrade => ok(crate::project::upgrade::run()),
            Command::Python(arguments) => run_python(&arguments),
            Command::Help => {
                println!("{}", usage());
                Ok(ExitCode::SUCCESS)
            }
            Command::Version => {
                println!("rune {}", env!("CARGO_PKG_VERSION"));
                Ok(ExitCode::SUCCESS)
            }
        }
    }

    pub fn run_rx(args: impl Iterator<Item = String>) -> Result<ExitCode, String> {
        let args: Vec<String> = args.collect();
        if let Some(tool) = args.first() {
            if let Some(version) = tool_version(tool)? {
                return run_pinned_tool(tool, &version, &args[1..]);
            }
        }
        run(args.into_iter())
    }

    fn tool_version(tool: &str) -> Result<Option<String>, String> {
        let path = Path::new("pyproject.toml");
        if !path.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
        let doc: toml_edit::DocumentMut = text
            .parse()
            .map_err(|error: toml_edit::TomlError| error.to_string())?;
        let Some(version) = doc
            .get("tool")
            .and_then(|t| t.get("rune"))
            .and_then(|r| r.get("tools"))
            .and_then(|tools| tools.get(tool))
        else {
            return Ok(None);
        };
        if let Some(v) = version.as_str() {
            return Ok(Some(v.to_string()));
        }
        if let Some(v) = version.get("version").and_then(|v| v.as_str()) {
            return Ok(Some(v.to_string()));
        }
        Ok(None)
    }

    fn run_pinned_tool(tool: &str, version: &str, args: &[String]) -> Result<ExitCode, String> {
        manifest::reject_legacy_manifest(Path::new("."))?;
        crate::project::lock::verify_if_present()?;
        let uvx = std::env::var("RUNE_UVX").unwrap_or_else(|_| "uvx".to_string());
        let mut command = ProcessCommand::new(uvx);
        command.arg(format!("{tool}=={version}"));
        command.args(args);
        let status = command.status().map_err(|error| error.to_string())?;
        Ok(exit_code_from_status(status))
    }

    fn ok(result: Result<(), String>) -> Result<ExitCode, String> {
        result.map(|()| ExitCode::SUCCESS)
    }

    fn is_project_command(command: &Command) -> bool {
        matches!(
            command,
            Command::Run(_)
                | Command::Shorthand(_)
                | Command::Task(_)
                | Command::Build(_)
                | Command::Init(_)
                | Command::New(_)
                | Command::Test(_)
                | Command::Check(_)
                | Command::Format(_)
                | Command::Package(_)
                | Command::Lock(_)
                | Command::Serve(_)
                | Command::Venv(_)
        )
    }

    pub use crate::core::element::TextRenderer;
    pub use crate::helpers::process::{stop, wait_for_change, POLL};
    pub use commands::run::{exit_code_from_status, run_file, run_python, run_shorthand};
    pub use commands::venv::{activate, create_venv, desactivate};
    pub use options::{parse, usage};
    pub use watch::{child_arguments, watch_mode, watch_serve};
}

pub mod core {
    pub mod element;
    pub mod syntax;
    pub mod template;
}

pub mod engine {
    pub mod cpython;
    pub mod interp;
    pub mod native;
}

pub mod helpers {
    pub mod cache;
    pub mod paths;
    pub mod process;
    pub mod runtime;
    pub mod text;
}

pub mod project {
    pub mod lock;
    pub mod manifest;
    pub mod packages;
    pub mod python;
    pub mod tasks;
    pub mod upgrade;
}

pub use cli::commands::test as test_command;
pub use helpers::paths::venv;
pub use helpers::runtime;
pub use project::lock as lock_command;

use std::process::ExitCode;

pub fn exit(result: Result<ExitCode, String>) -> ExitCode {
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{}", error_line(&error));
            ExitCode::FAILURE
        }
    }
}

fn error_line(error: &str) -> String {
    if error.starts_with("rune ") {
        error.to_string()
    } else {
        format!("rune: {error}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exit_success() {
        assert_eq!(exit(Ok(ExitCode::SUCCESS)), ExitCode::SUCCESS);
    }

    #[test]
    fn test_exit_propagates_a_code() {
        assert_eq!(exit(Ok(ExitCode::from(7))), ExitCode::from(7));
    }

    #[test]
    fn test_error_line_adds_the_rune_prefix() {
        assert_eq!(error_line("plain"), "rune: plain");
    }

    #[test]
    fn test_error_line_keeps_a_command_prefix() {
        assert_eq!(error_line("rune build: failed"), "rune build: failed");
    }
}
