use std::path::{Path, PathBuf};
use std::process::Command;

struct Observed {
    status: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rune_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rune"))
}

fn python_bin() -> String {
    rune::test_command::interpreter(std::env::var("RUNE_PYTHON").ok())
}

fn normalize_rune_stderr(stderr: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(stderr);
    let filtered: Vec<&str> = text
        .lines()
        .filter(|line| {
            !(line.starts_with("compile: ")
                || line.starts_with("cache: ")
                || line.starts_with("run: ")
                || line.starts_with("fallback: ")
                || line.starts_with("rune: using the host Python"))
        })
        .collect();
    if filtered.is_empty() {
        Vec::new()
    } else {
        let mut out = filtered.join("\n");
        out.push('\n');
        out.into_bytes()
    }
}

/// CPython on Windows writes CRLF through its text layer while the native
/// binary writes bare LF, so parity folds CRLF to LF on both sides before
/// comparing; where output already uses LF this is a no-op.
fn fold_crlf(output: &[u8]) -> Vec<u8> {
    let mut folded = Vec::with_capacity(output.len());
    let mut index = 0;
    while index < output.len() {
        if output[index] == b'\r' && output.get(index + 1) == Some(&b'\n') {
            folded.push(b'\n');
            index += 2;
        } else {
            folded.push(output[index]);
            index += 1;
        }
    }
    folded
}

#[test]
fn fold_crlf_folds_windows_line_endings() {
    assert_eq!(fold_crlf(b"a\r\nb\n"), b"a\nb\n");
    assert_eq!(fold_crlf(b"\r\n"), b"\n");
    assert_eq!(fold_crlf(b"a\rb"), b"a\rb");
    assert_eq!(fold_crlf(b"\r"), b"\r");
    assert_eq!(fold_crlf(b""), b"");
}

fn run_rune_native(source: &Path) -> Observed {
    let output = rune_bin().arg(source).output().expect("run rune native");
    Observed {
        status: output.status.code().unwrap_or(-1),
        stdout: fold_crlf(&output.stdout),
        stderr: normalize_rune_stderr(&output.stderr),
    }
}

fn run_rune_fallback(source: &Path) -> Observed {
    let output = rune_bin()
        .arg(source)
        .arg("--fallback")
        .output()
        .expect("run rune fallback");
    Observed {
        status: output.status.code().unwrap_or(-1),
        stdout: fold_crlf(&output.stdout),
        stderr: normalize_rune_stderr(&output.stderr),
    }
}

fn run_cpython(source: &Path) -> Observed {
    let output = Command::new(python_bin())
        .arg(source)
        .output()
        .expect("run cpython");
    Observed {
        status: output.status.code().unwrap_or(-1),
        stdout: fold_crlf(&output.stdout),
        stderr: fold_crlf(&output.stderr),
    }
}

fn run_bridge(source: &Path) -> Option<Observed> {
    let bridge = std::env::var("RUNE_BRIDGE").ok()?;
    let output = Command::new(bridge)
        .arg(source)
        .output()
        .expect("run bridge");
    Some(Observed {
        status: output.status.code().unwrap_or(-1),
        stdout: fold_crlf(&output.stdout),
        stderr: fold_crlf(&output.stderr),
    })
}

fn assert_same(label: &str, source: &Path, left: &Observed, right: &Observed) {
    assert_eq!(
        left.status,
        right.status,
        "{label} exit status differs for {}",
        source.display()
    );
    assert_eq!(
        left.stdout,
        right.stdout,
        "{label} stdout differs for {}",
        source.display()
    );
    assert_eq!(
        left.stderr,
        right.stderr,
        "{label} stderr differs for {}",
        source.display()
    );
}

fn assert_parity(source: &Path) {
    let native = run_rune_native(source);
    let cpython = run_cpython(source);
    assert_same("native/cpython", source, &native, &cpython);
    if let Some(bridge) = run_bridge(source) {
        assert_same("native/bridge", source, &native, &bridge);
    }
}

#[test]
fn parity_fib_workload() {
    let source = repo_root().join("examples/fib.py");
    assert_parity(&source);
}

fn assert_native_compiles(source: &Path) {
    let ir = rune_bin()
        .arg(source)
        .arg("--emit-ir")
        .output()
        .expect("run rune --emit-ir");
    assert_eq!(ir.status.code().unwrap_or(-1), 0);
    let ir_stdout = String::from_utf8_lossy(&ir.stdout);
    assert!(
        ir_stdout.contains("define") || ir_stdout.contains("@"),
        "expected native IR for {}, stdout: {ir_stdout}",
        source.display()
    );
    let output = rune_bin().arg(source).output().expect("run rune native");
    assert_eq!(output.status.code().unwrap_or(-1), 0);
}

