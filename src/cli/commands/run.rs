use super::super::*;

pub fn run_shorthand(options: &RunOptions) -> Result<ExitCode, String> {
    if options.watch {
        return watch_mode(options);
    }
    if options.path.exists() || has_run_flags(options) {
        return run_file(options);
    }
    let directory = std::env::current_dir().map_err(|error| error.to_string())?;
    let Some(manifest_path) = manifest::find_project_manifest(&directory) else {
        return run_file(options);
    };
    let scripts = manifest::load_scripts(&manifest_path)?;
    let Some(name) = options.path.to_str() else {
        return run_file(options);
    };
    if scripts.contains_key(name) {
        return crate::project::tasks::run(Some(name), &options.program_arguments);
    }
    run_file(options)
}

pub fn has_run_flags(options: &RunOptions) -> bool {
    options.fallback || options.cpython || options.no_cache || options.emit_ir
}

pub fn run_file(options: &RunOptions) -> Result<ExitCode, String> {
    let source = std::fs::read_to_string(&options.path).map_err(|error| error.to_string())?;
    let extracted = crate::core::template::extract(&source);
    let has_elements = !extracted.templates.is_empty();
    if options.emit_ir {
        if has_elements {
            if let Ok(items) = parser::parse(&source) {
                if crate::core::syntax::ast::needs_interpreter(&items) {
                    for nodes in &extracted.templates {
                        println!("{}", crate::core::element::JsonRenderer.render(nodes));
                    }
                    return Ok(ExitCode::SUCCESS);
                }
            }
        }
        return match parser::parse(&source) {
            Ok(items) => match crate::engine::native::try_emit_ir(&items) {
                Some(ir) => {
                    println!("{ir}");
                    Ok(ExitCode::SUCCESS)
                }
                None => Err("rune: this source runs in the interpreter".to_string()),
            },
            Err(_) => run_with_cpython(&options.path, &options.program_arguments),
        };
    }
    if options.cpython || (!has_elements && crate::project::python::defines_main(&source)) {
        return run_with_cpython(&options.path, &options.program_arguments);
    }
    if options.fallback {
        return fallback(&options.path, &source, &options.program_arguments);
    }
    if let Ok(items) = parser::parse(&source) {
        if crate::core::syntax::ast::needs_interpreter(&items) {
            return fallback(&options.path, &source, &options.program_arguments);
        }
    }
    compiled(options, &source)
}

pub fn fallback(path: &PathBuf, source: &str, arguments: &[String]) -> Result<ExitCode, String> {
    let items = match parser::parse(source) {
        Ok(items) => items,
        Err(_) => return run_with_cpython(path, arguments),
    };
    let mut interpreter = interp::Interpreter::default();
    let lines = match interpreter.run(&items) {
        Ok(lines) => lines,
        Err(_) => return run_with_cpython(path, arguments),
    };
    let color = std::io::IsTerminal::is_terminal(&std::io::stdout());
    let theme = crate::helpers::text::highlight::Theme::DARK;
    for line in lines {
        if color {
            print_line(&crate::helpers::text::highlight::highlight(&line, &theme));
        } else {
            print_line(&line);
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Prints one program line. CPython writes CRLF in text mode on Windows
/// and Rust writes LF, so add the CR explicitly there.
pub fn print_line(line: &str) {
    if cfg!(windows) {
        print!("{line}\r\n");
    } else {
        println!("{line}");
    }
}

pub fn compiled(options: &RunOptions, source: &str) -> Result<ExitCode, String> {
    let runtime_version = crate::helpers::runtime::cache_version();
    let build = match crate::engine::native::build::build(
        source,
        &cache::user_cache_dir(),
        options.no_cache,
        &runtime_version,
    ) {
        Ok(build) => build,
        Err(_) => return run_with_cpython(&options.path, &options.program_arguments),
    };
    let mut command = ProcessCommand::new(&build.binary);
    command.args(&options.program_arguments);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        Err(error.to_string())
    }
    #[cfg(not(unix))]
    {
        let status = command.status().map_err(|error| error.to_string())?;
        Ok(exit_code_from_status(status))
    }
}

pub fn run_with_cpython(path: &PathBuf, arguments: &[String]) -> Result<ExitCode, String> {
    #[cfg(feature = "python-bridge")]
    if let Some(code) = bridge_exit(path, arguments)? {
        return Ok(code);
    }
    let runtime = crate::helpers::runtime::resolve()?;
    crate::helpers::runtime::warn_fallback(&runtime);
    let mut command = if runtime.origin == crate::helpers::runtime::Origin::Project {
        crate::helpers::cache::python::project_command(&runtime.path)
    } else {
        crate::helpers::cache::python::command(&runtime.path)
    };
    let source = std::fs::read_to_string(path).unwrap_or_default();
    if crate::project::python::defines_main(&source) {
        command
            .arg("-c")
            .arg(crate::project::python::CPYTHON_RUNNER)
            .arg(path)
            .args(arguments);
    } else {
        command.arg(path).args(arguments);
    }
    let status = command.status().map_err(|error| error.to_string())?;
    Ok(exit_code_from_status(status))
}

#[cfg(feature = "python-bridge")]
pub fn bridge_exit(path: &PathBuf, arguments: &[String]) -> Result<Option<ExitCode>, String> {
    let overridden = std::env::var("RUNE_PYTHON")
        .ok()
        .is_some_and(|value| !value.trim().is_empty());
    if overridden {
        return Ok(None);
    }
    let Some(python) = crate::helpers::runtime::embedded_runtime() else {
        return Ok(None);
    };
    let bridge = crate::engine::cpython::bridge::Bridge::new(python)?;
    let code = bridge.run_source(path, arguments)?;
    Ok(Some(ExitCode::from(code as u8)))
}

pub fn run_python(arguments: &[String]) -> Result<ExitCode, String> {
    let runtime = crate::helpers::runtime::resolve()?;
    crate::helpers::runtime::warn_fallback(&runtime);
    if arguments.is_empty() {
        println!("{}", runtime.path.display());
        return Ok(ExitCode::SUCCESS);
    }
    let status = crate::helpers::cache::python::command(&runtime.path)
        .args(arguments)
        .status()
        .map_err(|error| error.to_string())?;
    Ok(exit_code_from_status(status))
}

pub fn exit_code_from_status(status: std::process::ExitStatus) -> ExitCode {
    if status.success() {
        return ExitCode::SUCCESS;
    }
    let code = status.code().unwrap_or(1);
    let code = u8::try_from(code).unwrap_or(1);
    ExitCode::from(code)
}
