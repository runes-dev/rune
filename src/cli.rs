use crate::element::Renderer;
use crate::{
    build_command, cache, check_command, format_command, init_command, interp, lock_command,
    manifest, new_command, package_command, parser, prompt, search_command, serve_command,
    task_command, test_command, upgrade_command, venv, watch,
};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, ExitCode};
use std::thread;
use std::time::Duration;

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
        Command::Task(options) => task_command::run(options.name.as_deref(), &options.arguments),
        Command::Build(path) => ok(build_command::run(&path)),
        Command::Init(name) => ok(init_command::run(name)),
        Command::New(name) => ok(new_command::run(name)),
        Command::Test(directory) => ok(test_command::run(directory.as_deref())),
        Command::Check(options) => ok(check_command::run(options.strict, &options.paths)),
        Command::Format(options) => ok(format_command::run(&options.paths, options.check)),
        Command::Package(options) if options.command == "add" => {
            ok(package_command::run_add(&options.arguments, options.global))
        }
        Command::Package(options) => ok(package_command::run(options.command, &options.arguments)),
        Command::Lock(check) => ok(lock_command::run(check)),
        Command::Search(query) => ok(search_command::run(&query)),
        Command::Serve(options) if options.watch => watch_serve(&options),
        Command::Serve(options) => ok(serve_command::run(
            &options.path,
            &options.host,
            options.port,
            options.fallback,
        )),
        Command::Venv(VenvAction::Create) => ok(create_venv()),
        Command::Venv(VenvAction::Active(shell)) => ok(activate(shell)),
        Command::Venv(VenvAction::Desactive(shell)) => ok(desactivate(shell)),
        Command::Upgrade => ok(upgrade_command::run()),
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
    crate::lock_command::verify_if_present()?;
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

fn parse(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let arguments: Vec<String> = args.collect();
    let Some(first) = arguments.first() else {
        return Ok(Command::Help);
    };
    match first.as_str() {
        "help" | "--help" | "-h" => Ok(Command::Help),
        "version" | "--version" | "-V" => Ok(Command::Version),
        "run" => parse_run(arguments.into_iter().skip(1).collect()),
        "task" => parse_task(arguments.into_iter().skip(1)),
        "build" => parse_build(arguments.into_iter().skip(1)),
        "init" => parse_init(arguments.into_iter().skip(1)),
        "new" => parse_new(arguments.into_iter().skip(1)),
        "add" => parse_package("add", arguments.into_iter().skip(1), true),
        "remove" => parse_package("remove", arguments.into_iter().skip(1), true),
        "sync" => parse_package("sync", arguments.into_iter().skip(1), false),
        "publish" => parse_package("publish", arguments.into_iter().skip(1), false),
        "lock" => parse_lock(arguments.into_iter().skip(1)),
        "search" => parse_search(arguments.into_iter().skip(1)),
        "serve" => parse_serve(arguments.into_iter().skip(1)),
        "test" => parse_test(arguments.into_iter().skip(1)),
        "check" => parse_check(arguments.into_iter().skip(1)),
        "format" | "fmt" => parse_format(arguments.into_iter().skip(1)),
        "venv" => parse_venv(arguments.into_iter().skip(1)),
        "upgrade" => parse_upgrade(arguments.into_iter().skip(1)),
        "python" => Ok(Command::Python(arguments.into_iter().skip(1).collect())),
        "activate" => Err("rune activate was removed, use rune venv --active".to_string()),
        _ => parse_shorthand(arguments),
    }
}

fn parse_task(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut name = None;
    let mut arguments = Vec::new();
    let mut forwarded = false;
    for argument in args {
        if forwarded {
            arguments.push(argument);
        } else if argument == "--" {
            forwarded = true;
        } else if name.is_none() {
            if argument.starts_with('-') {
                return Err(format!("unknown flag: {argument}"));
            }
            name = Some(argument);
        } else {
            arguments.push(argument);
        }
    }
    Ok(Command::Task(TaskOptions { name, arguments }))
}

fn parse_build(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut path = None;
    for argument in args {
        match argument.as_str() {
            value if value.starts_with('-') => return Err(format!("unknown flag: {value}")),
            value if path.is_none() => path = Some(PathBuf::from(value)),
            value => return Err(format!("unexpected argument: {value}")),
        }
    }
    let path = path.ok_or("rune build: needs a source file")?;
    Ok(Command::Build(path))
}

