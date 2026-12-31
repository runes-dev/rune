use std::io::{Read, Write};
use std::net::TcpListener;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

static PORT_LOCK: Mutex<()> = Mutex::new(());

fn port_lock() -> MutexGuard<'static, ()> {
    PORT_LOCK.lock().unwrap_or_else(|error| error.into_inner())
}

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-serve-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(directory.join("public")).unwrap();
    directory
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn write_app(directory: &Path, body: &str) {
    std::fs::write(directory.join("main.py"), body).unwrap();
}

fn spawn_serve(directory: &Path, port: u16, extra: &[&str]) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rune"));
    command
        .arg("serve")
        .arg("main.py")
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .args(extra)
        .current_dir(directory)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command.spawn().unwrap()
}

fn wait_for_port(port: u16, child: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        if let Some(status) = child.try_wait().unwrap() {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                let _ = pipe.read_to_string(&mut stderr);
            }
            panic!("server exited early: {status:?}\n{stderr}");
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("server did not start on port {port}");
}

fn http_request(port: u16, request: &str) -> String {
    try_http_request(port, request).unwrap()
}

/// Like `http_request` but returns the error instead of panicking, for the
/// callers where a refused connection means "the server is not ready yet".
fn try_http_request(port: u16, request: &str) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(request.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    Ok(response)
}

fn body(response: &str) -> &str {
    response.split("\r\n\r\n").nth(1).unwrap_or("")
}

fn status_line(response: &str) -> &str {
    response.lines().next().unwrap_or("")
}

/// Kills the server when the test ends or panics. `Child::drop` only
/// detaches the process, so a failed step would otherwise leave an
/// orphaned server running.
struct ServeGuard {
    child: Child,
}

impl ServeGuard {
    fn new(child: Child) -> Self {
        Self { child }
    }

    fn child(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for ServeGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn app_source() -> &'static str {
    r#"from rune.http import Response

def hello(request):
    return Response("hello")

def echo(request):
    return Response(request.body)

routes = [
    ("GET", "/hello", hello),
    ("POST", "/echo", echo),
]
"#
}

#[test]
fn test_serve_handles_a_get_route() {
    let _guard = port_lock();
    let directory = project("get");
    write_app(&directory, app_source());
    let port = free_port();
    let mut guard = ServeGuard::new(spawn_serve(&directory, port, &[]));
    wait_for_port(port, guard.child());
    let response = http_request(port, "GET /hello HTTP/1.1\r\nHost: localhost\r\n\r\n");
    drop(guard);
    assert!(status_line(&response).contains("200"));
    assert_eq!(body(&response), "hello");
}

#[test]
fn test_serve_handles_a_post_route() {
    let _guard = port_lock();
    let directory = project("post");
    write_app(&directory, app_source());
    let port = free_port();
    let mut guard = ServeGuard::new(spawn_serve(&directory, port, &[]));
    wait_for_port(port, guard.child());
    let request = "POST /echo HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\nworld";
    let response = http_request(port, request);
    drop(guard);
    assert!(status_line(&response).contains("200"));
    assert_eq!(body(&response), "world");
}

#[test]
fn test_serve_serves_a_static_file() {
    let _guard = port_lock();
    let directory = project("static");
    write_app(&directory, app_source());
    std::fs::write(directory.join("public/hello.txt"), "from-public").unwrap();
    let port = free_port();
    let mut guard = ServeGuard::new(spawn_serve(&directory, port, &[]));
    wait_for_port(port, guard.child());
    let response = http_request(port, "GET /hello.txt HTTP/1.1\r\nHost: localhost\r\n\r\n");
    drop(guard);
    assert!(status_line(&response).contains("200"));
    assert_eq!(body(&response), "from-public");
}

#[test]
fn test_serve_restarts_on_watch() {
    let _guard = port_lock();
    let directory = project("watch");
    write_app(
        &directory,
        r#"from rune.http import Response

def hello(request):
    return Response("before")

routes = [("GET", "/hello", hello)]
"#,
    );
    let port = free_port();
    let mut guard = ServeGuard::new(spawn_serve(&directory, port, &["--watch"]));
    wait_for_port(port, guard.child());
    let before = http_request(port, "GET /hello HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert_eq!(body(&before), "before");
    write_app(
        &directory,
        r#"from rune.http import Response

def hello(request):
    return Response("after")

routes = [("GET", "/hello", hello)]
"#,
    );
    // The watcher kills the old server and spawns a new one on every
    // change, so the port is briefly closed mid-restart and a refused
    // connection here means "not ready yet", not a failure; slow CI
    // runners can also need more than five seconds to restart.
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut after = String::new();
    while Instant::now() < deadline {
        if let Ok(response) =
            try_http_request(port, "GET /hello HTTP/1.1\r\nHost: localhost\r\n\r\n")
        {
            if body(&response) == "after" {
                after = response;
                break;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    drop(guard);
    assert_eq!(body(&after), "after");
}

#[test]
fn test_serve_reports_a_port_conflict() {
    let _guard = port_lock();
    let directory = project("port");
    write_app(&directory, app_source());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let output: Output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("serve")
        .arg("main.py")
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .current_dir(&directory)
        .output()
        .unwrap();
    drop(listener);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lower = stderr.to_ascii_lowercase();
    assert!(lower.contains("address") || lower.contains("port") || lower.contains("bind"));
}

#[test]
fn test_serve_matches_native_and_fallback_responses() {
    let _guard = port_lock();
    let directory = project("parity");
    write_app(&directory, app_source());
    let native_port = free_port();
    let mut native_guard = ServeGuard::new(spawn_serve(&directory, native_port, &[]));
    wait_for_port(native_port, native_guard.child());
    let native_response = http_request(
        native_port,
        "GET /hello HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );
    drop(native_guard);

    let fallback_port = free_port();
    let mut fallback_guard =
        ServeGuard::new(spawn_serve(&directory, fallback_port, &["--fallback"]));
    wait_for_port(fallback_port, fallback_guard.child());
    let fallback_response = http_request(
        fallback_port,
        "GET /hello HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );
    drop(fallback_guard);

    assert_eq!(
        status_line(&native_response),
        status_line(&fallback_response)
    );
    assert_eq!(body(&native_response), body(&fallback_response));
}
