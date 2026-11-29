mod ast;
mod cache;
mod cli;
mod codegen;
mod interp;
mod lexer;
mod parser;
mod prompt;
mod venv;

use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::run(std::env::args().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rune: {error}");
            ExitCode::FAILURE
        }
    }
}
