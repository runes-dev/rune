use std::path::PathBuf;
use std::process::Command;

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/fib.py")
}

fn rx(arguments: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rx"))
        .arg(example())
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn test_rx_runs_a_python_file() {
    assert!(rx(&["--emit-ir"]).status.success());
}

#[test]
fn test_rx_matches_rune_output() {
    let rune = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg(example())
        .arg("--emit-ir")
        .output()
        .unwrap();
    assert_eq!(rx(&["--emit-ir"]).stdout, rune.stdout);
}
