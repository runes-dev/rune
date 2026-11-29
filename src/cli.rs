use crate::{cache, interp, parser, prompt, venv};
use std::path::PathBuf;
use std::process::Command as ProcessCommand;
use std::time::Instant;

#[derive(Debug, PartialEq)]
enum Command {
    Run(RunOptions),
    Venv(VenvAction),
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
    no_cache: bool,
    emit_ir: bool,
}

pub fn run(args: impl Iterator<Item = String>) -> Result<(), String> {
    match parse(args)? {
        Command::Run(options) => run_file(&options),
        Command::Venv(VenvAction::Create) => create_venv(),
        Command::Venv(VenvAction::Active(shell)) => activate(shell),
        Command::Venv(VenvAction::Desactive(shell)) => desactivate(shell),
    }
}

fn parse(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut arguments = args;
    let first = arguments.next().ok_or(usage())?;
    match first.as_str() {
        "venv" => parse_venv(arguments),
        "activate" => Err("rune activate was removed, use rune venv --active".to_string()),
        value => parse_run(value, arguments),
    }
}

fn parse_venv(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let flags = parse_venv_flags(args)?;
    if flags.active && flags.desactive {
        return Err("rune venv: choose --active or --desactive".to_string());
    }
    let action = if flags.active {
        VenvAction::Active(flags.shell)
    } else if flags.desactive {
        VenvAction::Desactive(flags.shell)
    } else {
        VenvAction::Create
    };
    Ok(Command::Venv(action))
}

fn parse_venv_flags(args: impl Iterator<Item = String>) -> Result<VenvFlags, String> {
    let mut flags = VenvFlags {
        active: false,
        desactive: false,
        shell: venv::Shell::Bash,
    };
    let mut arguments = args;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--active" => flags.active = true,
            "--desactive" => flags.desactive = true,
            "--shell" => {
                let value = arguments.next().ok_or("rune venv: --shell needs a value")?;
                flags.shell = venv::parse_shell(&value)?;
            }
            value => return Err(format!("unknown flag: {value}")),
        }
    }
    Ok(flags)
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
    "usage: rune <file.py> [flags] | rune venv [--active|--desactive] [--shell name]".to_string()
}

fn create_venv() -> Result<(), String> {
    let root = std::env::current_dir().map_err(|error| error.to_string())?;
    venv::create(&root)?;
    println!("created {}", venv::ENV_NAME);
    if ask_to_activate()? {
        let shell = venv::shell_from_environment(std::env::var("SHELL").ok().as_deref());
        let directory = venv::environment_dir(&root);
        println!("{}", venv::activation(shell, &directory));
    }
    Ok(())
}

fn ask_to_activate() -> Result<bool, String> {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    prompt::ask("Activate @rune now? [y/N] ", &mut input, &mut output)
        .map_err(|error| error.to_string())
}

fn activate(shell: venv::Shell) -> Result<(), String> {
    let directory = venv_directory()?;
    println!("{}", venv::activation(shell, &directory));
    Ok(())
}

fn desactivate(shell: venv::Shell) -> Result<(), String> {
    let directory = venv_directory()?;
    println!("{}", venv::deactivation(shell, &directory));
    Ok(())
}

fn venv_directory() -> Result<PathBuf, String> {
    let start = std::env::current_dir().map_err(|error| error.to_string())?;
    let root = venv::find_root(&start).ok_or("no @rune environment found")?;
    let directory = venv::environment_dir(&root);
    if !directory.join("pyvenv.cfg").is_file() {
        return Err("@rune environment is incomplete".to_string());
    }
    Ok(directory)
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
        assert!(matches!(
            command(&["venv"]),
            Ok(Command::Venv(VenvAction::Create))
        ));
    }

    #[test]
    fn test_parse_venv_accepts_active() {
        assert!(matches!(
            command(&["venv", "--active"]),
            Ok(Command::Venv(VenvAction::Active(venv::Shell::Bash)))
        ));
    }

    #[test]
    fn test_parse_venv_active_accepts_a_shell_before_the_flag() {
        assert!(matches!(
            command(&["venv", "--shell", "fish", "--active"]),
            Ok(Command::Venv(VenvAction::Active(venv::Shell::Fish)))
        ));
    }

    #[test]
    fn test_parse_venv_active_rejects_an_unknown_shell() {
        assert!(command(&["venv", "--active", "--shell", "tcsh"]).is_err());
    }

    #[test]
    fn test_parse_venv_accepts_desactive() {
        assert!(matches!(
            command(&["venv", "--desactive"]),
            Ok(Command::Venv(VenvAction::Desactive(venv::Shell::Bash)))
        ));
    }

    #[test]
    fn test_parse_venv_rejects_both_script_flags() {
        assert!(command(&["venv", "--active", "--desactive"]).is_err());
    }

    #[test]
    fn test_parse_rejects_the_removed_activate_command() {
        let error = command(&["activate"]).unwrap_err();
        assert!(error.contains("rune venv --active"));
    }
}
