use std::path::{Path, PathBuf};

pub fn output_path(source: &Path, directory: &Path) -> PathBuf {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    directory.join(format!("{stem}{}", std::env::consts::EXE_SUFFIX))
}

pub fn run(source: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(source)
        .map_err(|error| format!("rune build: {}: {error}", source.display()))?;
    let runtime_version = crate::runtime::cache_version();
    let build = crate::cache::build(
        &text,
        &crate::cache::user_cache_dir(),
        false,
        &runtime_version,
    )
    .map_err(|error| format!("rune build: {}: {error}", source.display()))?;
    let directory = Path::new("dist");
    std::fs::create_dir_all(directory).map_err(|error| format!("rune build: {error}"))?;
    let output = output_path(source, directory);
    std::fs::copy(&build.binary, &output).map_err(|error| format!("rune build: {error}"))?;
    println!("{}", output.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_output_path_uses_the_source_stem() {
        let path = output_path(Path::new("examples/fib.py"), Path::new("dist"));
        assert_eq!(
            path,
            PathBuf::from(format!("dist/fib{}", std::env::consts::EXE_SUFFIX))
        );
    }

    #[test]
    fn test_run_reports_a_missing_source() {
        let path = std::env::temp_dir().join(format!("rune-build-missing-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let error = run(&path).unwrap_err();
        assert!(error.starts_with("rune build"));
    }
}