fn parse_lock(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut check = false;
    for argument in args {
        match argument.as_str() {
            "--check" => check = true,
            value => return Err(format!("unknown flag: {value}")),
        }
    }
    Ok(Command::Lock(check))
}

fn parse_serve(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut path = None;
    let mut host = "127.0.0.1".to_string();
    let mut port = 8000u16;
    let mut watch = false;
    let mut fallback = false;
    let mut arguments = args;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--watch" => watch = true,
            "--fallback" => fallback = true,
            "--host" => {
                let value = arguments.next().ok_or("rune serve: --host needs a value")?;
                host = value;
            }
            "--port" => {
                let value = arguments.next().ok_or("rune serve: --port needs a value")?;
                port = value
                    .parse()
                    .map_err(|_| "rune serve: --port must be a number".to_string())?;
            }
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value if path.is_none() => path = Some(PathBuf::from(value)),
            value => return Err(format!("unexpected argument: {value}")),
        }
    }
    Ok(Command::Serve(ServeOptions {
        path: path.ok_or("rune serve: missing source file")?,
        host,
        port,
        watch,
        fallback,
    }))
}

fn parse_search(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let query = args.collect::<Vec<String>>();
    match query.len() {
        1 => Ok(Command::Search(query[0].clone())),
        0 => Err("usage: rune search <query>".to_string()),
        _ => Err("rune search: expected one query".to_string()),
    }
}

fn parse_package(
    command: &'static str,
    args: impl Iterator<Item = String>,
    require_argument: bool,
) -> Result<Command, String> {
    let mut arguments = Vec::new();
    let mut global = false;
    for argument in args {
        if command == "add" && (argument == "-g" || argument == "--global") {
            global = true;
        } else {
            arguments.push(argument);
        }
    }
    if require_argument && arguments.is_empty() {
        return Err(format!("usage: rune {command} <package>"));
    }
    Ok(Command::Package(PackageOptions {
        command,
        arguments,
        global,
    }))
}

fn parse_new(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut name = None;
    for argument in args {
        match argument.as_str() {
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value if name.is_none() => name = Some(value.to_string()),
            value => return Err(format!("unexpected argument: {value}")),
        }
    }
    Ok(Command::New(name))
}

fn parse_init(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut name = None;
    for argument in args {
        match argument.as_str() {
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value if name.is_none() => name = Some(value.to_string()),
            value => return Err(format!("unexpected argument: {value}")),
        }
    }
    Ok(Command::Init(name))
}

fn parse_test(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut directory = None;
    for argument in args {
        match argument.as_str() {
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value if directory.is_none() => directory = Some(PathBuf::from(value)),
            value => return Err(format!("unexpected argument: {value}")),
        }
    }
    Ok(Command::Test(directory))
}

fn parse_check(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut paths = Vec::new();
    let mut strict = false;
    for argument in args {
        match argument.as_str() {
            "--strict" => strict = true,
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value => paths.push(PathBuf::from(value)),
        }
    }
    Ok(Command::Check(CheckOptions { paths, strict }))
}

