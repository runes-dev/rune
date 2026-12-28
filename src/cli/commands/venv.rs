use super::super::*;

pub fn create_venv() -> Result<(), String> {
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

pub fn activation_hint(directory: &Path) -> String {
    if cfg!(windows) {
        format!(
            "To activate: {}\\Scripts\\Activate.ps1",
            directory.display()
        )
    } else {
        format!("To activate: source {}/bin/activate", directory.display())
    }
}

pub fn ask_to_activate() -> Result<bool, String> {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    prompt::ask("Activate @rune now? [Y/n] ", &mut input, &mut output)
        .map_err(|error| error.to_string())
}

pub fn activate(shell: venv::Shell) -> Result<(), String> {
    let directory = venv_directory()?;
    println!("{}", venv::activation(shell, &directory));
    Ok(())
}

pub fn desactivate(shell: venv::Shell) -> Result<(), String> {
    let directory = venv_directory()?;
    println!("{}", venv::deactivation(shell, &directory));
    Ok(())
}

pub fn venv_directory() -> Result<PathBuf, String> {
    let start = std::env::current_dir().map_err(|error| error.to_string())?;
    let root = venv::find_root(&start).ok_or("no @rune environment found")?;
    let directory = venv::environment_dir(&root);
    if !directory.join("pyvenv.cfg").is_file() {
        return Err("@rune environment is incomplete".to_string());
    }
    Ok(directory)
}
