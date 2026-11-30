pub mod ast;
pub mod cache;
pub mod check_command;
pub mod cli;
pub mod codegen;
pub mod format_command;
pub mod init_command;
pub mod interp;
pub mod lexer;
pub mod lock_command;
pub mod package_command;
pub mod parser;
pub mod prompt;
pub mod search_command;
pub mod serve_command;
pub mod test_command;
pub mod venv;
pub mod watch;

use std::process::ExitCode;

pub fn exit(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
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
        assert_eq!(exit(Ok(())), ExitCode::SUCCESS);
    }
}
