pub mod ast;
pub mod build_command;
pub mod cache;
pub mod check_command;
pub mod cli;
pub mod codegen;
pub mod format_command;
pub mod init_command;
pub mod interp;
pub mod lexer;
pub mod lock_command;
pub mod manifest;
pub mod package_command;
pub mod parser;
pub mod prompt;
pub mod search_command;
pub mod serve_command;
pub mod test_command;
pub mod tui;
pub mod venv;
pub mod watch;

use std::process::ExitCode;

pub fn exit(result: Result<ExitCode, String>) -> ExitCode {
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("rune: {error}");
            ExitCode::FAILURE
        }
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
}