#[test]
fn parity_plain_python_workload() {
    let dir = std::env::temp_dir().join(format!("rune-parity-plain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("plain.py");
    std::fs::write(
        &source,
        "values = [1, 2, 3, 4, 5]\nprint(sum(values))\nprint('ok')\n",
    )
    .unwrap();
    assert_parity(&source);
}

#[test]
fn native_compiles_plain_python_workload() {
    let source = write_local_workload(
        "native-plain",
        "values = [1, 2, 3, 4, 5]\nprint(sum(values))\nprint('ok')\n",
    );
    assert_native_compiles(&source);
    remove_workload(&source);
}

fn write_workload(name: &str, content: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rune-parity-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join(format!("{name}.py"));
    std::fs::write(&source, content).unwrap();
    source
}

#[test]
fn parity_http_loopback_workload() {
    let source = write_workload(
        "http-loopback",
        r#"
import http.client
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"ok"
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        pass

server = HTTPServer(("127.0.0.1", 0), Handler)
port = server.server_port
thread = threading.Thread(target=server.handle_request, daemon=True)
thread.start()
conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
conn.request("GET", "/")
response = conn.getresponse()
print(response.status)
print(response.read().decode())
conn.close()
server.server_close()
thread.join(timeout=5)
"#,
    );
    assert_parity(&source);
}

#[test]
fn parity_large_streaming_scan_workload() {
    let source = write_workload(
        "stream-scan",
        r#"
import io

# Simulate a large streaming scan without external files.
total = 0
lines = 0
for chunk in range(2000):
    buf = io.StringIO()
    for i in range(500):
        value = chunk * 500 + i
        buf.write(f"{value}\n")
    buf.seek(0)
    for line in buf:
        total += int(line)
        lines += 1
print(lines)
print(total)
"#,
    );
    assert_parity(&source);
}

fn write_local_workload(name: &str, content: &str) -> PathBuf {
    let directory = repo_root()
        .join("tmp")
        .join(format!("rune-parity-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = directory.join(format!("{name}.py"));
    std::fs::write(&source, content).unwrap();
    source
}

fn remove_workload(source: &Path) {
    if let Some(directory) = source.parent() {
        let _ = std::fs::remove_dir_all(directory);
    }
}

/// Builds `content` natively through `rune::cache::build` (checks, emits IR,
/// compiles with clang) and runs the produced binary, comparing its stdout and
/// exit status to CPython. Panics when the source cannot be compiled natively.
fn assert_native_output_matches_cpython(name: &str, content: &str) {
    let source = write_local_workload(name, content);
    let cpython = run_cpython(&source);
    assert_eq!(
        cpython.status,
        0,
        "cpython failed for {name}:\n{}",
        String::from_utf8_lossy(&cpython.stderr)
    );

    let source_content =
        std::fs::read_to_string(&source).unwrap_or_else(|e| panic!("read source: {e}"));
    let cache_dir = tmp_parity_cache_dir(name);
    let build = rune::cache::build(&source_content, &cache_dir, true, "3.14.4")
        .unwrap_or_else(|e| panic!("native build should succeed for {name}: {e}"));
    let output = Command::new(&build.binary)
        .output()
        .unwrap_or_else(|e| panic!("cannot run native binary for {name}: {e}"));
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs for {name}"
    );
    assert_eq!(
        output.stdout, cpython.stdout,
        "native stdout differs for {name}"
    );
    assert_eq!(
        output.stderr, cpython.stderr,
        "native stderr differs for {name}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

/// Creates a unique cache directory under the project `tmp/` so native build
/// artifacts never leave the repository tree.
fn tmp_parity_cache_dir(name: &str) -> PathBuf {
    let dir = repo_root()
        .join("tmp")
        .join("rune-parity-native")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn test_native_while_accumulator_matches_cpython() {
    assert_native_output_matches_cpython(
        "native-while-accumulator",
        "total = 0\ni = 0\nwhile i < 10:\n    total = total + i\n    i = i + 1\nprint(total)\n",
    );
}

#[test]
fn test_native_for_accumulator_matches_cpython() {
    assert_native_output_matches_cpython(
        "native-for-accumulator",
        "total = 0\nfor item in [1, 2, 3]:\n    total = total + item\nprint(total)\n",
    );
}

#[test]
fn test_native_conditional_assignment_matches_cpython() {
    assert_native_output_matches_cpython(
        "native-conditional-assignment",
        "flag = False\nif 2 > 1:\n    flag = True\n    total = 7\nelse:\n    total = 9\nprint(flag)\nprint(total)\n",
    );
}

#[test]
fn test_native_chained_assignment_matches_cpython() {
    assert_native_output_matches_cpython(
        "native-chained-assignment",
        "x = 0\ny = 0\nx = y = 5\nprint(x)\nprint(y)\n",
    );
}

#[test]
fn test_native_walrus_reassign_matches_cpython() {
    assert_native_output_matches_cpython(
        "native-walrus-reassign",
        "x = 0\nif (x := 5) > 0:\n    print(x)\nprint(x)\n",
    );
}

#[test]
fn native_compiles_void_call_statement() {
    // A bare call to a void function discards its result, so the native path
    // compiles it even though it has no `None`. Build it and run the binary.
    let source = write_local_workload(
        "void-call-statement",
        "def hello():\n    print(1)\n\n\nhello()\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-void-call-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a void call statement should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_void_method_call_statement() {
    // A bare call to a void method discards its result, so the native path
    // compiles it even though it has no `None`. Build it and run the binary.
    let source = write_local_workload(
        "void-method-call",
        "class C:\n    def m(self):\n        print(1)\n\n\nc = C()\n\nc.m()\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-void-method-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a void method call statement should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_float_comparison() {
    // Float arithmetic feeding a comparison compiles natively once float
    // operands are formatted as registers (#177). The result is a bool, so no
    // float-to-string conversion is involved.
    let source = write_local_workload("float-comparison", "x = 3.5\ny = 2.0\nprint(x + y > y)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-float-comparison-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a float comparison should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn value_context_void_call_declines() {
    // A void call whose result is used (`x = f()`) has no native `None`, so it
    // must decline even with the float operand fix (#177). The fallback then
    // matches CPython.
    let source = write_local_workload(
        "void-value-guard",
        "def f():\n    pass\n\n\nx = f()\nprint(x)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-void-guard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a value-context void call should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn parity_two_parameter_function() {
    let source = write_local_workload(
        "two-params",
        "def add(a: int, b: int) -> int:\n    return a + b\n\n\nprint(add(2, 3))\n",
    );
    assert_parity(&source);
    assert_native_compiles(&source);
    remove_workload(&source);
}

#[test]
fn parity_zero_argument_function() {
    let source = write_local_workload(
        "zero-params",
        "def answer():\n    return 42\n\n\nprint(answer())\n",
    );
    assert_parity(&source);
    assert_native_compiles(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_nested_def() {
    let source = write_local_workload(
        "nested-def",
        "def f():\n    def g():\n        return 1\n    return g()\nprint(f())\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_element_component_condition_and_loop() {
    let source = write_local_workload(
        "element",
        concat!(
            "def Button(label: str, items: list[str]):\n",
            "    return <button class={label}>{label}</button>\n\n\n",
            "def Tag(name: str, value: int):\n",
            "    return <i>{name}{value}</i>\n\n\n",
            "def Badge(active: int):\n",
            "    return <span>{ if active: <b>on</b> else: <i>off</i> }</span>\n\n\n",
            "def Items(items: list[int]):\n",
            "    return <ul>{ for item in items: <li>{item}</li> }</ul>\n\n\n",
            "print(Button(\"primary\", [1]))\n",
            "print(<Tag value={2} name=\"n\" />)\n",
            "print(Badge(1))\n",
            "print(Badge(0))\n",
            "print(Items([1, 2]))\n",
        ),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same("element/native-fallback", &source, &native, &fallback);
    remove_workload(&source);
    assert_eq!(native.status, 0);
    let stdout = String::from_utf8_lossy(&native.stdout);
    assert!(stdout.contains("<button class=\"primary\">primary</button>"));
    assert!(stdout.contains("<i>n2</i>"));
    assert!(stdout.contains("<span><b>on</b></span>"));
    assert!(stdout.contains("<span><i>off</i></span>"));
    assert!(stdout.contains("<ul><li>1</li><li>2</li></ul>"));
}

#[test]
fn parity_conditional_expression() {
    let source = write_local_workload(
        "conditional",
        "def pick(n: int) -> int:\n    return 1 if n else 2\n\n\nprint(pick(0))\nprint(pick(1))\n",
    );
    assert_parity(&source);
    assert_native_compiles(&source);
    remove_workload(&source);
}

#[test]
fn parity_fstring() {
    let source = write_local_workload(
        "fstring",
        "value = 7\nprint(f\"value={value}\")\nprint(f\"a {value + 1} b\")\n",
    );
    assert_parity(&source);
    assert_native_compiles(&source);
    remove_workload(&source);
}

#[test]
fn parity_keyword_arguments() {
    let source = write_local_workload(
        "keywords",
        "def sub(a: int, b: int) -> int:\n    return a - b\n\n\nprint(sub(b=1, a=5))\n",
    );
    assert_parity(&source);
    assert_native_compiles(&source);
    remove_workload(&source);
}

#[test]
fn parity_static_element() {
    let source = write_local_workload("static-element", "print(<p class=\"note\">hi</p>)\n");
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "static element/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p class=\"note\">hi</p>"));
}

#[test]
fn parity_element_with_expression() {
    let source = write_local_workload(
        "dynamic-element",
        "value = 7\nprint(<p>value {value}</p>)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "dynamic element/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p>value 7</p>"));
}

#[test]
fn parity_element_with_condition() {
    let source = write_local_workload(
        "element-condition",
        "value = 1\nprint(<p>{ if value: <b>on</b> else: <i>off</i> }</p>)\nvalue = 0\nprint(<p>{ if value: <b>on</b> else: <i>off</i> }</p>)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element condition/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    let stdout = String::from_utf8_lossy(&native.stdout);
    assert!(stdout.contains("<p><b>on</b></p>"));
    assert!(stdout.contains("<p><i>off</i></p>"));
}

#[test]
fn parity_element_with_loop() {
    let source = write_local_workload(
        "element-loop",
        "print(<ul>{ for item in [1, 2]: <li>{item}</li> }</ul>)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same("element loop/native-fallback", &source, &native, &fallback);
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1</li><li>2</li></ul>"));
}

#[test]
fn parity_element_returned_from_function() {
    let source = write_local_workload(
        "element-return",
        "def label(n: int):\n    return <p>value {n}</p>\n\n\nprint(label(7))\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element return/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p>value 7</p>"));
}

#[test]
fn parity_component_in_element() {
    let source = write_local_workload(
        "component-element",
        "def Badge(label: str):\n    return <b>{label}</b>\n\n\nprint(<Badge label=\"x\" />)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "component element/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<b>x</b>"));
}

#[test]
fn parity_element_with_loop_over_a_named_list() {
    let source = write_local_workload(
        "element-loop-name",
        "items = [1, 2]\nprint(<ul>{ for item in items: <li>{item}</li> }</ul>)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element loop name/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1</li><li>2</li></ul>"));
}

#[test]
fn parity_element_loop_over_a_list_parameter() {
    let source = write_local_workload(
        "element-list-param",
        "def render(items: list[int]):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\n\n\nprint(render([1, 2]))\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element list parameter/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1</li><li>2</li></ul>"));
}

#[test]
fn parity_element_loop_over_a_returned_list() {
    let source = write_local_workload(
        "element-returned-list",
        "def make():\n    return [1, 2]\n\n\ndef render(items: list[int]):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\n\n\nprint(render(make()))\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element returned list/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1</li><li>2</li></ul>"));
}

#[test]
fn parity_element_loop_with_unpacking() {
    let source = write_local_workload(
        "element-unpack",
        "print(<ul>{ for index, member in [[1, 2], [3, 4]]: <li>{index}-{member}</li> }</ul>)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element unpack/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1-2</li><li>3-4</li></ul>"));
}

#[test]
fn parity_element_attribute_expression() {
    let source = write_local_workload(
        "element-attribute",
        "def Button(label: str, variant: str):\n    return <button class={variant}>{label}</button>\n\n\nprint(Button(\"Go\", \"primary\"))\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element attribute/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(
        String::from_utf8_lossy(&native.stdout).contains("<button class=\"primary\">Go</button>")
    );
}

#[test]
fn parity_sum_over_a_list_parameter() {
    let source = write_local_workload(
        "sum-param",
        "def total(items: list[int]):\n    return sum(items)\n\n\nprint(total([1, 2, 3]))\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same("sum parameter/native-fallback", &source, &native, &fallback);
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert_eq!(String::from_utf8_lossy(&native.stdout).trim(), "6");
}

#[test]
fn parity_component_children() {
    let source = write_local_workload(
        "component-children",
        "def Card(children: str):\n    return <div class=\"card\">{children}</div>\n\n\nprint(<Card><b>hi</b></Card>)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "component children/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<div class=\"card\"><b>hi</b></div>"));
}

#[test]
fn parity_element_unpacking_a_list_parameter() {
    let source = write_local_workload(
        "element-unpack-param",
        "def render(pairs: list[list[int]]):\n    return <ul>{ for index, member in pairs: <li>{index}-{member}</li> }</ul>\n\n\nprint(render([[1, 2], [3, 4]]))\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element unpack parameter/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1-2</li><li>3-4</li></ul>"));
}

#[test]
fn parity_element_loop_over_a_call_returning_a_list() {
    let source = write_local_workload(
        "element-loop-call",
        "def make():\n    return [1, 2]\n\n\nprint(<ul>{ for item in make(): <li>{item}</li> }</ul>)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element loop call/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1</li><li>2</li></ul>"));
}

#[test]
fn parity_element_unpacking_a_call_returning_a_list() {
    let source = write_local_workload(
        "element-unpack-call",
        "def make():\n    return [[1, 2], [3, 4]]\n\n\nprint(<ul>{ for index, member in make(): <li>{index}-{member}</li> }</ul>)\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element unpack call/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1-2</li><li>3-4</li></ul>"));
}

#[test]
fn parity_string_condition() {
    let source = write_local_workload(
        "string-condition",
        "def check(name: str):\n    if name:\n        print(1)\n    else:\n        print(0)\n\n\ncheck(\"x\")\ncheck(\"\")\n",
    );
    assert_parity(&source);
    assert_native_compiles(&source);
    remove_workload(&source);
}

#[test]
fn parity_element_condition_on_a_string() {
    let source = write_local_workload(
        "element-string-condition",
        "def badge(name: str):\n    return <p>{ if name: <b>on</b> else: <i>off</i> }</p>\n\n\nprint(badge(\"x\"))\nprint(badge(\"\"))\n",
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element string condition/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p><b>on</b></p>"));
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p><i>off</i></p>"));
}

#[test]
fn parity_element_attribute_access() {
    let source = write_local_workload(
        "element-attribute-access",
        concat!(
            "class User:\n",
            "    def __init__(self, name: str):\n",
            "        self.name = name\n\n\n",
            "class Point:\n",
            "    def __init__(self, x: int, y: int):\n",
            "        self.x = x\n",
            "        self.y = y\n\n\n",
            "user = User(\"Ada\")\n",
            "point = Point(2, 3)\n",
            "print(<p>{user.name} {point.x} {point.y}</p>)\n",
        ),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element attribute access/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p>Ada 2 3</p>"));
}

#[test]
fn parity_element_instance_parameter() {
    let source = write_local_workload(
        "element-instance-param",
        concat!(
            "class User:\n",
            "    def __init__(self, name: str):\n",
            "        self.name = name\n\n\n",
            "def badge(user: User):\n",
            "    return <p>{user.name}</p>\n\n\n",
            "print(badge(User(\"Ada\")))\n",
        ),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element instance parameter/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p>Ada</p>"));
}

#[test]
fn parity_element_method_call() {
    let source = write_local_workload(
        "element-method",
        concat!(
            "class User:\n",
            "    def __init__(self, name: str):\n",
            "        self.name = name\n\n",
            "    def label(self):\n",
            "        return <b>{self.name}</b>\n\n\n",
            "user = User(\"Ada\")\n",
            "print(<p>{user.label()}</p>)\n",
        ),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element method/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p><b>Ada</b></p>"));
}

#[test]
fn parity_element_chained_attribute() {
    let source = write_local_workload(
        "element-chained-attribute",
        concat!(
            "class City:\n",
            "    def __init__(self, name: str):\n",
            "        self.name = name\n\n\n",
            "class Address:\n",
            "    def __init__(self, city: City):\n",
            "        self.city = city\n\n\n",
            "class User:\n",
            "    def __init__(self, address: Address):\n",
            "        self.address = address\n\n\n",
            "user = User(Address(City(\"Paris\")))\n",
            "print(<p>{user.address.city.name}</p>)\n",
        ),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element chained attribute/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<p>Paris</p>"));
}

#[test]
fn parity_element_loop_over_a_method_call() {
    let source = write_local_workload(
        "element-loop-method",
        concat!(
            "class Bag:\n",
            "    def __init__(self, first: int):\n",
            "        self.first = first\n\n",
            "    def items(self):\n",
            "        return [self.first, 2]\n\n\n",
            "bag = Bag(1)\n",
            "print(<ul>{ for item in bag.items(): <li>{item}</li> }</ul>)\n",
        ),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element loop method/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>1</li><li>2</li></ul>"));
}

#[test]
fn parity_element_loop_over_instances() {
    let source = write_local_workload(
        "element-loop-instances",
        concat!(
            "class User:\n",
            "    def __init__(self, name: str):\n",
            "        self.name = name\n\n\n",
            "a = User(\"Ada\")\n",
            "b = User(\"Bob\")\n",
            "print(<ul>{ for user in [a, b]: <li>{user.name}</li> }</ul>)\n",
        ),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same(
        "element loop instances/native-fallback",
        &source,
        &native,
        &fallback,
    );
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains("<ul><li>Ada</li><li>Bob</li></ul>"));
}

#[test]
fn parity_long_rendered_element() {
    let long = "x".repeat(300);
    let source = write_local_workload(
        "element-long",
        &format!("def long(name: str):\n    return <p>{{name}}</p>\n\n\nprint(long(\"{long}\"))\n"),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same("long element/native-fallback", &source, &native, &fallback);
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(String::from_utf8_lossy(&native.stdout).contains(&long));
}

#[test]
fn parity_for_and_while_loops() {
    let source = write_local_workload(
        "loops",
        concat!(
            "total = 0\n",
            "for value in [1, 2, 3]:\n",
            "    total = total + value\n",
            "print(total)\n",
            "for index in range(3):\n",
            "    print(index)\n",
            "n = 3\n",
            "while n:\n",
            "    print(n)\n",
            "    n = n - 1\n",
        ),
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_arithmetic_operators() {
    let source = write_local_workload(
        "arithmetic",
        concat!(
            "print(10 / 4)\n",
            "print(10 // 3)\n",
            "print(-7 // 2)\n",
            "print(-7 % 3)\n",
            "print(7 % -3)\n",
            "print(2 ** 10)\n",
            "print(2 ** 3 ** 2)\n",
            "print(-2 ** 2)\n",
            "print(1.5 + 2)\n",
            "print(2.5 * 1.5)\n",
            "print(2.5)\n",
            "print(123.456)\n",
        ),
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_comparisons_and_booleans() {
    let source = write_local_workload(
        "comparisons",
        concat!(
            "print(1 < 2)\n",
            "print(2 <= 2)\n",
            "print(3 > 2)\n",
            "print(3 >= 4)\n",
            "print(1 == 1)\n",
            "print(1 != 1)\n",
            "print(\"a\" < \"b\")\n",
            "print(1 == 1.0)\n",
            "print(\"a\" == \"a\")\n",
        ),
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_builtins() {
    let source = write_local_workload(
        "builtins",
        concat!(
            "print(len(\"abc\"))\n",
            "print(len([1, 2]))\n",
            "print(len(range(5)))\n",
            "print(str(12))\n",
            "print(int(\"7\"))\n",
            "print(float(2))\n",
            "print(bool(0))\n",
            "print(abs(-3))\n",
            "print(min(3, 1, 2))\n",
            "print(max([4, 9, 2]))\n",
            "print(sum(range(4)))\n",
            "print(sum([1, 2], 10))\n",
            "print(range(3))\n",
            "print(range(1, 7, 2))\n",
        ),
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_control_flow() {
    let source = write_local_workload(
        "control-flow",
        concat!(
            "def classify(n):\n",
            "    if n < 0:\n",
            "        return \"negative\"\n",
            "    elif n == 0:\n",
            "        return \"zero\"\n",
            "    else:\n",
            "        return \"positive\"\n",
            "for n in [-1, 0, 1]:\n",
            "    print(classify(n))\n",
            "total = 0\n",
            "for v in [1, 2, 3, 4, 5]:\n",
            "    if v % 2 == 0:\n",
            "        continue\n",
            "    if v > 4:\n",
            "        break\n",
            "    total += v\n",
            "print(total)\n",
            "x = 0\n",
            "while True:\n",
            "    x += 1\n",
            "    if x > 2:\n",
            "        break\n",
            "print(x)\n",
            "print(1 and 2)\n",
            "print(0 or \"x\")\n",
            "print(not 1)\n",
            "items = [10, 20, 30]\n",
            "print(items[0], items[-1])\n",
            "print(\"abc\"[1])\n",
        ),
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_data_structures() {
    let source = write_local_workload(
        "data-structures",
        concat!(
            "point = (2, 3)\n",
            "print(point, point[0], point[-1])\n",
            "user = {\"name\": \"Ada\", \"age\": 36}\n",
            "user[\"age\"] = 37\n",
            "user[\"city\"] = \"Paris\"\n",
            "print(user)\n",
            "print(len(user))\n",
            "for key in user:\n",
            "    print(key)\n",
            "a, b = 1, 2\n",
            "a, b = b, a\n",
            "print(a, b)\n",
            "x = y = 10\n",
            "print(x, y)\n",
            "print(30 in [10, 20, 30])\n",
            "print(5 not in [10])\n",
            "print(\"ad\" in \"Ada\")\n",
            "print(2 in range(5))\n",
            "print(1 < 2 < 3)\n",
            "print([1, \"a\", 2.5, True, None, (1, 2), {\"k\": \"v\"}])\n",
            "print((\"it's\", 'say \"hi\"'))\n",
            "items = [10, 20, 30]\n",
            "items[1] = 9\n",
            "print(items)\n",
        ),
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_class_inheritance() {
    let source = write_local_workload(
        "inheritance",
        concat!(
            "class Animal:\n",
            "    def __init__(self, name):\n",
            "        self.name = name\n",
            "    def speak(self):\n",
            "        return f\"{self.name} makes a sound\"\n",
            "    def describe(self):\n",
            "        return f\"{self.name} says: {self.speak()}\"\n",
            "class Dog(Animal):\n",
            "    def __init__(self, name, breed):\n",
            "        Animal.__init__(self, name)\n",
            "        self.breed = breed\n",
            "    def speak(self):\n",
            "        return f\"{self.name} barks\"\n",
            "class Puppy(Dog):\n",
            "    def speak(self):\n",
            "        return f\"{self.name} yips\"\n",
            "dog = Dog(\"Rex\", \"lab\")\n",
            "print(dog.name, dog.breed)\n",
            "print(dog.speak())\n",
            "print(dog.describe())\n",
            "print(Puppy(\"Bit\", \"pug\").describe())\n",
            "print(isinstance(dog, Dog), isinstance(dog, Animal))\n",
        ),
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_stdlib_import() {
    let source = write_local_workload(
        "stdlib-import",
        "import keyword\nprint(keyword.iskeyword(\"if\"), keyword.iskeyword(\"hello\"))\nfrom keyword import issoftkeyword\nprint(issoftkeyword(\"match\"))\n",
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_print_options() {
    let source = write_local_workload(
        "print-options",
        "print(1, 2, 3, sep=\"-\")\nprint(\"a\", end=\"\")\nprint(\"b\")\nprint()\n",
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_two() {
    let source = write_local_workload("print-two", "print(1, 2)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_with_statement() {
    let source = write_local_workload(
        "with-statement",
        "class C:\n    def __enter__(self):\n        return self\n    def __exit__(self, etype, value, tb):\n        pass\nwith C() as c:\n    x = 1\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn with_open_matches_cpython() {
    // `open` needs the interpreter (#261): the compiled helper stored
    // whatever `fopen` returned without checking it, so a missing file
    // exited 0 in silence while CPython raised FileNotFoundError. The
    // workload opens a data file that exists on every platform, through a
    // repo-root-relative path with forward slashes.
    let source = write_local_workload(
        "with-open",
        &format!(
            "with open('tmp/rune-parity-with-open-{}/data.txt') as f:\n    pass\n",
            std::process::id()
        ),
    );
    std::fs::write(source.parent().unwrap().join("data.txt"), "x").unwrap();
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn open_of_a_missing_file_reports_the_error_like_cpython() {
    // The divergence #261 described: the native path used to exit 0 with no
    // output at all. The comparison stops at the exception, because CPython
    // draws the fine grained location markers under the source line and its
    // exact shape follows the interpreter version.
    let source = write_local_workload(
        "open-missing",
        &format!(
            "with open('tmp/rune-parity-open-missing-{}/absent.txt') as f:\n    pass\n",
            std::process::id()
        ),
    );
    let native = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(
        native.status, cpython.status,
        "the exit status must match CPython"
    );
    assert_eq!(native.status, 1, "a missing file must fail");
    let native_stderr = String::from_utf8_lossy(&native.stderr);
    let cpython_stderr = String::from_utf8_lossy(&cpython.stderr);
    assert!(
        native_stderr.contains("FileNotFoundError"),
        "the native path must report the error, got: {native_stderr}"
    );
    assert!(
        cpython_stderr.contains("FileNotFoundError"),
        "the reference must report the error, got: {cpython_stderr}"
    );
    remove_workload(&source);
}

#[test]
fn native_compiles_method_call() {
    let source = write_local_workload(
        "method-call",
        "class C:\n    def __init__(self, x):\n        self.x = x\n    def get(self):\n        return self.x\nc = C(1)\nprint(c.get())\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_method_call_str_upper() {
    let source = write_local_workload("method-call-str-upper", "x = 'a'.upper()\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_lower_on_string_literal() {
    // `.lower()` compiles natively once the runtime emits `rune_str_lower`
    // (#183). Before that the Checker accepted it but the native build failed
    // at link time with an undefined reference, so the program silently fell
    // back; `assert_native_compiles` cannot see that, hence the direct build.
    let source = write_local_workload("method-call-str-lower", "x = \"abc\".lower()\nprint(x)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-lower-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("str.lower() on a string literal should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_abs_of_int_literals() {
    // `abs()` on integer literals compiles natively once the codegen lowers
    // it (#186); before that the call emitted an undefined `@abs` reference
    // and the program silently fell back.
    let source = write_local_workload(
        "abs-int-literals",
        "print(abs(-42))\nprint(abs(7))\nprint(abs(0))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-abs-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("abs() of int literals should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_abs_of_int_variable() {
    // `abs()` on an int held in a variable lowers the same way (#186).
    let source = write_local_workload(
        "abs-int-variable",
        "x = -5\nprint(abs(x))\ny = 3\nprint(abs(y))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-abs-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("abs() of an int variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn abs_of_string_declines() {
    // `abs("a")` must decline (the Checker rejects string arguments to
    // unknown functions); the fallback exits like CPython (TypeError) and
    // only the exit status is compared, since rune reports errors on stdout.
    let source = write_local_workload("abs-string-guard", "print(abs(\"a\"))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-abs-str-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "abs() of a string should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn user_defined_abs_is_not_hijacked() {
    // A user-defined `abs` must keep the generic call path and return the
    // user's value, not the built-in lowering (#186). The program compiles
    // natively or declines; either way the output must match CPython.
    let source = write_local_workload(
        "abs-user-defined",
        "def abs(x):\n    return x\n\n\nprint(abs(-5))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-abs-user-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let cpython = run_cpython(&source);
    match rune::cache::build(&content, &cache_dir, true, "3.14.4") {
        Ok(build) => {
            let output = std::process::Command::new(&build.binary)
                .output()
                .expect("run native binary");
            assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
            assert_eq!(
                output.status.code().unwrap_or(-1),
                cpython.status,
                "native exit status differs"
            );
        }
        Err(_) => {
            let rune = run_rune_native(&source);
            assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
            assert_eq!(rune.status, cpython.status, "fallback status differs");
        }
    }
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn abs_of_float_declines() {
    // `abs(1.5)` reaches the codegen, where the int-only lowering declines
    // (#186); the fallback then matches CPython exactly.
    let source = write_local_workload("abs-float-guard", "print(abs(1.5))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-abs-float-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "abs() of a float should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_import_module() {
    let source = write_local_workload("import-module", "import math\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_from_import() {
    let source = write_local_workload(
        "from-import",
        "from math import floor\nx = floor(5)\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_binary_floordiv() {
    let source = write_local_workload("binary-floordiv", "x = 7 // 2\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_binary_mod() {
    let source = write_local_workload("binary-mod", "x = 7 % 2\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_binary_pow() {
    let source = write_local_workload("binary-pow", "x = 2 ** 3\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_assign_float() {
    let source = write_local_workload("assign-float", "x = 1.5\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_binary_div() {
    // Float printing declines (#175/#176), so the division result is observed
    // through a comparison rather than printed.
    let source = write_local_workload("binary-div", "x = 7 / 2\nprint(x > 3)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_try_finally() {
    let source = write_local_workload(
        "try-finally",
        "x = 1\ntry:\n    x = 2\nfinally:\n    x = 3\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_try_except_else() {
    let source = write_local_workload(
        "try-except-else",
        "x = 1\ntry:\n    x = 2\nexcept:\n    x = 3\nelse:\n    x = 4\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_try_except_typed() {
    let source = write_local_workload(
        "try-except-typed",
        "x = 1\ntry:\n    x = 2\nexcept ValueError:\n    x = 3\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_try_except_else_raised() {
    let source = write_local_workload(
        "try-except-else-raised",
        "x = 1\ntry:\n    raise 1\nexcept:\n    x = 3\nelse:\n    x = 4\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_binary_in() {
    let source = write_local_workload(
        "binary-in",
        "x = 1 in [1, 2]\nprint(x)\ny = 5 in [1, 2]\nprint(y)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_binary_notin() {
    let source = write_local_workload(
        "binary-notin",
        "x = 5 not in [1, 2]\nprint(x)\ny = 1 not in [1, 2]\nprint(y)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_raise_bare() {
    let source = write_local_workload(
        "raise-bare",
        "x = 1\ntry:\n    try:\n        raise 1\n    except:\n        raise\nexcept:\n    x = 2\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_a_list_slice() {
    // A slice is a run-time list, so it carries its bool-ness for the printer
    // and an empty range prints as two brackets.
    let source = write_local_workload(
        "list-slice-print",
        "xs = [1, 2, 3]\nprint(xs[0:2])\nprint(xs[1:])\nprint(xs[:2])\nprint(xs[2:1])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_dict_view_loops() {
    // The counter walks the entries and each slot holds a key followed by its
    // value, so the key sits at 2i + 1 and the value at 2i + 2.
    let source = write_local_workload(
        "dict-views",
        "d = {1: 2, 3: 4}\nfor k, v in d.items():\n    print(k, v)\nfor v in d.values():\n    print(v)\nfor k, v in {}.items():\n    print(k)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_iteration_over_dict_keys() {
    // Iterating a dict walks its keys in insertion order, which is the order
    // the flat array holds them.
    let source = write_local_workload(
        "dict-iterate",
        "d = {1: 2, 3: 4}\nfor k in d:\n    print(k)\nfor k in {}:\n    print(k)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_a_dict() {
    // The flat array holds key and value pairs in insertion order, which is
    // the order CPython prints them.
    let source = write_local_workload(
        "dict-print",
        "print({1: 2})\nprint({})\nprint({10: 20, 3: 40})\nprint({-1: 2})\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_int_of_a_decimal_literal() {
    // The value is known at compile time, so the call folds; a runtime string
    // or a text the fold cannot prove declines and the fallback computes it.
    let source = write_local_workload(
        "int-literal",
        "print(int('3'))\nprint(int('-3'))\nprint(int('007'))\nprint(int('3') + 1)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_dict_membership() {
    // Only the keys are compared, which is what CPython does: a value that
    // happens to equal the tested key is not a hit.
    let source = write_local_workload(
        "dict-membership",
        "print(1 in {1: 2})\nprint(3 in {1: 2})\nprint(1 in {})\nprint(10 in {1: 10})\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_dict_membership_with_not_in() {
    let source = write_local_workload(
        "dict-membership-not",
        "d = {1: 2, 3: 4}\nprint(1 not in d)\nprint(9 not in d)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_an_inline_suite() {
    // CPython accepts a statement on the same line as the colon; the lexer
    // only emits indentation tokens across lines, so the parser now tells the
    // two apart after the colon instead of demanding an indented block.
    let source = write_local_workload(
        "inline-suite",
        "if 1: print(1)\nfor i in [1, 2]: print(i)\ndef f(): return 7\nprint(f())\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_split() {
    // The fields are counted with the same walk that copies them, so an empty
    // subject yields one empty field and consecutive separators keep theirs.
    let source = write_local_workload(
        "str-split",
        "print('a,b,c'.split(','))\nprint(''.split(','))\nprint('a,,b'.split(','))\nprint('abc'.split(','))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_split_over_a_variable_and_newlines() {
    let source = write_local_workload(
        "str-split-variable",
        "s = 'x-y-z'\nprint(s.split('-'))\nprint('a\\\\nb'.split('\\\\n'))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_round_of_literals() {
    // Half rounds to even, which is what CPython does, and the fold happens
    // before the argument is evaluated so a negated literal folds too.
    let source = write_local_workload(
        "round-literal",
        "print(round(3.7))\nprint(round(2.5), round(3.5), round(-2.5))\nprint(round(3), round(0.5))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_of_zip() {
    // Each pair is a fresh tuple buffer whose pointer the outer list stores;
    // the inner shapes were recorded at build time for the printer.
    let source = write_local_workload(
        "zip-materialize",
        "print(list(zip([1, 2], [3, 4])))\nzs = list(zip([1, 2, 3], [4, 5]))\nprint(zs, len(zs))\nprint(list(zip([], [1])))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_nested_tuples() {
    let source = write_local_workload(
        "nested-tuples",
        "print([(1, 2), (3, 4)])\nprint([[1, 2], [3]])\nprint(((1, 2), (3, 4)))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_zip_loop() {
    // The loop stops at the shorter list, and a single target binds a fresh
    // two-element tuple per iteration.
    let source = write_local_workload(
        "zip-loop",
        "for a, b in zip([1, 2, 3], [10, 20]):\n    print(a, b)\nfor p in zip([1, 2], [3, 4]):\n    print(p)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_zip_loop_over_grown_and_bool_lists() {
    let source = write_local_workload(
        "zip-loop-grown",
        "xs = []\nfor i in range(3):\n    xs.append(i)\nfor a, b in zip(xs, [10, 20, 30, 40]):\n    print(a, b)\nfor a, b in zip([True, False], [1, 2]):\n    print(a, b)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_append() {
    // Growth doubles through realloc, and every name sharing the buffer
    // follows it.
    let source = write_local_workload(
        "list-append",
        "xs = [1, 2]\nxs.append(3)\nprint(xs)\nys = xs\nxs.append(4)\nprint(ys, len(ys))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_append_in_a_loop() {
    // The variable is bound through a pointer slot, so growth inside the loop
    // reloads the current buffer every iteration and aliases follow it.
    let source = write_local_workload(
        "list-append-loop",
        "xs = [1]\nys = xs\nfor i in range(4):\n    xs.append(i)\nprint(xs)\nprint(ys)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_append_edges() {
    let source = write_local_workload(
        "list-append-edge",
        "xs = []\nxs.append(1)\nflags = [True]\nflags.append(False)\nprint(xs, flags)\nprint(xs.append(2), xs)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_reverse() {
    // A literal list prints its folded form, so the reversal must drop that
    // entry; the alias case pins the shared buffer.
    let source = write_local_workload(
        "list-reverse",
        "xs = [1, 2, 3]\nxs.reverse()\nprint(xs)\nprint(xs.reverse())\nprint(xs)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_reverse_of_an_alias() {
    let source = write_local_workload(
        "list-reverse-alias",
        "xs = [1, 2, 3]\nys = xs\nxs.reverse()\nprint(ys)\nflags = [True, False]\nflags.reverse()\nprint(flags)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_index() {
    // The walk stops at the first match, so a repeated value reports its
    // first position.
    let source = write_local_workload(
        "list-index",
        "xs = [1, 2, 1]\nprint(xs.index(2))\nprint(xs.index(1))\nprint([9, 9].index(9))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn list_index_of_absent_value_reports_value_error() {
    // CPython raises ValueError with a traceback on stderr; the compiled path
    // reports the same message on stdout and exits 1, like every other
    // documented runtime error. This test asserts that convention, not
    // byte parity with CPython.
    let source = write_local_workload("list-index-absent", "xs = [1, 2]\nprint(xs.index(9))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-listindex-absent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("an absent index should build natively and fail at run time");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    assert_eq!(output.status.code().unwrap_or(-1), 1, "must exit 1");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("ValueError: list.index(x): x not in list"),
        "must report ValueError, got: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_count() {
    // The counter starts at zero and every match adds one, so an absent value
    // needs no special case.
    let source = write_local_workload(
        "list-count",
        "print([1, 2, 1].count(1))\nprint([1, 2, 3].count(9))\nprint([].count(1))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_bool_list_count() {
    let source = write_local_workload(
        "list-count-bool",
        "print([True, False, True].count(True))\nprint([True, False].count(False))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_sorted_in_reverse() {
    // The ascending run is reversed in place, which is observationally the
    // same as CPython's stable descending sort for a list of ints and bools,
    // where equal elements are indistinguishable.
    let source = write_local_workload(
        "sorted-reverse",
        "xs = [5, 3, 9, 1]\nys = sorted(xs, reverse=True)\nprint(ys)\nprint(xs)\nprint(sorted([], reverse=True))\nprint(sorted([2, 2, 1], reverse=True))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_concatenation() {
    // The result is a fresh buffer holding both element runs, so neither
    // source list is touched.
    let source = write_local_workload(
        "list-concat",
        "xs = [1, 2]\nys = [3]\nprint(xs + ys)\nprint([] + [])\nprint([1] + [])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_bool_list_concatenation() {
    let source = write_local_workload(
        "list-concat-bool",
        "xs = [True, False]\nprint(xs + xs)\nprint([True] + [])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_dict_get_with_a_default() {
    // The default is written into the result slot before the scan, so a
    // missing key leaves it there.
    let source = write_local_workload(
        "dict-get",
        "d = {1: 10, 2: 20}\nprint(d.get(2, -1))\nprint(d.get(9, -1))\nprint({}.get(5, 7))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_a_bound_exception() {
    // Stage 1 of #264: `except Type as name` binds the heap exception object
    // and prints what `str(e)` shows.
    let source = write_local_workload(
        "bound-exception",
        "try:\n    raise ValueError(\"boom\")\nexcept ValueError as e:\n    print(e)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_repetition() {
    // Both sides of the operator repeat the string into a fresh buffer.
    let source = write_local_workload(
        "str-repeat",
        "print('ab' * 3)\nprint(3 * 'ab')\ns = 'x'\nprint(s * 4)\nprint('a' * 2 + 'b')\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_repetition_edges() {
    // A count below one yields the empty string, and a repeated empty string
    // stays empty.
    let source = write_local_workload(
        "str-repeat-edge",
        "print(len('ab' * 0))\nprint(len('ab' * -1))\nprint(len('' * 5))\nprint(len('ab' * 1))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_replace() {
    // Swaps happen left to right without overlapping, and the result is a
    // fresh buffer, so the subject keeps its own bytes.
    let source = write_local_workload(
        "str-replace",
        "print('a-b-c'.replace('-', '+'))\nprint('aaa'.replace('aa', 'x'))\nprint('abc'.replace('xyz', 'Q'))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_replace_insertion_and_deletion() {
    // An empty needle is the insertion case CPython defines, and an empty
    // replacement deletes every match.
    let source = write_local_workload(
        "str-replace-edge",
        "print('abc'.replace('', '-'))\nprint('a-b'.replace('-', ''))\nprint('abc'.replace('', ''))\nprint(''.replace('a', 'b'))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_find() {
    // CPython counts characters, so a subject holding a multi-byte character
    // must not report a byte offset.
    let source = write_local_workload(
        "str-find",
        "print('hello'.find('ll'))\nprint('hello'.find('xyz'))\nprint('hello'.find(''))\nprint('café'.find('f'))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_find_over_multibyte_subjects() {
    let source = write_local_workload(
        "str-find-utf8",
        "s = '日本語abc'\nprint(s.find('a'))\nprint(s.find('語'))\nprint(s.find('x'))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_strip_variants() {
    // The three forms share one run-time helper driven by a mode bit, and the
    // helper copies the kept slice into a fresh buffer.
    let source = write_local_workload(
        "str-strip",
        "print(len('  x '.strip()))\nprint(len('  x'.lstrip()))\nprint(len('x  '.rstrip()))\nprint('[' + ' a b '.strip() + ']')\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_strip_of_blank_and_empty_strings() {
    // A blank string strips to nothing and an empty string stays empty; the
    // default set covers space, tab, newline, carriage return, vertical tab
    // and form feed.
    let source = write_local_workload(
        "str-strip-edge",
        "print(len('   '.strip()))\nprint(len(''.strip()))\nprint(len('\\ta\\r\\n'.strip()))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_startswith_and_endswith() {
    // The subject and the prefix are both native strings, so the comparison
    // runs on bytes; the suffix path proves the subject is long enough
    // before it offsets into it.
    let source = write_local_workload(
        "str-prefix",
        "print('hello'.startswith('he'))\nprint('hello'.startswith('xyz'))\nprint('hello'.endswith('lo'))\nprint('hello'.endswith('he'))\nprint('abc'.endswith('abcdef'))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_prefix_on_empty_and_whole_strings() {
    // An empty prefix or suffix is true, and a suffix as long as the subject
    // still matches.
    let source = write_local_workload(
        "str-prefix-edge",
        "print('hello'.startswith(''))\nprint('hello'.endswith(''))\nprint('hello'.endswith('hello'))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_a_list_comprehension() {
    // The comprehension result keeps its count in the header slot, so the
    // printer walks the elements at run time instead of declining (#195).
    let source = write_local_workload(
        "listcomp-print",
        "items = [1, 2, 3]\nprint([x * 2 for x in items])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_a_bool_list_comprehension() {
    // A bool element expression keeps the bool-ness of the result, so the
    // list prints True and False like CPython.
    let source = write_local_workload(
        "listcomp-print-bool",
        "print([x > 1 for x in [1, 2]])\nprint([x for x in [True, False]])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_sorted_of_an_int_list() {
    // `sorted` copies the elements into a fresh buffer and insertion-sorts
    // it, which is stable like CPython's `sorted`; the source list keeps its
    // own order.
    let source = write_local_workload(
        "sorted-int-list",
        "xs = [5, 3, 9, 1]\nys = sorted(xs)\nprint(ys)\nprint(xs)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_sorted_of_an_empty_and_single_list() {
    let source = write_local_workload(
        "sorted-small-lists",
        "print(sorted([]))\nprint(sorted([7]))\nprint(sorted([2, 2, 1]))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_sorted_of_a_bool_list() {
    let source = write_local_workload(
        "sorted-bool-list",
        "xs = [True, False, True]\nprint(sorted(xs))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_unhandled_raise_reports_the_python_traceback() {
    // The compiled path carries no file, line or source text, so an unhandled
    // raise declines and the interpreter renders CPython's traceback. Before
    // the decline the native binary printed "Unhandled exception" on stdout.
    let source = write_local_workload("unhandled-raise", "raise ValueError(\"boom\")\n");
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_assert_message() {
    let source = write_local_workload(
        "assert-message",
        "x = 1\nassert x == 1, 'bad value'\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_large_loop_rendering() {
    let items = (0..6000)
        .map(|number| number.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let source = write_local_workload(
        "element-loop-large",
        &format!("items = [{items}]\nprint(<ul>{{ for item in items: <li>{{item}}</li> }}</ul>)\n"),
    );
    let native = run_rune_native(&source);
    let fallback = run_rune_fallback(&source);
    assert_same("large loop/native-fallback", &source, &native, &fallback);
    remove_workload(&source);
    assert_eq!(native.status, 0);
    assert!(native.stdout.len() > 65536);
}

#[test]
fn parity_integer_overflow() {
    let dir = std::env::temp_dir().join(format!("rune-parity-overflow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("overflow.py");
    std::fs::write(
        &source,
        "def bump(n):\n    return n + 1\n\n\nprint(bump(9223372036854775807))\n",
    )
    .unwrap();
    let native = run_rune_native(&source);
    assert_eq!(native.status, 1, "native overflow must exit 1");
    assert!(
        String::from_utf8_lossy(&native.stdout).contains("OverflowError: integer overflow"),
        "native stdout: {}",
        String::from_utf8_lossy(&native.stdout)
    );
    let fallback = run_rune_fallback(&source);
    let cpython = run_cpython(&source);
    assert_same("fallback/cpython", &source, &fallback, &cpython);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn native_compiles_break_and_continue() {
    let source = write_local_workload(
        "break-continue",
        "i = 0\ntotal = 0\nwhile i < 10:\n    i = i + 1\n    if i == 3:\n        continue\n    if i == 8:\n        break\n    total = total + i\nprint(total)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_break_and_continue_in_for_loop() {
    let source = write_local_workload(
        "for-break-continue",
        "total = 0\nfor i in [1, 2, 3, 4, 5]:\n    if i == 2:\n        continue\n    if i == 5:\n        break\n    total = total + i\nprint(total)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_and_or_not() {
    let source = write_local_workload(
        "and-or-not",
        "print(not False)\nprint(not 0)\nprint(not [])\nprint(not \"\")\nprint(0 and 9223372036854775807)\nprint(1 or 9223372036854775807)\nprint(0 and (9223372036854775807 + 1))\nprint(1 or (9223372036854775807 + 1))\nprint((1 < 2) and (3 < 4))\nprint((1 > 2) or (3 < 4))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_unary_negation() {
    let source = write_local_workload(
        "unary-negation",
        "print(-5)\nprint(-(2 + 3))\nx = 7\nprint(-x)\nprint(-(-4))\nprint(-True)\nprint(-False)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_subscript_and_assignment() {
    let source = write_local_workload(
        "list-subscript",
        "items = [4, 5, 6]\nprint(items[0])\nprint(items[-1])\nitems[1] = 9\nprint(items[1])\ni = 2\nprint(items[i - 2])\nitems[-2] = 7\nprint(items[1])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_assert() {
    let source = write_local_workload("assert-ok", "x = 5\nassert x == 5\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_assert_reports_error() {
    let source = write_local_workload("assert-fail", "assert False\nprint(\"unreachable\")\n");
    let ir = rune_bin()
        .arg(&source)
        .arg("--emit-ir")
        .output()
        .expect("run rune --emit-ir");
    assert_eq!(ir.status.code().unwrap_or(-1), 0);
    let native = run_rune_native(&source);
    assert_eq!(native.status, 1);
    remove_workload(&source);
}

#[test]
fn native_compiles_named() {
    let source = write_local_workload(
        "named-walrus",
        "x = 0\nif (n := 3) > 0:\n    print(n)\nprint(x)\nif (m := 0):\n    print(\"unreachable\")\nprint(m)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_slice() {
    let source = write_local_workload(
        "slice",
        "items = [1, 2, 3, 4, 5]\nx = items[1:4]\nprint(x[0])\nprint(x[2])\ny = items[:2]\nprint(y[0])\nz = items[2:]\nprint(z[0])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_tuple() {
    let source = write_local_workload(
        "tuple",
        "t = (1, 2, 3)\nprint(t[0])\nprint(t[-1])\nprint(t[1])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_dict() {
    let source = write_local_workload("dict", "d = {1: 10, 2: 20}\nprint(d[1])\nprint(d[2])\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_list_comp() {
    let source = write_local_workload(
        "list-comp",
        "items = [1, 2, 3, 4, 5]\nsquares = [x * x for x in items]\nprint(squares[0])\nprint(squares[4])\nevens = [x for x in items if x % 2 == 0]\nprint(evens[0])\nprint(evens[1])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_set_and_in() {
    let source = write_local_workload(
        "set-and-in",
        "s = {1, 2, 3}\nprint(2 in s)\nprint(5 in s)\nprint(1 in s)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_set_comp() {
    let source = write_local_workload(
        "set-comp",
        "items = [1, 2, 3, 4, 5]\nsquares = {x * x for x in items}\nprint(4 in squares)\nprint(25 in squares)\nprint(10 in squares)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_dict_comp() {
    let source = write_local_workload(
        "dict-comp",
        "items = [1, 2, 3]\nd = {x: x * 10 for x in items}\nprint(d[1])\nprint(d[3])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_lambda() {
    let source = write_local_workload(
        "lambda",
        "f = lambda x: x + 1\nprint(f(5))\nprint(f(10))\ng = lambda x: x * 2\nprint(g(3))\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_float() {
    let source = write_local_workload(
        "float",
        "x = 3.5\ny = 2.25\nprint(x + y)\nprint(x * y)\nprint(x > y)\n",
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_try_raise() {
    let source = write_local_workload(
        "try-raise",
        "x = 1\ntry:\n    raise x\nexcept:\n    x = 2\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_try_no_raise() {
    let source = write_local_workload(
        "try-no-raise",
        "x = 1\ntry:\n    x = 2\nexcept:\n    x = 3\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_if_branch_merge() {
    let source = write_local_workload(
        "if-branch-merge",
        "x = 1\nif True:\n    x = 2\nelse:\n    x = 3\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_try_finally() {
    let source = write_local_workload(
        "try-finally",
        "x = 1\ntry:\n    x = 2\nfinally:\n    x = 3\nprint(x)\n",
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn parity_try_except_typed() {
    // `except ValueError:` is compiled natively (typed handler treated like a
    // bare `except:` until exception types are implemented). When no exception
    // is raised, the handler is skipped and the try body's value is kept.
    let source = write_local_workload(
        "try-except-typed",
        "x = 1\ntry:\n    x = 2\nexcept ValueError:\n    x = 3\nprint(x)\n",
    );
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_global() {
    let source = write_local_workload("global-name", "global x\nx = 1\nx = 2\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_del() {
    let source = write_local_workload(
        "del-name",
        "x = 5\ny = 2\ndel x\nx = y\nprint(x)\ndel y\nprint(x)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_set_attribute() {
    let source = write_local_workload(
        "set-attribute",
        "class Counter:\n    def __init__(self, start):\n        self.start = start\n\nc = Counter(5)\nc.start = 9\nprint(c.start)\nc.start = c.start + 1\nprint(c.start)\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_assign_targets_and_aug_assign_target() {
    let source = write_local_workload(
        "assign-targets",
        "a = b = 5\nprint(a)\nprint(b)\nitems = [1, 2, 3]\nitems[0] += 2\nitems[-1] *= 3\na = b = items[1]\nprint(a)\nprint(b)\nprint(items[0])\nprint(items[2])\n",
    );
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_list_subscript_reports_index_error() {
    let source = write_local_workload("list-index-error", "items = [4, 5]\nprint(items[5])\n");
    let ir = rune_bin()
        .arg(&source)
        .arg("--emit-ir")
        .output()
        .expect("emit native IR");
    assert_eq!(ir.status.code().unwrap_or(-1), 0);
    let native = run_rune_native(&source);
    assert_eq!(native.status, 1);
    assert!(
        String::from_utf8_lossy(&native.stdout).contains("IndexError: list index out of range"),
        "native stdout: {}",
        String::from_utf8_lossy(&native.stdout)
    );
    let fallback = run_rune_fallback(&source);
    let cpython = run_cpython(&source);
    assert_same("fallback/cpython", &source, &fallback, &cpython);
    remove_workload(&source);
}

#[test]
fn native_compiles_len_of_list_literal() {
    // `len()` of a list literal compiles natively once the codegen lowers
    // it (#189); the length is a compile-time field of the list value.
    let source = write_local_workload("len-list-literal", "print(len([1, 2]))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-len-list-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("len() of a list literal should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_len_of_list_variable() {
    // A list held in a variable carries its length too (#189).
    let source = write_local_workload("len-list-variable", "x = [1, 2, 3]\nprint(len(x))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-len-list-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("len() of a list variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_len_of_string_variable() {
    // A string held in a variable has a compile-time length in its global
    // (#189). A string literal argument would decline in the Checker on this
    // base, so the test routes through a variable.
    let source = write_local_workload("len-string-variable", "s = \"abc\"\nprint(len(s))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-len-str-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("len() of a string variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_len_of_fstring_variable() {
    // An f-string variable is a string pointer; `len()` lowers to a runtime
    // `strlen` call (#189).
    let source = write_local_workload("len-fstring-variable", "s = f\"{1 + 1}\"\nprint(len(s))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-len-fstring-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("len() of an f-string variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn len_of_non_container_declines() {
    // `len(1.5)` reaches the codegen, where the container-only lowering
    // declines (#189); the fallback exits like CPython (TypeError) and only
    // the exit status is compared, since rune reports errors on stdout.
    let source = write_local_workload("len-float-guard", "print(len(1.5))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-len-float-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "len() of a float should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn len_of_no_args_declines() {
    // `len()` with no argument declines through the arity guard (#189).
    let source = write_local_workload("len-no-args-guard", "print(len())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-len-noargs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "len() with no argument should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn test_whole_float_print_matches_cpython_or_declines() {
    assert_matches_cpython_or_declines("float-whole", "print(2.0)\n");
}

#[test]
fn test_true_division_float_print_matches_cpython_or_declines() {
    assert_matches_cpython_or_declines("float-div", "print(10 / 3)\n");
}

#[test]
fn test_negative_power_matches_cpython_or_declines() {
    assert_matches_cpython_or_declines("pow-neg", "print(2 ** -1)\n");
}

fn assert_matches_cpython_or_declines(name: &str, content: &str) {
    let source = write_local_workload(name, content);
    let cpython = run_cpython(&source);
    assert_eq!(
        cpython.status,
        0,
        "cpython failed for {name}: {}",
        String::from_utf8_lossy(&cpython.stderr)
    );

    let source_content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-decline-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let outcome = rune::cache::build(&source_content, &cache_dir, true, "3.14.4");
    let _ = std::fs::remove_dir_all(&cache_dir);

    match outcome {
        Ok(build) => {
            let output = Command::new(&build.binary)
                .output()
                .expect("run native binary");
            assert_eq!(
                output.status.code().unwrap_or(-1),
                cpython.status,
                "native exit status differs for {name}"
            );
            assert_eq!(
                output.stdout, cpython.stdout,
                "native stdout differs for {name}"
            );
        }
        Err(_) => {
            // Declined to the interpreter: the observable run must fall back
            // and match CPython.
            let rune = run_rune_native(&source);
            assert_eq!(
                rune.status, cpython.status,
                "fallback exit status differs for {name}"
            );
            assert_eq!(
                rune.stdout, cpython.stdout,
                "fallback stdout differs for {name}"
            );
        }
    }
    remove_workload(&source);
}

#[test]
fn native_compiles_upper_on_string_variable() {
    // A string held in a variable compiles `.upper()` natively once the
    // Checker accepts tracked string variables (#182). The result is a
    // string pointer, which the native print path already renders.
    let source = write_local_workload("upper-string-variable", "s = \"abc\"\nprint(s.upper())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-upper-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("str.upper() on a string variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_upper_on_fstring_variable() {
    // A variable bound to an f-string holds a string pointer, so `.upper()`
    // needs the pointer operand form too (#182).
    let source = write_local_workload("upper-fstring-variable", "s = f\"{1}\"\nprint(s.upper())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-upper-fstring-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("str.upper() on an f-string variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn unknown_string_method_declines() {
    // A method the native path does not implement must decline even on a
    // string variable (#182), so the interpreter fallback handles it. The
    // fallback exits like CPython (uncaught attribute error); error output
    // goes to stdout in rune, so only the exit status is compared.
    let source = write_local_workload("unknown-string-method", "s = \"abc\"\nprint(s.foo())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-unknown-method-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "an unknown method on a string should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn string_method_on_non_string_declines() {
    // `.upper()` on a value the Checker does not track as a string must
    // decline (#182). The fallback exits like CPython; only the status is
    // compared because rune reports errors on stdout.
    let source = write_local_workload("upper-non-string", "x = 1\nprint(x.upper())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-upper-nonstring-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a method call on a non-string should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_range_literal() {
    // `for i in range(3)` lowers to a counter loop once the Checker and the
    // codegen accept it (#191); the body prints each counter value.
    let source = write_local_workload("for-range-literal", "for i in range(3):\n    print(i)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-for-range-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over range() should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_range_start_stop() {
    // Two-argument range: the counter starts at the first bound (#191).
    let source = write_local_workload(
        "for-range-start-stop",
        "for i in range(1, 4):\n    print(i)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-for-range-ss-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over range(start, stop) should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_range_step() {
    // Three-argument range with a positive literal step (#191).
    let source = write_local_workload("for-range-step", "for i in range(0, 6, 2):\n    print(i)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-for-range-step-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over range(start, stop, step) should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_range_variable_bound() {
    // The stop bound may be a runtime int held in a variable (#191).
    let source = write_local_workload(
        "for-range-variable",
        "n = 3\nfor i in range(n):\n    print(i)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-for-range-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over range(variable) should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_range_empty() {
    // An empty range runs the body zero times and falls through (#191).
    let source = write_local_workload(
        "for-range-empty",
        "for i in range(0):\n    print(i)\nprint(1)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-for-range-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over an empty range should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn for_over_range_negative_step_declines() {
    // A negative step declines on this unit (#191); the fallback matches
    // CPython.
    let source = write_local_workload(
        "for-range-negstep",
        "for i in range(5, 0, -1):\n    print(i)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-for-range-neg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a negative step should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn range_as_value_declines() {
    // `range()` as a value (not a for iterable) keeps declining (#191); only
    // for-over-range lowers.
    let source = write_local_workload("range-as-value", "x = range(3)\nprint(x)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-range-value-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "range() as a value should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_min_max_of_int_literals() {
    // `min`/`max` over int literals compile natively once the codegen lowers
    // them (#193); before that the calls emitted undefined references.
    let source = write_local_workload(
        "minmax-literals",
        "print(min(3, 1, 2))\nprint(max(3, 1, 2))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("min/max of int literals should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn min_with_single_int_declines() {
    // CPython rejects `min(5)` (a single argument must be an iterable), so
    // the single-int form declines (#193); the fallback exits like CPython
    // (TypeError) and only the status is compared, since rune reports errors
    // on stdout.
    let source = write_local_workload("minmax-single", "print(min(5))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-single-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "min() of a single int should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_min_max_with_negatives() {
    // Negative arguments compare signed (#193).
    let source = write_local_workload(
        "minmax-negatives",
        "print(min(-1, -3, 2))\nprint(max(-1, -3, 2))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-neg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("min/max with negatives should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_min_max_of_bools() {
    // All-bool arguments fold to a bool result, so the winner prints as
    // True/False like CPython (#193).
    let source = write_local_workload(
        "minmax-bools",
        "print(min(True, False))\nprint(max(True, False))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-bools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("min/max of bools should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn min_max_of_mixed_bool_int_declines() {
    // CPython returns the winning argument's own type (`max(True, 0)` prints
    // `True`), which the int-only fold cannot represent, so mixed arguments
    // decline (#193); the fallback matches CPython.
    let source = write_local_workload("minmax-mixed", "print(max(True, 0))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-mixed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "min/max of mixed bool and int should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_min_max_of_variables() {
    // Arguments held in variables lower the same way (#193).
    let source = write_local_workload(
        "minmax-variables",
        "a = 4\nb = 7\nprint(min(a, b))\nprint(max(a, b))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("min/max of variables should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn user_defined_min_is_not_hijacked() {
    // A user-defined `min` keeps the generic call path and returns the
    // user's value, not the built-in lowering (#193).
    let source = write_local_workload(
        "minmax-user-defined",
        "def min(a, b):\n    return a\n\n\nprint(min(3, 1))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-user-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let cpython = run_cpython(&source);
    match rune::cache::build(&content, &cache_dir, true, "3.14.4") {
        Ok(build) => {
            let output = std::process::Command::new(&build.binary)
                .output()
                .expect("run native binary");
            assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
            assert_eq!(
                output.status.code().unwrap_or(-1),
                cpython.status,
                "native exit status differs"
            );
        }
        Err(_) => {
            let rune = run_rune_native(&source);
            assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
            assert_eq!(rune.status, cpython.status, "fallback status differs");
        }
    }
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn min_of_string_variables_declines() {
    // `min` of string variables reaches the codegen, where the int-only
    // lowering declines (#193); the fallback matches CPython.
    let source = write_local_workload(
        "minmax-string-guard",
        "s = \"a\"\nt = \"b\"\nprint(min(s, t))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-str-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "min of strings should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn min_without_args_declines() {
    // `min()` with no argument declines through the arity guard (#193); the
    // fallback exits like CPython (TypeError) and only the status is
    // compared, since rune reports errors on stdout.
    let source = write_local_workload("minmax-noargs", "print(min())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-minmax-noargs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "min() with no argument should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_chr_of_literal() {
    // `chr(65)` folds to a one-character string global once the codegen
    // lowers it (#197); the ASCII range 1..=127 matches CPython's UTF-8
    // single-byte encoding.
    let source = write_local_workload("chr-literal", "print(chr(65))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-chr-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("chr() of a literal should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_ord_of_string_variable() {
    // `ord(s)` of a string variable reads the first byte of the recorded
    // global when it is ASCII (#197).
    let source = write_local_workload("ord-variable", "s = \"A\"\nprint(ord(s))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-ord-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("ord() of a string variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_chr_ord_roundtrip() {
    // `chr` produces a recorded string global, so `ord` reads it back
    // natively (#197).
    let source = write_local_workload("chrord-roundtrip", "c = chr(65)\nprint(ord(c))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-chrord-rt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("chr/ord roundtrip should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn chr_of_zero_declines() {
    // `chr(0)` prints a NUL byte that `%s`-based printing cannot reproduce,
    // so it declines (#197); the fallback exits like CPython.
    let source = write_local_workload("chr-zero", "print(chr(0))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-chr-zero-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "chr(0) should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn chr_of_runtime_declines() {
    // `chr(n)` with a runtime register cannot range-check without a deopt
    // path, so it declines (#197); the fallback matches CPython. A variable
    // holding an integer literal keeps its literal form, so it folds.
    let source = write_local_workload("chr-runtime", "n = 65\nn = n + 1\nprint(chr(n))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-chr-runtime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "chr() of a runtime value should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn ord_of_non_ascii_declines() {
    // A non-ASCII first byte is not the codepoint (CPython prints UTF-8), so
    // `ord` declines (#197); the fallback matches CPython.
    let source = write_local_workload("ord-nonascii", "s = \"é\"\nprint(ord(s))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-ord-nonascii-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "ord() of a non-ASCII string should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_power_overflow_raises_overflow_error() {
    // `2 ** 100` exceeds i64; the honest outcome is the OverflowError
    // convention (message on stdout, exit 1), not the silent wrapped zero
    // the unchecked multiply used to print (#203). CPython prints a bignum,
    // which rune cannot represent until #153, so this test asserts the
    // native build plus the error convention instead of CPython parity.
    let source = write_local_workload("pow-overflow", "print(2 ** 100)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-pow-overflow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("2 ** 100 should build natively and fail at run time");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        1,
        "the overflow must exit 1"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("OverflowError: integer overflow"),
        "the overflow must report OverflowError, got: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_pow_of_literals() {
    // `pow(2, 8)` lowers to the same run-time loop as `2 ** 8` once the
    // codegen gains the arm (#204).
    let source = write_local_workload("pow-literals", "print(pow(2, 8))\nprint(pow(2, 0))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-pow-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("pow() of int literals should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_pow_base_variable() {
    // A variable base lowers the same way; the exponent stays a literal
    // (#204), matching the `**` Checker gate.
    let source = write_local_workload("pow-variable", "b = 3\nprint(pow(b, 4))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-pow-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("pow() of a variable base should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn pow_with_runtime_exponent_declines() {
    // A runtime exponent declines like `**` does; the fallback matches
    // CPython (#204).
    let source = write_local_workload("pow-runtime", "n = 2\nn = n + 2\nprint(pow(2, n))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-pow-runtime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "pow() with a runtime exponent should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn pow_with_negative_exponent_declines() {
    // `pow(2, -1)` is 0.5 in CPython, a float the int loop cannot render, so
    // it declines and the fallback matches (#204).
    let source = write_local_workload("pow-negative", "print(pow(2, -1))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-pow-neg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "pow() with a negative exponent should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn pow_with_float_base_declines() {
    // `pow(1.5, 2)` is 2.25 in CPython; the int-only lowering declines and
    // the fallback matches (#204).
    let source = write_local_workload("pow-float", "print(pow(1.5, 2))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-pow-float-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "pow() of a float base should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_string_equality() {
    // `s == "abc"` compares the NUL-terminated contents natively once the
    // comparison arm lowers strings (#199); the result is a bool.
    let source = write_local_workload(
        "streq",
        "s = \"abc\"\nprint(s == \"abc\")\nprint(s == \"abd\")\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-streq-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string equality should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_inequality() {
    // `s != "abc"` lowers the same way (#199).
    let source = write_local_workload(
        "strneq",
        "s = \"abc\"\nprint(s != \"abd\")\nprint(s != \"abc\")\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strneq-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string inequality should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_equality_variables() {
    // Two string variables compare through their globals (#199).
    let source = write_local_workload(
        "strvar",
        "a = \"x\"\nb = \"x\"\nc = \"y\"\nprint(a == b)\nprint(a == c)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strvar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string variable equality should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_equality_fstring() {
    // A string pointer (f-string buffer) compares against a literal global
    // through strcmp (#199).
    let source = write_local_workload(
        "strfs",
        "s = f\"{1}\"\nprint(s == \"1\")\nprint(s == \"2\")\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("f-string equality should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn string_eq_mixed_declines() {
    // `s == 1` is False in CPython; the mixed comparison declines and the
    // fallback renders it (#199).
    let source = write_local_workload("strmixed", "s = \"a\"\nprint(s == 1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strmixed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "mixed string comparison should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_string_ordering() {
    // Ordering comparisons on strings lower through strcmp once the
    // comparison arm covers all six operators (#206); UTF-8 byte order
    // matches code point order, so the ordering is exact.
    let source = write_local_workload(
        "strord",
        "s = \"a\"\nprint(s < \"b\")\nprint(s > \"a\")\nprint(s <= \"a\")\nprint(s >= \"b\")\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strord-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string ordering should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_ordering_variables() {
    // Two string variables order through their globals (#206).
    let source = write_local_workload(
        "strordvar",
        "a = \"apple\"\nb = \"banana\"\nprint(a < b)\nprint(b > a)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strordvar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string variable ordering should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_ordering_fstring() {
    // A string pointer (f-string buffer) orders against a literal global
    // through strcmp (#206).
    let source = write_local_workload("strordfs", "s = f\"{1}\"\nprint(s < \"2\")\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strordfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("f-string ordering should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn string_ordering_mixed_declines() {
    // `"a" < 1` is a CPython TypeError; the mixed ordering declines and the
    // fallback exits like CPython (#206).
    let source = write_local_workload("strordmixed", "s = \"a\"\nprint(s < 1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strordmixed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "mixed string ordering should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_string_membership() {
    // `"ell" in s` searches the container natively once strstr lowers it
    // (#208); the result is a bool.
    let source = write_local_workload(
        "strmem",
        "s = \"hello\"\nprint(\"ell\" in s)\nprint(\"xyz\" in s)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strmem-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string membership should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_not_membership() {
    // `not in` lowers the same way (#208).
    let source = write_local_workload(
        "strmemnotin",
        "s = \"hello\"\nprint(\"ell\" not in s)\nprint(\"xyz\" not in s)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strmemnotin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string not-membership should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_membership_fstring() {
    // An f-string container (a string pointer) searches through strstr
    // (#208).
    let source = write_local_workload("strmemfs", "s = f\"{12}\"\nprint(\"1\" in s)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strmemfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("f-string membership should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_membership_empty_needle() {
    // The empty needle finds the container, like CPython's `"" in s`
    // (#208).
    let source = write_local_workload("strmemempty", "s = \"ab\"\nprint(\"\" in s)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strmemempty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("empty-needle membership should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn membership_int_needle_declines() {
    // `1 in "ab"` is a CPython TypeError; the int needle declines and the
    // fallback exits like CPython (#208).
    let source = write_local_workload("strmemint", "print(1 in \"ab\")\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strmemint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "an int needle in a string should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn membership_string_needle_int_list_declines() {
    // `"a" in [1, 2]` is False in CPython; the string needle in an int list
    // declines and the fallback renders it (#208).
    let source = write_local_workload("strmemlist", "print(\"a\" in [1, 2])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strmemlist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a string needle in an int list should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_string_concat_literals() {
    // Two string literals fold into one global at compile time (#201).
    let source = write_local_workload("strcat-literal", "print(\"foo\" + \"bar\")\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strcat-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string literal concatenation should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_concat_variable() {
    // A string variable plus a literal copies at run time (#201).
    let source = write_local_workload("strcat-variable", "s = \"foo\"\nprint(s + \"bar\")\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strcat-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string variable concatenation should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_concat_variables() {
    // Two string variables concatenate through their globals (#201).
    let source = write_local_workload("strcat-vars", "a = \"x\"\nb = \"y\"\nprint(a + b)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strcat-vars-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string variable concatenation should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_concat_fstring() {
    // A string pointer (f-string buffer) concatenates with a literal
    // through the run-time copy path (#201).
    let source = write_local_workload("strcat-fstring", "s = f\"{1}\"\nprint(s + \"!\")\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strcat-fs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("f-string concatenation should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn string_concat_with_int_declines() {
    // `"a" + 1` is a CPython TypeError; the mixed concatenation declines and
    // the fallback exits like CPython (#201).
    let source = write_local_workload("strcat-int", "s = \"a\"\nprint(s + 1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strcat-int-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "mixed string concatenation should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn floor_div_zero_raises_division_error() {
    // `7 // 0` compiled to a poison value with exit 0; the honest outcome is
    // the ZeroDivisionError convention (message on stdout, exit 1) like every
    // other documented error (#213). CPython raises on stderr, so this test
    // asserts the native build plus the error convention, not CPython parity.
    let source = write_local_workload("div-zero-lit", "print(7 // 0)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divzero-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("7 // 0 should build natively and fail at run time");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        1,
        "the division by zero must exit 1"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("ZeroDivisionError: division by zero"),
        "the division by zero must report ZeroDivisionError, got: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn mod_zero_raises_division_error() {
    // `7 % 0` shares the sites (#213).
    let source = write_local_workload("mod-zero-lit", "print(7 % 0)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-modzero-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("7 % 0 should build natively and fail at run time");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        1,
        "the modulo by zero must exit 1"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("ZeroDivisionError: division by zero"),
        "the modulo by zero must report ZeroDivisionError, got: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn floor_div_zero_variable_raises_division_error() {
    // A runtime zero divisor branches to the same error (#213).
    let source = write_local_workload("div-zero-var", "x = 0\nprint(7 // x)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divzero-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a variable zero divisor should build natively and fail at run time");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        1,
        "the division by zero must exit 1"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("ZeroDivisionError: division by zero"),
        "the division by zero must report ZeroDivisionError, got: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn aug_div_zero_raises_division_error() {
    // `x /= 0` reaches the shared arith division, which declines the zero
    // divisor through the same error (#213).
    let source = write_local_workload("augdiv-zero", "x = 7\nx /= 0\nprint(x)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-augdiv-zero-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("x /= 0 should build natively and fail at run time");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        1,
        "the augmented division by zero must exit 1"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("ZeroDivisionError: division by zero"),
        "the augmented division by zero must report ZeroDivisionError, got: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn floor_div_and_mod_negative_regression() {
    // The zero checks must not change the non-zero floor-division and modulo
    // semantics, negative operands included (#213).
    let source = write_local_workload(
        "divmod-regression",
        "print(7 // 2)\nprint(-7 // 2)\nprint(7 % 2)\nprint(7 % -2)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divreg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("floor division and modulo should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_bool_of_ints() {
    // `bool(0)`/`bool(5)` lower through the existing truthiness tests
    // (#224); the result prints False/True like CPython.
    let source = write_local_workload("bool-ints", "print(bool(0))\nprint(bool(5))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-bool-ints-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("bool() of ints should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_bool_of_list() {
    // An empty list is falsy, a non-empty one is truthy (#224).
    let source = write_local_workload("bool-list", "print(bool([1, 2]))\nprint(bool([]))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-bool-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("bool() of lists should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_bool_of_strings() {
    // String truthiness: non-empty is truthy, empty is falsy (#224).
    let source = write_local_workload(
        "bool-strings",
        "s = \"ab\"\nt = \"\"\nprint(bool(s))\nprint(bool(t))\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-bool-strings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("bool() of strings should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn bool_without_args_declines() {
    // `bool()` with no argument declines through the arity guard (#224); the
    // fallback exits like CPython (TypeError) and only the status is
    // compared, since rune reports errors on stdout.
    let source = write_local_workload("bool-noargs", "print(bool())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-bool-noargs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "bool() with no argument should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_string_index() {
    // `s[0]` yields the character as a fresh one-byte string once the
    // subscript arm lowers strings (#218).
    let source = write_local_workload("stridx", "s = \"abc\"\nprint(s[0])\nprint(s[2])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-stridx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string indexing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_index_negative() {
    // A negative index counts from the end, mirroring the list path (#218).
    let source = write_local_workload("stridxneg", "s = \"abc\"\nprint(s[-1])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-stridxneg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("negative string indexing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_index_fstring() {
    // A string pointer (f-string buffer) indexes through `strlen` (#218).
    let source = write_local_workload("stridxfs", "s = f\"{12}\"\nprint(s[1])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-stridxfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("f-string indexing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_index_runtime_index() {
    // A runtime index bounds-checks against the compile-time length (#218).
    let source = write_local_workload("stridxrt", "s = \"abc\"\ni = 1\nprint(s[i])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-stridxrt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("runtime string indexing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn string_index_out_of_range_raises() {
    // `s[5]` on a 3-character string reports the IndexError convention
    // (message on stdout, exit 1) like the list path, instead of declining
    // (#218). CPython raises on stderr, so this test asserts the native build
    // plus the error convention.
    let source = write_local_workload("stridxoob", "s = \"abc\"\nprint(s[5])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-stridxoob-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("an out-of-range index should build natively and fail at run time");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        1,
        "the out-of-range index must exit 1"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("IndexError: string index out of range"),
        "the out-of-range index must report IndexError, got: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn string_index_non_string_declines() {
    // `x[0]` on an int declines (the subscript needs a container); the
    // fallback exits like CPython (TypeError) (#218).
    let source = write_local_workload("stridxint", "x = 1\nprint(x[0])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-stridxint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "indexing a non-string should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_str_of_int_literal() {
    // `str(42)` renders through the f-string formatting machinery once the
    // codegen lowers it (#226).
    let source = write_local_workload("str-int-lit", "print(str(42))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-str-int-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("str() of an int literal should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_str_of_int_variable() {
    // A variable int renders the same way (#226).
    let source = write_local_workload("str-int-var", "x = 7\nprint(str(x))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-str-int-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("str() of an int variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn str_without_args_declines() {
    // `str()` with no argument declines through the arity guard (#226); the
    // fallback exits like CPython (TypeError) and only the status is
    // compared, since rune reports errors on stdout.
    let source = write_local_workload("str-noargs", "print(str())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-str-noargs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "str() with no argument should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_string_slice_basic() {
    // `s[0:2]` yields the substring once the slice path lowers strings
    // (#222).
    let source = write_local_workload("sslice-basic", "s = \"abc\"\nprint(s[0:2])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-sslice-basic-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("string slicing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_slice_open_bounds() {
    // Open bounds take the Python defaults: 0 and the length (#222).
    let source = write_local_workload(
        "sslice-open",
        "s = \"abc\"\nprint(s[1:])\nprint(s[:2])\nprint(s[:])\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-sslice-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("open-bound string slicing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_slice_negative() {
    // Negative bounds count from the end (#222).
    let source = write_local_workload(
        "sslice-neg",
        "s = \"abcdef\"\nprint(s[-2:])\nprint(s[:-4])\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-sslice-neg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("negative-bound string slicing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_slice_clamped_empty() {
    // Out-of-range bounds clamp and an inverted range yields the empty
    // string: a slice never raises, unlike indexing (#222).
    let source = write_local_workload(
        "sslice-empty",
        "s = \"abc\"\nprint(s[5:10])\nprint(s[2:1])\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-sslice-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("clamped string slicing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_string_slice_fstring() {
    // An f-string container (a string pointer) slices through `strlen`
    // (#222).
    let source = write_local_workload("sslice-fs", "s = f\"abcd\"\nprint(s[1:3])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-sslice-fs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("f-string slicing should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn string_slice_with_step_declines() {
    // A stepped slice keeps declining on this unit (#222); the fallback
    // matches CPython.
    let source = write_local_workload("sslice-step", "s = \"abc\"\nprint(s[::2])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-sslice-step-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a stepped slice should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_string_literal() {
    // `for c in "abc"` iterates the characters once the Checker and the
    // codegen accept string iterables (#220).
    let source = write_local_workload("striter-lit", "for c in \"abc\":\n    print(c)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-striter-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over a string literal should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_string_variable() {
    // A tracked string variable iterates through its global (#220).
    let source = write_local_workload("striter-var", "s = \"hi\"\nfor c in s:\n    print(c)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-striter-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over a string variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_string_empty() {
    // An empty string runs the body zero times (#220).
    let source = write_local_workload(
        "striter-empty",
        "s = \"\"\nfor c in s:\n    print(c)\nprint(1)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-striter-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over an empty string should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_for_over_string_fstring() {
    // An f-string container (a string pointer) iterates through `strlen`
    // (#220).
    let source = write_local_workload(
        "striter-fs",
        "x = \"yo\"\ns = f\"{x}\"\nfor c in s:\n    print(c)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-striter-fs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("for over an f-string should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn for_over_int_declines() {
    // `for c in 5` is a CPython TypeError; the non-iterable declines and the
    // fallback exits like CPython (#220).
    let source = write_local_workload("striter-int", "for c in 5:\n    print(c)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-striter-int-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "for over an int should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_print_none() {
    // `print(None)` renders the None literal natively (slice 1 of #228).
    let source = write_local_workload("none-print", "print(None)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-print-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("print(None) should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn none_arithmetic_declines() {
    // `None + 1` is a CPython TypeError; arithmetic on None declines through
    // the existing panics and the fallback exits like CPython (#228).
    let source = write_local_workload("none-arith", "print(None + 1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-arith-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "arithmetic on None should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_int_list_literal() {
    // `print([1, 2])` folds to its printed form once the codegen lowers
    // literal int lists (#195).
    let source = write_local_workload("listprint-literal", "print([1, 2])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-listprint-lit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("print of an int list literal should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_int_list_variable() {
    // A list held in a variable keeps its folded printed form (#195).
    let source = write_local_workload("listprint-variable", "x = [1, 2, 3]\nprint(x)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-listprint-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("print of an int list variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_empty_list() {
    // An empty list prints as `[]` (#195).
    let source = write_local_workload("listprint-empty", "print([])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-listprint-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("print of an empty list should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_print_of_tuple() {
    // Tuples print with parentheses and the one-element trailing comma
    // (#195); two elements exercise the plain form.
    let source = write_local_workload("listprint-tuple", "print((1, 2))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-listprint-tuple-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("print of a tuple should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn print_of_list_from_literal_variable_compiles() {
    // Integer locals live in runtime stack slots (#172), so the list fold
    // cannot see the literal `a` holds. The printer now walks the slots at
    // run time instead of declining (#195), and the output matches CPython.
    let source = write_local_workload("listprint-litvar", "a = 1\nx = [a]\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn print_of_runtime_list_elements_compiles() {
    // A list built from runtime registers has no compile-time printed form;
    // the run-time printer renders it element by element (#195).
    let source = write_local_workload("listprint-runtime", "a = 1\na = a + 1\nx = [a]\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn print_of_negative_element_compiles() {
    // A negative element lowers to a runtime register, which the run-time
    // printer renders like every other element (#195).
    let source = write_local_workload("listprint-negative", "x = [1, -2]\nprint(x)\n");
    assert_native_compiles(&source);
    assert_parity(&source);
    remove_workload(&source);
}

#[test]
fn native_compiles_tuple_unpacking() {
    // `a, b = [1, 2]` binds the list slots once the codegen lowers the
    // tuple target (#210).
    let source = write_local_workload("tup-unpack", "a, b = [1, 2]\nprint(a)\nprint(b)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-unpack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("tuple unpacking should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_tuple_unpacking_swap() {
    // The swap `a, b = b, a` unpacks a tuple of names bound to int env
    // values (#210).
    let source = write_local_workload("tup-swap", "a, b = 1, 2\na, b = b, a\nprint(a)\nprint(b)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("tuple swap should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_tuple_unpacking_bools() {
    // An all-bool list binds as bools, so the values print True/False
    // (#210).
    let source = write_local_workload("tup-bools", "a, b = [True, False]\nprint(a)\nprint(b)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-bools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("all-bool tuple unpacking should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_tuple_unpacking_negative() {
    // Negative literal elements are ints (#210).
    let source = write_local_workload("tup-neg", "a, b = [-1, 2]\nprint(a)\nprint(b)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-neg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("negative-element tuple unpacking should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn tuple_unpacking_length_mismatch_declines() {
    // `a, b = [1]` is a CPython ValueError; the mismatch declines and the
    // fallback exits like CPython (#210).
    let source = write_local_workload("tup-mismatch", "a, b = [1]\nprint(a)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-mismatch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a length mismatch should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn tuple_unpacking_string_elements_declines() {
    // String elements are not provable ints, so the unpacking declines and
    // the fallback matches CPython (#210).
    let source = write_local_workload("tup-strings", "a, b = [\"x\", \"y\"]\nprint(a)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-strings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "string-element unpacking should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn tuple_unpacking_mixed_declines() {
    // `[True, 2]` mixes a bool literal with an int; the unpacking declines
    // and the fallback matches CPython (#210).
    let source = write_local_workload("tup-mixed", "a, b = [True, 2]\nprint(a)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-mixed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "mixed-element unpacking should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn tuple_unpacking_int_variable_declines() {
    // A variable-held int list carries no element-kind signal: bools=false
    // cannot tell ints from mixed bools or nested pointers, so the
    // unpacking declines and the fallback matches CPython. The element-kind
    // tag stack restores the native path (#211).
    let source = write_local_workload("tup-var", "x = [3, 4]\na, b = x\nprint(a + b)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "variable int unpacking should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn tuple_unpacking_mixed_variable_declines() {
    // `x = [True, 2]` with `a, b = x` used to print the number for the True
    // element (miscompile); the variable source declines and the fallback
    // prints True (#211).
    let source = write_local_workload("tup-var-mix", "x = [True, 2]\na, b = x\nprint(a)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-var-mix-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "mixed variable unpacking should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn tuple_unpacking_nested_variable_declines() {
    // `x = [[1, 2], [3, 4]]` with `a, b = x` used to print the pointer bits
    // of the inner list (miscompile); the variable source declines and the
    // fallback renders the inner list (#211).
    let source = write_local_workload("tup-var-nest", "x = [[1, 2], [3, 4]]\na, b = x\nprint(a)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-var-nest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "nested variable unpacking should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_tuple_unpacking_bools_variable() {
    // A variable-held all-bool list keeps the native unpacking: the bools
    // flag proves every element is a Bool (#211).
    let source = write_local_workload(
        "tup-var-bools",
        "x = [True, False]\na, b = x\nprint(a)\nprint(b)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-tup-var-bools-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("all-bool variable unpacking should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn divmod_unpacking_declines() {
    // Unpacking a divmod call result declines: #247 requires a bools proof or
    // literal-element source, and the divmod result carries neither yet.

    let source = write_local_workload("divmod-unpack", "a, b = divmod(7, 2)\nprint(a)\nprint(b)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divmod-unpack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "unpacking a divmod call result should decline until the element-kind proof lands"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn divmod_negative_dividend_declines() {
    // Unpacking a divmod call result declines: #247 requires a bools proof or
    // literal-element source, and the divmod result carries neither yet.

    let source = write_local_workload(
        "divmod-negdiv",
        "a, b = divmod(-7, 2)\nprint(a)\nprint(b)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divmod-negdiv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "unpacking a divmod call result should decline until the element-kind proof lands"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn divmod_negative_divisor_declines() {
    // Unpacking a divmod call result declines: #247 requires a bools proof or
    // literal-element source, and the divmod result carries neither yet.
    let source = write_local_workload("divmod-negdn", "a, b = divmod(7, -2)\nprint(a)\nprint(b)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divmod-negdn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "unpacking a divmod call result should decline until the element-kind proof lands"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn divmod_variable_dividend_declines() {
    // Unpacking a divmod call result declines: #247 requires a bools proof or
    // literal-element source, and the divmod result carries neither yet.
    let source = write_local_workload(
        "divmod-var",
        "x = 7\na, b = divmod(x, 2)\nprint(a)\nprint(b)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divmod-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "unpacking a divmod call result should decline until the element-kind proof lands"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn divmod_zero_divisor_declines() {
    // `divmod(7, 0)` is a CPython ZeroDivisionError; the zero divisor
    // declines on this unit (the runtime zerodiv block lands with #215) and
    // the fallback exits like CPython (#216).
    let source = write_local_workload("divmod-zero", "a, b = divmod(7, 0)\nprint(a)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divmod-zero-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "divmod by zero should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn divmod_env_literal_divisor_declines() {
    // Integer locals live in runtime stack slots (#172), so the divisor
    // `y = 2` is no longer visible to divmod's compile-time non-zero proof;
    // the call declines (#216) and the fallback matches CPython. A literal
    // divisor written in the call still lowers natively.
    let source = write_local_workload(
        "divmod-envdiv",
        "x = 7\ny = 2\na, b = divmod(x, y)\nprint(a)\nprint(b)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divmod-envdiv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "divmod with a slot divisor should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn divmod_runtime_divisor_declines() {
    // A runtime divisor would need the zerodiv block (PR #215), so it
    // declines on this unit and the fallback matches CPython (#216).
    let source = write_local_workload(
        "divmod-vardiv",
        "x = 7\ny = 1 + 1\na, b = divmod(x, y)\nprint(a)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-divmod-vardiv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "divmod with a runtime divisor should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_nested_subscript_chain() {
    // A nested-list element rebuilds a runtime-length list view, so
    // `x[1][0]` reads the inner slot natively instead of printing the
    // pointer bits (#238, plan 0bis).
    let source = write_local_workload("nested-chain", "x = [[1, 2], [3, 4]]\nprint(x[1][0])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-nested-chain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a nested subscript chain should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn nested_subscript_print_declines() {
    // Printing the list view declines (list printing is not native yet), so
    // the fallback renders the inner list instead of the pointer bits the
    // miscompile used to print (#238).
    let source = write_local_workload("nested-print", "x = [[1, 2]]\nprint(x[0])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-nested-print-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "printing a nested list view should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn mixed_nested_list_declines() {
    // A list mixing ints and nested lists declines at construction: the
    // readers cannot tell a pointer slot from an int slot without a
    // per-element signal (#238 mixed variant).
    let source = write_local_workload("mixed-nested", "x = [1, [2, 3]]\nprint(1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-mixed-nested-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a mixed nested list should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn nested_assignment_declines() {
    // Assigning into a nested-list slot would overwrite the inner pointer;
    // it declines and the fallback replaces the element like CPython (#238).
    let source = write_local_workload("nested-assign", "x = [[1, 2]]\nx[0] = 5\nprint(1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-nested-assign-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "assigning into a nested slot should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_loop_unpacking() {
    // `for a, b in [[1, 2], [3, 4]]` unpacks each nested list through
    // bind_targets once for_loop wires multi-target loops (#240).
    let source = write_local_workload(
        "loopunpack",
        "for a, b in [[1, 2], [3, 4]]:\n    print(a + b)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-loopunpack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("loop unpacking should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_loop_unpacking_variable() {
    // A tracked nested-list variable unpacks the same way (#240).
    let source = write_local_workload(
        "loopunpackvar",
        "x = [[1, 2], [3, 4]]\nfor a, b in x:\n    print(a)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-loopunpackvar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("loop unpacking over a variable should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_loop_nested_single() {
    // A single target over a nested list binds the list view, so
    // `x[0]` reads the inner slot instead of the pointer bits (#240).
    let source = write_local_workload(
        "loopsingles",
        "for x in [[1, 2], [3, 4]]:\n    print(x[0])\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-loopsingles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a single target over a nested list should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn loop_unpacking_int_elements_declines() {
    // `for a, b in [1, 2]` is a CPython TypeError; unpacking int elements
    // declines (an inttoptr of an int would segfault) and the fallback
    // exits like CPython (#240).
    let source = write_local_workload("loopunpackint", "for a, b in [1, 2]:\n    print(a)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-loopunpackint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "unpacking int elements should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn mixed_list_subscript_declines() {
    // A mixed bool/int list loses per-element bool-ness: subscripting it
    // used to print the number for a True element (a miscompile); the list
    // now tags itself mixed and the subscript declines, so the fallback
    // prints True.
    let source = write_local_workload("mixed-sub", "x = [True, 2]\nprint(x[0])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-mixed-sub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "subscripting a mixed list should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_allbool_list_subscript() {
    // An all-bool list keeps its native subscript (the bools flag carries
    // the element type), locking the regression the mixed tag must not
    // break.
    let source = write_local_workload("allbool-sub", "x = [True, False]\nprint(x[0])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-allbool-sub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("an all-bool list subscript should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_nested_iteration() {
    // `for i in x[0]` iterates the rebuilt list view once the Checker's
    // For arm accepts subscript iterables (#244).
    let source = write_local_workload(
        "nested-iter",
        "x = [[1, 2], [3, 4]]\nfor i in x[0]:\n    print(i)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-nested-iter-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("iterating a nested list view should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_nested_iteration_body() {
    // A variable index and a computed body over the list view (#244).
    let source = write_local_workload(
        "nested-iter-body",
        "x = [[1, 2], [3, 4]]\nfor i in x[1]:\n    print(i * 2)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-nested-iter-body-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("iterating a nested list view with a body should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn nested_bool_list_declines() {
    // A list view carries no bools flag: x = [[True, False]] with
    // x[0][0] used to print the number for a True element (miscompile);
    // fn list now declines the bool inner list and the fallback prints
    // True (#244).
    let source = write_local_workload("nested-bool", "x = [[True, False]]\nprint(x[0][0])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-nested-bool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a nested list of booleans should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn nested_tagged_inner_declines() {
    // A triple-nested list stores a tagged inner list; reading two levels
    // used to print pointer bits (miscompile); fn list now declines the
    // tagged inner list and the fallback renders it (#244).
    let source = write_local_workload("nested-tagged", "x = [[[1, 2]]]\nprint(x[0][0])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-nested-tagged-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a triple-nested list should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn for_subscript_int_list_declines() {
    // `for i in x[0]` over an int list is a CPython TypeError; the loop
    // iterable panics in codegen and the fallback exits like CPython
    // (#244).
    let source = write_local_workload("for-sub-int", "x = [1, 2]\nfor i in x[0]:\n    print(i)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-for-sub-int-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "iterating a non-list element should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_none_binding() {
    // `x = None` then `print(x)` rides the generic assignment and the
    // print arm from slice 1 (#230).
    let source = write_local_workload("none-binding", "x = None\nprint(x)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-binding-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a None binding should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_none_alias() {
    // Aliasing a None binding prints None too (#230).
    let source = write_local_workload("none-alias", "x = None\ny = x\nprint(y)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-alias-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a None alias should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_none_condition() {
    // None is falsy, so the condition takes the else branch (#230).
    let source = write_local_workload(
        "none-condition",
        "x = None\nif x:\n    print(1)\nelse:\n    print(2)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-condition-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("a None condition should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn none_binding_arithmetic_declines() {
    // `x + 1` on a None binding declines through the as_int panic (#230);
    // the fallback exits like CPython (TypeError).
    let source = write_local_workload("none-arith-binding", "x = None\nprint(x + 1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-arith-binding-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "arithmetic on a None binding should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn none_return_value_declines() {
    // A value-context call to a function returning None declines: the
    // native function ABI is i64 with no None marker (#156 territory)
    // (#230); the fallback prints None like CPython.
    let source = write_local_workload("none-return", "def f():\n    return None\n\n\nprint(f())\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-return-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a value-context None return should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_none_equality() {
    // `None == None` folds to True and `None != None` to False at emit time
    // (#232).
    let source = write_local_workload("none-eq", "print(None == None)\nprint(None != None)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-eq-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("None equality should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn native_compiles_none_against_values() {
    // None against an int and a string is False for == and True for !=,
    // in both operand orders (#232).
    let source = write_local_workload(
        "none-vs",
        "x = 5\ns = \"a\"\nprint(None == x)\nprint(x == None)\nprint(None == s)\nprint(None != x)\n",
    );
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-vs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("None comparisons should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn none_ordering_declines() {
    // `None < 1` is a CPython TypeError; ordering with None keeps declining
    // and the fallback exits like CPython (#232).
    let source = write_local_workload("none-order", "print(None < 1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-none-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "ordering with None should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn native_compiles_str_of_bool() {
    // `str(True)` renders through bool_text into the format buffer (#234).
    let source = write_local_workload("str-bool-native", "print(str(True))\nprint(str(False))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-str-bool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4")
        .expect("str() of bools should compile natively");
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(output.stdout, cpython.stdout, "native stdout differs");
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

#[test]
fn str_of_float_declines() {
    // The float form needs the shortest round-trip repr (#175 family);
    // `%g` would misprint long reprs, so it declines and the fallback
    // matches CPython (#234).
    let source = write_local_workload("str-float-decline", "print(str(1.5))\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-str-float-decline-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "str() of a float should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn float_div_zero_raises_division_error() {
    // `7 / 0` yielded an infinity with exit 0; CPython raises
    // ZeroDivisionError for float division by zero too, so the native path
    // branches to the shared zerodiv block (#214). Float printing is not
    // compiled natively yet (#150 stage 2), so the source declines and the
    // fallback renders the error; the native check becomes live once float
    // printing compiles.
    let source = write_local_workload("fdivzero", "print(7 / 0)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-fdivzero-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "print of a float should decline until float printing compiles"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn float_div_zero_variable_raises_division_error() {
    // A runtime float zero divisor branches to the same error (#214); the
    // float print declines until #150 stage 2 lands, so the fallback
    // renders the error and matches CPython.
    let source = write_local_workload("fdivzero-var", "x = 0.0\nprint(1.5 / x)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-fdivzero-var-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "print of a float should decline until float printing compiles"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn float_division_regression() {
    // The zero check must not change the non-zero float division semantics
    // (#214). Float printing declines until #150 stage 2, so the fallback
    // renders the values and matches CPython.
    let source = write_local_workload("fdiv-reg", "print(7 / 2)\nprint(-7 / 2)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-fdiv-reg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "print of a float should decline until float printing compiles"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn string_list_construction_declines() {
    // A string list has no safe i64 element form, so it declines at
    // construction instead of storing a pointer as an int (#211); the
    // fallback matches CPython.
    let source = write_local_workload("list-str", "x = [\"a\", \"b\"]\nprint(1)\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-list-str-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "a string list should decline at construction, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

#[test]
fn string_list_subscript_declines() {
    // `x = ["a"]` with `print(x[0])` used to print the pointer bits as a
    // number (a live miscompile); it declines now and the fallback prints
    // the character (#211).
    let source = write_local_workload("list-str-sub", "x = [\"a\"]\nprint(x[0])\n");
    let content = std::fs::read_to_string(&source).expect("read source");
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-list-str-sub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(&content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "subscripting a string list should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(rune.stdout, cpython.stdout, "fallback stdout differs");
    assert_eq!(rune.status, cpython.status, "fallback status differs");
    remove_workload(&source);
}

fn native_string_arg_case(name: &str, content: &str) {
    // Builds `content` through cache::build, runs the produced binary and
    // matches CPython. Used by the string-literal-argument tests (#249).
    let source = write_local_workload(name, content);
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strarg-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(content, &cache_dir, true, "3.14.4")
        .unwrap_or_else(|error| panic!("{name} should compile natively: {error}"));
    let output = std::process::Command::new(&build.binary)
        .output()
        .expect("run native binary");
    let cpython = run_cpython(&source);
    assert_eq!(
        output.stdout, cpython.stdout,
        "native stdout differs for {name}"
    );
    assert_eq!(
        output.status.code().unwrap_or(-1),
        cpython.status,
        "native exit status differs for {name}"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    remove_workload(&source);
}

fn string_arg_case_declines(name: &str, content: &str) {
    // Asserts `content` declines native compilation and the fallback
    // matches CPython. Used by the string-literal-argument guards (#249).
    let source = write_local_workload(name, content);
    let cache_dir = repo_root()
        .join("tmp")
        .join(format!("rune-strarg-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    std::fs::create_dir_all(&cache_dir).expect("create cache dir");
    let build = rune::cache::build(content, &cache_dir, true, "3.14.4");
    assert!(
        build.is_err(),
        "{name} should decline, not compile natively"
    );
    let _ = std::fs::remove_dir_all(&cache_dir);
    let rune = run_rune_native(&source);
    let cpython = run_cpython(&source);
    assert_eq!(
        rune.stdout, cpython.stdout,
        "fallback stdout differs for {name}"
    );
    assert_eq!(
        rune.status, cpython.status,
        "fallback status differs for {name}"
    );
    remove_workload(&source);
}

#[test]
fn native_compiles_print_string_literal() {
    // `print("hello")` now compiles natively: the Checker no longer
    // declines a string-literal argument to a builtin, and codegen already
    // lowered it (#249).
    native_string_arg_case("print-str", "print(\"hello\")\n");
}

#[test]
fn native_compiles_print_string_and_int() {
    // Mixed arguments with a string literal print natively (#249).
    native_string_arg_case("print-str-int", "print(\"x\", 1)\n");
}

#[test]
fn native_compiles_print_fstring() {
    // An f-string argument to print lowers natively (#249).
    native_string_arg_case("print-fstring", "y = 1\nprint(f\"v={y}\")\n");
}

#[test]
fn native_compiles_print_string_var_still() {
    // A string variable argument keeps working (regression lock) (#249).
    native_string_arg_case("print-str-var", "x = \"a\"\nprint(x)\n");
}

#[test]
fn user_function_string_arg_declines() {
    // A string argument to a user function's non-str parameter still
    // declines; the fix only touched the builtin branch (#249).
    string_arg_case_declines("user-fn-str", "def f(x):\n    return x\nf(\"a\")\n");
}

#[test]
fn sum_string_arg_declines_via_codegen() {
    // `sum("abc")` is accepted by the Checker (builtin + string) but
    // codegen declines a non-int-list, so the whole build declines and the
    // fallback matches CPython's TypeError. This locks the codegen
    // backstop: no miscompile (#249).
    string_arg_case_declines("sum-str", "print(sum(\"abc\"))\n");
}

#[test]
fn print_keyword_args_decline() {
    // Codegen's print implements positional arguments only; `sep=`/`end=`
    // decline so the fallback renders them like CPython instead of printing
    // the keyword value as a positional one (the miscompile the broad
    // string-argument fix first exposed) (#249).
    string_arg_case_declines(
        "print-kw",
        "print(1, 2, 3, sep=\"-\")\nprint(\"a\", end=\"\")\nprint(\"b\")\n",
    );
}

#[test]
fn print_named_int_arg_declines() {
    // `print(x=1)` is a CPython TypeError; it used to build NATIVE and
    // print 1 (a latent miscompile on develop). Named arguments to
    // builtins now decline and the fallback exits like CPython (#249).
    string_arg_case_declines("print-named-int", "print(x=1)\n");
}
