pub mod ast;
#[cfg(feature = "python-bridge")]
pub mod bridge;
pub mod build_command;
pub mod cache;
pub mod check_command;
pub mod cli;
pub mod codegen;
pub mod element;
pub mod format_command;
pub mod hardware;
pub mod init_command;
pub mod interp;
pub mod lexer;
pub mod lock_command;
pub mod manifest;
#[cfg(target_os = "linux")]
pub mod memfd;
pub mod new_command;
pub mod object;
pub mod package_command;
pub mod parser;
pub mod prompt;
pub mod python_cache;
pub mod python_main;
pub mod rounding;
pub mod runtime;
pub mod search_command;
pub mod serve_command;
pub mod task_command;
pub mod template;
pub mod test_command;
pub mod tui;
pub mod upgrade_command;
pub mod venv;
pub mod watch;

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
