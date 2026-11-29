use crate::{cache, interp, parser, venv};
use std::path::PathBuf;
use std::process::Command as ProcessCommand;
use std::time::Instant;

enum Command {
    Run(RunOptions),
    Venv,
    Activate(venv::Shell),
}

struct RunOptions {
    path: PathBuf,
    fallback: bool,
    no_cache: bool,
    emit_ir: bool,
}

pub fn run(args: impl Iterator<Item = String>) -> Result<(), String> {
    match parse(args)? {
        Command::Run(options) => run_file(&options),
        Command::Venv => create_venv(),
        Command::Activate(shell) => activate(shell),
    }
}

fn parse(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut arguments = args;
    let first = arguments.next().ok_or(usage())?;
    match first.as_str() {
        "venv" => Ok(Command::Venv),
        "activate" => parse_activate(arguments),
        value => parse_run(value, arguments),
    }
}

fn parse_activate(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut shell = venv::Shell::Bash;
    let mut arguments = args;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--shell" => {
                let value = arguments
                    .next()
                    .ok_or("rune activate: --shell needs a value")?;
                shell = venv::parse_shell(&value)?;
            }
            value => return Err(format!("unknown flag: {value}")),
        }
    }
    Ok(Command::Activate(shell))
}

fn parse_run(first: &str, args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut path = Some(PathBuf::from(first));
    let mut fallback = false;
    let mut no_cache = false;
    let mut emit_ir = false;
    for argument in args {
        match argument.as_str() {
            "--fallback" => fallback = true,
            "--no-cache" => no_cache = true,
            "--emit-ir" => emit_ir = true,
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value => return Err(format!("unexpected argument: {value}")),
        }
    }
    Ok(Command::Run(RunOptions {
        path: path.take().ok_or(usage())?,
        fallback,
        no_cache,
        emit_ir,
    }))
}

fn usage() -> String {
    "usage: rune <file.py> [flags] | rune venv | rune activate [--shell name]".to_string()
}

fn create_venv() -> Result<(), String> {
    let root = std::env::current_dir().map_err(|error| error.to_string())?;
    venv::create(&root)?;
    println!("created {}", venv::ENV_NAME);
    Ok(())
}

fn activate(shell: venv::Shell) -> Result<(), String> {
    let start = std::env::current_dir().map_err(|error| error.to_string())?;
    let root = venv::find_root(&start).ok_or("no @rune environment found")?;
    let directory = venv::environment_dir(&root);
    if !directory.join("pyvenv.cfg").is_file() {
        return Err("@rune environment is incomplete".to_string());
    }
    println!("{}", venv::activation(shell, &directory));
    Ok(())
}

fn run_file(options: &RunOptions) -> Result<(), String> {
    let source = std::fs::read_to_string(&options.path).map_err(|error| error.to_string())?;
    if options.emit_ir {
        let items = parser::parse(&source)?;
        println!("{}", crate::codegen::emit_ir(&items));
        return Ok(());
    }
    if options.fallback {
        return fallback(&source);
    }
    compiled(options, &source)
}

fn fallback(source: &str) -> Result<(), String> {
    let start = Instant::now();
    let items = parser::parse(source)?;
    let mut interpreter = interp::Interpreter::default();
    let lines = interpreter.run(&items)?;
    eprintln!("fallback: {}", elapsed(start));
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

fn compiled(options: &RunOptions, source: &str) -> Result<(), String> {
    let start = Instant::now();
    let build = cache::build(source, &cache::user_cache_dir(), options.no_cache)?;
    eprintln!("compile: {}", elapsed(start));
    eprintln!("cache: {}", if build.from_cache { "hit" } else { "miss" });
    let start = Instant::now();
    let status = ProcessCommand::new(&build.binary)
        .status()
        .map_err(|error| error.to_string())?;
    eprintln!("run: {}", elapsed(start));
    if !status.success() {
        return Err(format!("program exited with {status}"));
    }
    Ok(())
}

fn elapsed(start: Instant) -> String {
    format!("{:.3} ms", start.elapsed().as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(arguments: &[&str]) -> Result<Command, String> {
        parse(arguments.iter().map(|value| value.to_string()))
    }

    #[test]
    fn test_parse_run_accepts_the_source_path() {
        let Command::Run(options) = command(&["examples/fib.py"]).unwrap() else {
            panic!("expected a run command");
        };
        assert_eq!(options.path, PathBuf::from("examples/fib.py"));
    }

    #[test]
    fn test_parse_run_accepts_the_fallback_flag() {
        let Command::Run(options) = command(&["fib.py", "--fallback"]).unwrap() else {
            panic!("expected a run command");
        };
        assert!(options.fallback);
    }

    #[test]
    fn test_parse_run_rejects_an_unknown_flag() {
        assert!(command(&["fib.py", "--jit"]).is_err());
    }

    #[test]
    fn test_parse_run_requires_a_source_path() {
        assert!(command(&[]).is_err());
    }

    #[test]
    fn test_parse_accepts_venv() {
        assert!(matches!(command(&["venv"]), Ok(Command::Venv)));
    }

    #[test]
    fn test_parse_accepts_activate() {
        assert!(matches!(
            command(&["activate"]),
            Ok(Command::Activate(crate::venv::Shell::Bash))
        ));
    }

    #[test]
    fn test_parse_activate_accepts_a_shell() {
        assert!(matches!(
            command(&["activate", "--shell", "fish"]),
            Ok(Command::Activate(crate::venv::Shell::Fish))
        ));
    }

    #[test]
    fn test_parse_activate_rejects_an_unknown_shell() {
        assert!(command(&["activate", "--shell", "tcsh"]).is_err());
    }
}