fn parse_format(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut paths = Vec::new();
    let mut check = false;
    for argument in args {
        match argument.as_str() {
            "--check" => check = true,
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value => paths.push(value.to_string()),
        }
    }
    Ok(Command::Format(FormatOptions { paths, check }))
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
        shell: venv::default_shell(),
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

fn parse_upgrade(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match args.next() {
        Some(argument) => Err(format!("rune upgrade: unexpected argument: {argument}")),
        None => Ok(Command::Upgrade),
    }
}

fn parse_run(args: Vec<String>) -> Result<Command, String> {
    parse_run_command(args, false)
}

fn parse_shorthand(args: Vec<String>) -> Result<Command, String> {
    parse_run_command(args, true)
}

fn parse_run_command(args: Vec<String>, shorthand: bool) -> Result<Command, String> {
    let mut path = None;
    let mut fallback = false;
    let mut cpython = false;
    let mut no_cache = false;
    let mut emit_ir = false;
    let mut watch = false;
    let mut program_arguments = Vec::new();
    let mut forwarded = false;
    for argument in args {
        if forwarded {
            program_arguments.push(argument);
            continue;
        }
        match argument.as_str() {
            "--" => forwarded = true,
            "--help" | "-h" => return Ok(Command::Help),
            "--version" | "-V" => return Ok(Command::Version),
            "--fallback" => fallback = true,
            "--cpython" => cpython = true,
            "--no-cache" => no_cache = true,
            "--emit-ir" => emit_ir = true,
            "--watch" => watch = true,
            value if value.starts_with("--") => return Err(format!("unknown flag: {value}")),
            value if path.is_none() => path = Some(PathBuf::from(value)),
            value => program_arguments.push(value.to_string()),
        }
    }
    let options = RunOptions {
        path: path.ok_or_else(usage)?,
        fallback,
        cpython,
        no_cache,
        emit_ir,
        watch,
        program_arguments,
    };
    if shorthand {
        Ok(Command::Shorthand(options))
    } else {
        Ok(Command::Run(options))
    }
}

fn usage() -> String {
    [
        "rune - ahead of time Python compiler and runtime",
        "",
        "Usage:",
        "  rune <file.py> [--watch|--fallback|--cpython|--no-cache|--emit-ir] [args...]",
        "  rune run <file.py> [--watch|--fallback|--cpython|--no-cache|--emit-ir] [args...]",
        "  rune build <file.py>",
        "  rune task [name] [args...]",
        "  rune <script>",
        "  rune --version",
        "  rune init [name]",
        "  rune new [name]",
        "  rune test [directory]",
        "  rune check [--strict] [path...]",
        "  rune format [--check] [path...]",
        "  rune add [-g|--dev|--group <name>] <package>",
        "  rune remove <package>",
        "  rune lock [--check]",
        "  rune sync [args...]",
        "  rune search <query>",
        "  rune serve <file.py> [--host h] [--port p] [--watch] [--fallback]",
        "  rune publish [args...]",
        "  rune venv [--active|--desactive] [--shell name]",
        "  rune python [args...]",
        "  rune upgrade",
        "",
        "Run 'rune <command> --help' for command details (not yet available for all commands).",
    ]
    .join("\n")
}

const POLL: Duration = Duration::from_millis(50);

fn watch_mode(options: &RunOptions) -> Result<ExitCode, String> {
    let mut watcher = watch::Watcher::new(options.path.clone())?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let arguments = child_arguments(options);
    loop {
        let mut child = ProcessCommand::new(&executable)
            .args(&arguments)
            .spawn()
            .map_err(|error| error.to_string())?;
        loop {
            if watcher.changed()? {
                stop(&mut child);
                break;
            }
            match child.try_wait().map_err(|error| error.to_string())? {
                Some(_) => {
                    wait_for_change(&mut watcher)?;
                    break;
                }
                None => thread::sleep(POLL),
            }
        }
    }
}

fn stop(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn wait_for_change(watcher: &mut watch::Watcher) -> Result<(), String> {
    while !watcher.changed()? {
        thread::sleep(POLL);
    }
    Ok(())
}

fn child_arguments(options: &RunOptions) -> Vec<String> {
    let mut arguments = vec![options.path.to_string_lossy().into_owned()];
    if options.fallback {
        arguments.push("--fallback".to_string());
    }
    if options.cpython {
        arguments.push("--cpython".to_string());
    }
    if options.no_cache {
        arguments.push("--no-cache".to_string());
    }
    if options.emit_ir {
        arguments.push("--emit-ir".to_string());
    }
    if !options.program_arguments.is_empty() {
        arguments.push("--".to_string());
        arguments.extend(options.program_arguments.iter().cloned());
    }
    arguments
}

fn watch_serve(options: &ServeOptions) -> Result<ExitCode, String> {
    let mut watcher = watch::Watcher::new(options.path.clone())?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let arguments = serve_child_arguments(options);
    loop {
        let mut child = ProcessCommand::new(&executable)
            .args(&arguments)
            .spawn()
            .map_err(|error| error.to_string())?;
        loop {
            if watcher.changed()? {
                stop(&mut child);
                break;
            }
            match child.try_wait().map_err(|error| error.to_string())? {
                Some(status) if status.success() => {
                    wait_for_change(&mut watcher)?;
                    break;
                }
                Some(status) => {
                    let code = status.code().unwrap_or(1);
                    return Err(format!("rune serve: process exited with status {code}"));
                }
                None => thread::sleep(POLL),
            }
        }
    }
}

fn serve_child_arguments(options: &ServeOptions) -> Vec<String> {
    let mut arguments = vec![
        "serve".to_string(),
        options.path.to_string_lossy().into_owned(),
    ];
    arguments.push("--host".to_string());
    arguments.push(options.host.clone());
    arguments.push("--port".to_string());
    arguments.push(options.port.to_string());
    if options.fallback {
        arguments.push("--fallback".to_string());
    }
    arguments
}

fn create_venv() -> Result<(), String> {
    let root = std::env::current_dir().map_err(|error| error.to_string())?;
    venv::create(&root)?;
    println!("created {}", venv::ENV_NAME);
    let directory = venv::environment_dir(&root);
    if ask_to_activate()? {
        let shell = venv::shell_from_environment(std::env::var("SHELL").ok().as_deref());
        println!("{}", venv::activation(shell, &directory));
    } else {
        println!("{}", activation_hint(&directory));
    }
    Ok(())
}

fn activation_hint(directory: &Path) -> String {
    if cfg!(windows) {
        format!(
            "To activate: {}\\Scripts\\Activate.ps1",
            directory.display()
        )
    } else {
        format!("To activate: source {}/bin/activate", directory.display())
    }
}

fn ask_to_activate() -> Result<bool, String> {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    prompt::ask("Activate @rune now? [Y/n] ", &mut input, &mut output)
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

fn run_shorthand(options: &RunOptions) -> Result<ExitCode, String> {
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
        return task_command::run(Some(name), &options.program_arguments);
    }
    run_file(options)
}

fn has_run_flags(options: &RunOptions) -> bool {
    options.fallback || options.cpython || options.no_cache || options.emit_ir
}

fn run_file(options: &RunOptions) -> Result<ExitCode, String> {
    let source = std::fs::read_to_string(&options.path).map_err(|error| error.to_string())?;
    let extracted = crate::template::extract(&source);
    let has_elements = !extracted.templates.is_empty();
    if options.emit_ir {
        if has_elements {
            if let Ok(items) = parser::parse(&source) {
                if crate::ast::needs_interpreter(&items) {
                    for nodes in &extracted.templates {
                        println!("{}", crate::element::JsonRenderer.render(nodes));
                    }
                    return Ok(ExitCode::SUCCESS);
                }
            }
        }
        return match parser::parse(&source) {
            Ok(items) => match crate::codegen::try_emit_ir(&items) {
                Some(ir) => {
                    println!("{ir}");
                    Ok(ExitCode::SUCCESS)
                }
                None => Err("rune: this source runs in the interpreter".to_string()),
            },
            Err(_) => run_with_cpython(&options.path, &options.program_arguments),
        };
    }
    if options.cpython || (!has_elements && crate::python_main::defines_main(&source)) {
        return run_with_cpython(&options.path, &options.program_arguments);
    }
    if options.fallback {
        return fallback(&options.path, &source, &options.program_arguments);
    }
    if let Ok(items) = parser::parse(&source) {
        if crate::ast::needs_interpreter(&items) {
            return fallback(&options.path, &source, &options.program_arguments);
        }
    }
    compiled(options, &source)
}

fn fallback(path: &PathBuf, source: &str, arguments: &[String]) -> Result<ExitCode, String> {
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
    let theme = crate::tui::Theme::DARK;
    for line in lines {
        if color {
            print_line(&crate::tui::highlight(&line, &theme));
        } else {
            print_line(&line);
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Prints one program line. CPython writes CRLF in text mode on Windows
/// and Rust writes LF, so add the CR explicitly there.
fn print_line(line: &str) {
    if cfg!(windows) {
        print!("{line}\r\n");
    } else {
        println!("{line}");
    }
}

fn compiled(options: &RunOptions, source: &str) -> Result<ExitCode, String> {
    let runtime_version = crate::runtime::cache_version();
    #[cfg(target_os = "linux")]
    {
        let file = match cache::build_in_memory(
            source,
            &cache::user_cache_dir(),
            options.no_cache,
            &runtime_version,
        ) {
            Ok(file) => file,
            Err(_) => return run_with_cpython(&options.path, &options.program_arguments),
        };
        return crate::memfd::exec_file(file, &options.program_arguments);
    }
    #[cfg(not(target_os = "linux"))]
    let build = match cache::build(
        source,
        &cache::user_cache_dir(),
        options.no_cache,
        &runtime_version,
    ) {
        Ok(build) => build,
        Err(_) => return run_with_cpython(&options.path, &options.program_arguments),
    };
    #[cfg(not(target_os = "linux"))]
    let mut command = {
        let mut command = ProcessCommand::new(&build.binary);
        command.args(&options.program_arguments);
        command
    };
    #[cfg(all(unix, not(target_os = "linux")))]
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

fn run_with_cpython(path: &PathBuf, arguments: &[String]) -> Result<ExitCode, String> {
    #[cfg(feature = "python-bridge")]
    if let Some(code) = bridge_exit(path, arguments)? {
        return Ok(code);
    }
    let runtime = crate::runtime::resolve()?;
    crate::runtime::warn_fallback(&runtime);
    let mut command = if runtime.origin == crate::runtime::Origin::Project {
        crate::python_cache::project_command(&runtime.path)
    } else {
        crate::python_cache::command(&runtime.path)
    };
    let source = std::fs::read_to_string(path).unwrap_or_default();
    if crate::python_main::defines_main(&source) {
        command
            .arg("-c")
            .arg(crate::python_main::CPYTHON_RUNNER)
            .arg(path)
            .args(arguments);
    } else {
        command.arg(path).args(arguments);
    }
    let status = command.status().map_err(|error| error.to_string())?;
    Ok(exit_code_from_status(status))
}

#[cfg(feature = "python-bridge")]
fn bridge_exit(path: &PathBuf, arguments: &[String]) -> Result<Option<ExitCode>, String> {
    let overridden = std::env::var("RUNE_PYTHON")
        .ok()
        .is_some_and(|value| !value.trim().is_empty());
    if overridden {
        return Ok(None);
    }
    let Some(python) = crate::runtime::embedded_runtime() else {
        return Ok(None);
    };
    let bridge = crate::bridge::Bridge::new(python)?;
    let code = bridge.run_source(path, arguments)?;
    Ok(Some(ExitCode::from(code as u8)))
}

fn run_python(arguments: &[String]) -> Result<ExitCode, String> {
    let runtime = crate::runtime::resolve()?;
    crate::runtime::warn_fallback(&runtime);
    if arguments.is_empty() {
        println!("{}", runtime.path.display());
        return Ok(ExitCode::SUCCESS);
    }
    let status = crate::python_cache::command(&runtime.path)
        .args(arguments)
        .status()
        .map_err(|error| error.to_string())?;
    Ok(exit_code_from_status(status))
}

fn exit_code_from_status(status: std::process::ExitStatus) -> ExitCode {
    if status.success() {
        return ExitCode::SUCCESS;
    }
    let code = status.code().unwrap_or(1);
    let code = u8::try_from(code).unwrap_or(1);
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(arguments: &[&str]) -> Result<Command, String> {
        parse(arguments.iter().map(|value| value.to_string()))
    }

    #[test]
    fn test_parse_run_accepts_the_source_path() {
        let Command::Shorthand(options) = command(&["examples/fib.py"]).unwrap() else {
            panic!("expected a shorthand command");
        };
        assert_eq!(options.path, PathBuf::from("examples/fib.py"));
    }

    #[test]
    fn test_parse_shorthand_is_distinct_from_the_run_alias() {
        assert!(matches!(
            command(&["examples/fib.py"]).unwrap(),
            Command::Shorthand(_)
        ));
        assert!(matches!(
            command(&["run", "examples/fib.py"]).unwrap(),
            Command::Run(_)
        ));
    }

    #[test]
    fn test_parse_task_accepts_a_name() {
        assert_eq!(
            command(&["task", "dev"]),
            Ok(Command::Task(TaskOptions {
                name: Some("dev".to_string()),
                arguments: Vec::new(),
            }))
        );
    }

    #[test]
    fn test_parse_task_accepts_no_name() {
        assert_eq!(
            command(&["task"]),
            Ok(Command::Task(TaskOptions {
                name: None,
                arguments: Vec::new(),
            }))
        );
    }

    #[test]
    fn test_parse_task_forwards_arguments_after_the_name() {
        assert_eq!(
            command(&["task", "dev", "one", "--port", "3000"]),
            Ok(Command::Task(TaskOptions {
                name: Some("dev".to_string()),
                arguments: vec!["one".to_string(), "--port".to_string(), "3000".to_string()],
            }))
        );
    }

    #[test]
    fn test_parse_task_drops_the_separator() {
        assert_eq!(
            command(&["task", "dev", "--", "--watch"]),
            Ok(Command::Task(TaskOptions {
                name: Some("dev".to_string()),
                arguments: vec!["--watch".to_string()],
            }))
        );
    }

    #[test]
    fn test_parse_task_rejects_a_flag_before_the_name() {
        assert!(command(&["task", "--list"]).is_err());
    }

    #[test]
    fn test_parse_build_accepts_the_source_path() {
        let Command::Build(path) = command(&["build", "main.py"]).unwrap() else {
            panic!("expected a build command");
        };
        assert_eq!(path, PathBuf::from("main.py"));
    }

    #[test]
    fn test_parse_build_requires_a_source_path() {
        assert!(command(&["build"]).is_err());
    }

    #[test]
    fn test_parse_build_rejects_an_unknown_flag() {
        assert!(command(&["build", "main.py", "--bogus"]).is_err());
    }

    #[test]
    fn test_parse_run_accepts_the_explicit_run_alias() {
        let Command::Run(options) = command(&["run", "examples/fib.py"]).unwrap() else {
            panic!("expected a run command");
        };
        assert_eq!(options.path, PathBuf::from("examples/fib.py"));
    }

    #[test]
    fn test_parse_run_alias_accepts_flags() {
        let Command::Run(options) = command(&["run", "--watch", "fib.py", "--fallback"]).unwrap()
        else {
            panic!("expected a run command");
        };
        assert!(options.watch);
        assert!(options.fallback);
    }

    #[test]
    fn test_parse_run_alias_requires_a_source_path() {
        assert!(command(&["run"]).is_err());
    }

    #[test]
    fn test_parse_run_accepts_the_fallback_flag() {
        let Command::Shorthand(options) = command(&["fib.py", "--fallback"]).unwrap() else {
            panic!("expected a shorthand command");
        };
        assert!(options.fallback);
    }

    #[test]
    fn test_parse_run_accepts_the_cpython_flag() {
        let Command::Shorthand(options) = command(&["fib.py", "--cpython"]).unwrap() else {
            panic!("expected a shorthand command");
        };
        assert!(options.cpython);
    }

    #[test]
    fn test_parse_run_rejects_an_unknown_flag() {
        assert!(command(&["fib.py", "--jit"]).is_err());
    }

    #[test]
    fn test_parse_watch_accepts_the_flag_before_the_path() {
        let Command::Shorthand(options) = command(&["--watch", "fib.py"]).unwrap() else {
            panic!("expected a shorthand command");
        };
        assert!(options.watch);
    }

    #[test]
    fn test_parse_watch_accepts_the_flag_after_the_path() {
        let Command::Shorthand(options) = command(&["fib.py", "--watch"]).unwrap() else {
            panic!("expected a shorthand command");
        };
        assert!(options.watch);
    }

    #[test]
    fn test_parse_run_collects_program_arguments() {
        let Command::Shorthand(options) = command(&["fib.py", "hello", "world", "a b"]).unwrap()
        else {
            panic!("expected a shorthand command");
        };
        assert_eq!(options.program_arguments, vec!["hello", "world", "a b"]);
    }

    #[test]
    fn test_parse_run_collects_known_flags_after_double_dash_as_program_arguments() {
        let Command::Shorthand(options) =
            command(&["fib.py", "--watch", "--", "--watch", "hello"]).unwrap()
        else {
            panic!("expected a shorthand command");
        };
        assert!(options.watch);
        assert_eq!(options.program_arguments, vec!["--watch", "hello"]);
    }

    #[test]
    fn test_parse_run_disables_watch_by_default() {
        let Command::Shorthand(options) = command(&["fib.py"]).unwrap() else {
            panic!("expected a shorthand command");
        };
        assert!(!options.watch);
    }

    #[test]
    fn test_child_arguments_forward_every_run_flag() {
        let options = RunOptions {
            path: PathBuf::from("fib.py"),
            fallback: true,
            cpython: true,
            no_cache: true,
            emit_ir: true,
            watch: true,
            program_arguments: vec!["hello".to_string(), "world".to_string()],
        };
        assert_eq!(
            child_arguments(&options),
            vec![
                "fib.py",
                "--fallback",
                "--cpython",
                "--no-cache",
                "--emit-ir",
                "--",
                "hello",
                "world",
            ]
        );
    }

    #[test]
    fn test_parse_no_args_returns_help() {
        assert_eq!(command(&[]), Ok(Command::Help));
    }

    #[test]
    fn test_is_project_command_covers_project_commands() {
        let arguments = [
            vec!["fib.py"],
            vec!["run", "fib.py"],
            vec!["task"],
            vec!["build", "fib.py"],
            vec!["init"],
            vec!["test"],
            vec!["check"],
            vec!["format"],
            vec!["add", "requests"],
            vec!["lock"],
            vec!["serve", "fib.py"],
            vec!["venv"],
        ];
        for arguments in arguments {
            let command = command(&arguments).unwrap();
            assert!(is_project_command(&command), "{arguments:?}");
        }
    }

    #[test]
    fn test_is_project_command_excludes_passthrough_commands() {
        let arguments = [
            vec!["python", "-c", "print(1)"],
            vec!["search", "requests"],
            vec!["upgrade"],
            vec!["--help"],
            vec!["--version"],
        ];
        for arguments in arguments {
            let command = command(&arguments).unwrap();
            assert!(!is_project_command(&command), "{arguments:?}");
        }
    }

    #[test]
    fn test_parse_help_flags_return_help() {
        assert_eq!(command(&["--help"]), Ok(Command::Help));
        assert_eq!(command(&["-h"]), Ok(Command::Help));
        assert_eq!(command(&["help"]), Ok(Command::Help));
    }

    #[test]
    fn test_parse_version_flags_return_version() {
        assert_eq!(command(&["--version"]), Ok(Command::Version));
        assert_eq!(command(&["-V"]), Ok(Command::Version));
        assert_eq!(command(&["version"]), Ok(Command::Version));
    }

    #[test]
    fn test_parse_python_accepts_no_argument() {
        assert_eq!(command(&["python"]), Ok(Command::Python(Vec::new())));
    }

    #[test]
    fn test_parse_python_forwards_every_argument() {
        assert_eq!(
            command(&["python", "--version"]),
            Ok(Command::Python(vec!["--version".to_string()]))
        );
    }

    #[test]
    fn test_parse_accepts_the_upgrade_command() {
        assert_eq!(command(&["upgrade"]), Ok(Command::Upgrade));
    }

    #[test]
    fn test_parse_upgrade_rejects_an_argument() {
        assert!(command(&["upgrade", "--force"]).is_err());
    }

    #[test]
    fn test_parse_run_without_source_path_fails() {
        assert!(command(&["run"]).is_err());
    }

    #[test]
    fn test_parse_accepts_the_test_command() {
        assert_eq!(command(&["test"]), Ok(Command::Test(None)));
    }

    #[test]
    fn test_parse_test_accepts_a_directory() {
        assert_eq!(
            command(&["test", "tests/unit"]),
            Ok(Command::Test(Some(PathBuf::from("tests/unit"))))
        );
    }

    #[test]
    fn test_parse_test_rejects_an_unknown_flag() {
        assert!(command(&["test", "--watch"]).is_err());
    }

    #[test]
    fn test_parse_format_accepts_the_command() {
        assert_eq!(
            command(&["format"]),
            Ok(Command::Format(FormatOptions {
                paths: vec![],
                check: false,
            }))
        );
    }

    #[test]
    fn test_parse_fmt_is_an_alias() {
        assert_eq!(
            command(&["fmt", "main.py"]),
            Ok(Command::Format(FormatOptions {
                paths: vec!["main.py".to_string()],
                check: false,
            }))
        );
    }

    #[test]
    fn test_parse_format_forwards_the_check_flag_and_paths() {
        assert_eq!(
            command(&["format", "--check", "main.py", "tests"]),
            Ok(Command::Format(FormatOptions {
                paths: vec!["main.py".to_string(), "tests".to_string()],
                check: true,
            }))
        );
    }

    #[test]
    fn test_parse_format_rejects_an_unknown_flag() {
        assert!(command(&["format", "--jit"]).is_err());
    }

    #[test]
    fn test_parse_check_accepts_the_command() {
        assert_eq!(
            command(&["check"]),
            Ok(Command::Check(CheckOptions {
                paths: vec![],
                strict: false,
            }))
        );
    }

    #[test]
    fn test_parse_check_accepts_a_path_and_strict() {
        assert_eq!(
            command(&["check", "--strict", "src"]),
            Ok(Command::Check(CheckOptions {
                paths: vec![PathBuf::from("src")],
                strict: true,
            }))
        );
    }

    #[test]
    fn test_parse_check_rejects_an_unknown_flag() {
        assert!(command(&["check", "--fix"]).is_err());
    }

    #[test]
    fn test_parse_init_accepts_the_command() {
        assert_eq!(command(&["init"]), Ok(Command::Init(None)));
    }

    #[test]
    fn test_parse_init_accepts_a_name() {
        assert_eq!(
            command(&["init", "demo"]),
            Ok(Command::Init(Some("demo".to_string())))
        );
    }

    #[test]
    fn test_parse_init_rejects_an_unknown_flag() {
        assert!(command(&["init", "--force"]).is_err());
    }

    #[test]
    fn test_parse_new_accepts_the_command() {
        assert_eq!(command(&["new"]), Ok(Command::New(None)));
    }

    #[test]
    fn test_parse_new_accepts_a_name() {
        assert_eq!(
            command(&["new", "demo"]),
            Ok(Command::New(Some("demo".to_string())))
        );
    }

    #[test]
    fn test_parse_new_rejects_an_unknown_flag() {
        assert!(command(&["new", "--force"]).is_err());
    }

    #[test]
    fn test_parse_new_rejects_a_second_name() {
        assert!(command(&["new", "a", "b"]).is_err());
    }

    #[test]
    fn test_parse_add_forwards_the_package() {
        assert_eq!(
            command(&["add", "requests"]),
            Ok(Command::Package(PackageOptions {
                command: "add",
                arguments: vec!["requests".to_string()],
                global: false,
            }))
        );
    }

    #[test]
    fn test_parse_remove_forwards_the_package() {
        assert_eq!(
            command(&["remove", "requests"]),
            Ok(Command::Package(PackageOptions {
                command: "remove",
                arguments: vec!["requests".to_string()],
                global: false,
            }))
        );
    }

    #[test]
    fn test_parse_lock_accepts_the_command() {
        assert_eq!(command(&["lock"]), Ok(Command::Lock(false)));
    }

    #[test]
    fn test_parse_lock_accepts_check() {
        assert_eq!(command(&["lock", "--check"]), Ok(Command::Lock(true)));
    }

    #[test]
    fn test_parse_lock_rejects_an_unknown_flag() {
        assert!(command(&["lock", "--force"]).is_err());
    }

    #[test]
    fn test_parse_serve_accepts_defaults() {
        assert_eq!(
            command(&["serve", "main.py"]),
            Ok(Command::Serve(ServeOptions {
                path: PathBuf::from("main.py"),
                host: "127.0.0.1".to_string(),
                port: 8000,
                watch: false,
                fallback: false,
            }))
        );
    }

    #[test]
    fn test_parse_serve_accepts_host_port_watch_and_fallback() {
        assert_eq!(
            command(&[
                "serve",
                "--watch",
                "main.py",
                "--host",
                "0.0.0.0",
                "--port",
                "9000",
                "--fallback"
            ]),
            Ok(Command::Serve(ServeOptions {
                path: PathBuf::from("main.py"),
                host: "0.0.0.0".to_string(),
                port: 9000,
                watch: true,
                fallback: true,
            }))
        );
    }

    #[test]
    fn test_parse_serve_requires_a_source_file() {
        assert!(command(&["serve"]).is_err());
    }

    #[test]
    fn test_parse_serve_rejects_an_unknown_flag() {
        assert!(command(&["serve", "main.py", "--jit"]).is_err());
    }

    #[test]
    fn test_parse_search_accepts_a_query() {
        assert_eq!(
            command(&["search", "requests"]),
            Ok(Command::Search("requests".to_string()))
        );
    }

    #[test]
    fn test_parse_search_requires_a_query() {
        assert!(command(&["search"]).is_err());
    }

    #[test]
    fn test_parse_search_rejects_extra_arguments() {
        assert!(command(&["search", "requests", "extra"]).is_err());
    }

    #[test]
    fn test_parse_sync_accepts_no_argument() {
        assert_eq!(
            command(&["sync"]),
            Ok(Command::Package(PackageOptions {
                command: "sync",
                arguments: vec![],
                global: false,
            }))
        );
    }

    #[test]
    fn test_parse_publish_forwards_flags() {
        assert_eq!(
            command(&["publish", "--dry-run"]),
            Ok(Command::Package(PackageOptions {
                command: "publish",
                arguments: vec!["--dry-run".to_string()],
                global: false,
            }))
        );
    }

    #[test]
    fn test_parse_add_accepts_global_short_flag() {
        assert_eq!(
            command(&["add", "-g", "requests"]),
            Ok(Command::Package(PackageOptions {
                command: "add",
                arguments: vec!["requests".to_string()],
                global: true,
            }))
        );
    }

    #[test]
    fn test_parse_add_requires_a_package() {
        assert!(command(&["add"]).is_err());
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
        assert_eq!(
            command(&["venv", "--active"]),
            Ok(Command::Venv(VenvAction::Active(venv::default_shell())))
        );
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
        assert_eq!(
            command(&["venv", "--desactive"]),
            Ok(Command::Venv(VenvAction::Desactive(venv::default_shell())))
        );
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
