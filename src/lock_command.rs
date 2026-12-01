use std::path::Path;
use std::process::Command as ProcessCommand;

const HASH_SCRIPT: &str = r#"import hashlib, sys
with open(sys.argv[1], "rb") as handle:
    print(hashlib.sha256(handle.read()).hexdigest())
"#;

pub fn lock_text(compiler: &str, pyproject_sha256: &str, uv_lock_sha256: Option<&str>) -> String {
    let mut text = format!(
        "version = 1\ncompiler = {compiler}\nsource = pyproject.toml\nsha256 = {pyproject_sha256}\n"
    );
    if let Some(hash) = uv_lock_sha256 {
        text.push_str(&format!("uv_lock_sha256 = {hash}\n"));
    }
    text
}

pub fn lock_hash(text: &str) -> Option<String> {
    field(text, "sha256")
}

pub fn uv_lock_hash(text: &str) -> Option<String> {
    field(text, "uv_lock_sha256")
}

fn field(text: &str, name: &str) -> Option<String> {
    let prefix = format!("{name} = ");
    text.lines()
        .find_map(|line| line.strip_prefix(&prefix).map(str::to_string))
}

pub fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

pub fn hash_file(path: &Path) -> Result<String, String> {
    let interpreter = crate::test_command::interpreter(std::env::var("RUNE_PYTHON").ok());
    let arguments = vec![
        "-c".to_string(),
        HASH_SCRIPT.to_string(),
        path.to_string_lossy().into_owned(),
    ];
    let output = ProcessCommand::new(interpreter)
        .args(arguments)
        .output()
        .map_err(|error| error.to_string())?;
    let hash = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() && valid_hash(&hash) {
        Ok(hash)
    } else {
        Err(format!("rune lock: cannot hash {}", path.display()))
    }
}

pub fn verify() -> Result<(), String> {
    let text =
        std::fs::read_to_string("rune.lock").map_err(|error| format!("rune.lock: {error}"))?;
    let expected = lock_hash(&text).ok_or("rune.lock: missing sha256")?;
    if !valid_hash(&expected) {
        return Err("rune.lock: invalid sha256".to_string());
    }
    let actual = hash_file(Path::new("pyproject.toml"))?;
    if actual != expected {
        return Err("rune.lock: pyproject.toml changed, run rune lock".to_string());
    }
    if let Some(expected_uv) = uv_lock_hash(&text) {
        if !valid_hash(&expected_uv) {
            return Err("rune.lock: invalid uv_lock_sha256".to_string());
        }
        let actual_uv = hash_file(Path::new("uv.lock"))?;
        if actual_uv != expected_uv {
            return Err("rune.lock: uv.lock changed, run rune lock".to_string());
        }
    }
    Ok(())
}

pub fn verify_if_present() -> Result<(), String> {
    if Path::new("rune.lock").exists() {
        verify()?;
    }
    Ok(())
}

pub fn run(check: bool) -> Result<(), String> {
    if check {
        verify()?;
        println!("rune.lock: ok");
        return Ok(());
    }
    crate::package_command::run("lock", &[])?;
    let pyproject_hash = hash_file(Path::new("pyproject.toml"))?;
    let uv_hash = if Path::new("uv.lock").exists() {
        Some(hash_file(Path::new("uv.lock"))?)
    } else {
        None
    };
    std::fs::write(
        "rune.lock",
        lock_text(
            env!("CARGO_PKG_VERSION"),
            &pyproject_hash,
            uv_hash.as_deref(),
        ),
    )
    .map_err(|error| error.to_string())?;
    println!("created rune.lock");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lock_text_records_the_compiler_and_hash() {
        let hash = "a".repeat(64);
        assert_eq!(
            lock_text("0.1.0", &hash, None),
            format!("version = 1\ncompiler = 0.1.0\nsource = pyproject.toml\nsha256 = {hash}\n")
        );
    }

    #[test]
    fn test_lock_hash_reads_the_recorded_hash() {
        assert_eq!(lock_hash("sha256 = abc\n"), Some("abc".to_string()));
    }

    #[test]
    fn test_lock_hash_returns_none_without_a_hash() {
        assert_eq!(lock_hash("version = 1\n"), None);
    }

    #[test]
    fn test_valid_hash_accepts_a_sha256() {
        assert!(valid_hash(&"a".repeat(64)));
    }

    #[test]
    fn test_valid_hash_rejects_a_short_value() {
        assert!(!valid_hash("abc"));
    }

    #[test]
    fn test_valid_hash_rejects_a_non_hex_value() {
        assert!(!valid_hash(&"z".repeat(64)));
    }

    #[test]
    fn test_hash_file_rejects_a_missing_source() {
        assert!(hash_file(Path::new("no-such-uv.lock")).is_err());
    }
}
