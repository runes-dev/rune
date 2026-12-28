use super::*;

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
