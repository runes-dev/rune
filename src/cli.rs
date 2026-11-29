use crate::{cache, interp, parser};
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

struct Options {
    path: PathBuf,
    fallback: bool,
    no_cache: bool,
    emit_ir: bool,
}

pub fn run(args: impl Iterator<Item = String>) -> Result<(), String> {
    let options = parse(args)?;
    let source = std::fs::read_to_string(&options.path).map_err(|error| error.to_string())?;
    if options.emit_ir {
        let items = parser::parse(&source)?;
        println!("{}", crate::codegen::emit_ir(&items));
        return Ok(());
    }
    if options.fallback {
        return fallback(&source);
    }
    compiled(&options, &source)
}

fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut path = None;
    let mut fallback = false;
    let mut no_cache = false;
    let mut emit_ir = false;
    for argument in args {
        match argument.as_str() {
            "--fallback" => fallback = true,
            "--no-cache" => no_cache = true,
            "--emit-ir" => emit_ir = true,
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value => path = Some(PathBuf::from(value)),
        }
    }
    Ok(Options {
        path: path.ok_or("usage: rune <file.py> [--fallback] [--no-cache] [--emit-ir]")?,
        fallback,
        no_cache,
        emit_ir,
    })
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

fn compiled(options: &Options, source: &str) -> Result<(), String> {
    let start = Instant::now();
    let build = cache::build(source, &cache::user_cache_dir(), options.no_cache)?;
    eprintln!("compile: {}", elapsed(start));
    eprintln!("cache: {}", if build.from_cache { "hit" } else { "miss" });
    let start = Instant::now();
    let status = Command::new(&build.binary)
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

    fn options(arguments: &[&str]) -> Result<Options, String> {
        parse(arguments.iter().map(|value| value.to_string()))
    }

    #[test]
    fn test_parse_accepts_the_source_path() {
        let parsed = options(&["examples/fib.py"]).unwrap();
        assert_eq!(parsed.path, PathBuf::from("examples/fib.py"));
    }

    #[test]
    fn test_parse_accepts_the_fallback_flag() {
        assert!(options(&["fib.py", "--fallback"]).unwrap().fallback);
    }

    #[test]
    fn test_parse_rejects_an_unknown_flag() {
        assert!(options(&["fib.py", "--jit"]).is_err());
    }

    #[test]
    fn test_parse_requires_a_source_path() {
        assert!(options(&[]).is_err());
    }
}
