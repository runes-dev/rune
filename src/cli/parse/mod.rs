use super::*;

pub(super) fn parse(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_task(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_build(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_lock(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let mut check = false;
    for argument in args {
        match argument.as_str() {
            "--check" => check = true,
            value => return Err(format!("unknown flag: {value}")),
        }
    }
    Ok(Command::Lock(check))
}

pub(super) fn parse_serve(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_search(args: impl Iterator<Item = String>) -> Result<Command, String> {
    let query = args.collect::<Vec<String>>();
    match query.len() {
        1 => Ok(Command::Search(query[0].clone())),
        0 => Err("usage: rune search <query>".to_string()),
        _ => Err("rune search: expected one query".to_string()),
    }
}

pub(super) fn parse_package(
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

pub(super) fn parse_new(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_init(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_test(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_check(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_format(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_venv(args: impl Iterator<Item = String>) -> Result<Command, String> {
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

pub(super) fn parse_venv_flags(args: impl Iterator<Item = String>) -> Result<VenvFlags, String> {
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

pub(super) fn parse_upgrade(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match args.next() {
        Some(argument) => Err(format!("rune upgrade: unexpected argument: {argument}")),
        None => Ok(Command::Upgrade),
    }
}

pub(super) fn parse_run(args: Vec<String>) -> Result<Command, String> {
    parse_run_command(args, false)
}

pub(super) fn parse_shorthand(args: Vec<String>) -> Result<Command, String> {
    parse_run_command(args, true)
}

pub(super) fn parse_run_command(args: Vec<String>, shorthand: bool) -> Result<Command, String> {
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

pub(super) fn usage() -> String {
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
