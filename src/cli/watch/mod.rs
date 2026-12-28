use super::*;
use crate::helpers::process::{stop, wait_for_change, watch::Watcher, POLL};
use std::thread;

pub fn watch_mode(options: &RunOptions) -> Result<ExitCode, String> {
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

pub fn child_arguments(options: &RunOptions) -> Vec<String> {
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

pub fn watch_serve(options: &ServeOptions) -> Result<ExitCode, String> {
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

pub fn serve_child_arguments(options: &ServeOptions) -> Vec<String> {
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
