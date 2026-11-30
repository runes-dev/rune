use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::thread;
use std::time::{Duration, Instant};

const RUNE_HTTP_PY: &str = r#"class Request:
    def __init__(self, method, path, headers, body, query=""):
        self.method = method
        self.path = path
        self.headers = headers
        self.body = body
        self.query = query


class Response:
    def __init__(self, body="", status=200, headers=None):
        self.body = body if isinstance(body, str) else str(body)
        self.status = int(status)
        self.headers = dict(headers or {})


class Router:
    def __init__(self):
        self.routes = []

    def route(self, method, path):
        def decorator(function):
            self.routes.append((method.upper(), path, function))
            return function
        return decorator

    def get(self, path):
        return self.route("GET", path)

    def post(self, path):
        return self.route("POST", path)
"#;

const BOOTSTRAP_PY: &str = r#"import importlib.util
import json
import os
import sys

def load_module(path):
    spec = importlib.util.spec_from_file_location("rune_app", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module

def collect_routes(module):
    routes = []
    if hasattr(module, "router") and hasattr(module.router, "routes"):
        routes.extend(module.router.routes)
    if hasattr(module, "routes"):
        routes.extend(module.routes)
    return routes

def main():
    payload = json.loads(sys.stdin.read())
    module = load_module(os.environ["RUNE_APP"])
    request = __import__("rune.http", fromlist=["Request"]).Request(
        payload["method"],
        payload["path"],
        payload.get("headers", {}),
        payload.get("body", ""),
        payload.get("query", ""),
    )
    for method, path, handler in collect_routes(module):
        if method.upper() == payload["method"].upper() and path == payload["path"]:
            response = handler(request)
            body = response.body if isinstance(response.body, str) else str(response.body)
            headers = dict(getattr(response, "headers", {}) or {})
            status = int(getattr(response, "status", 200))
            print(json.dumps({"status": status, "headers": headers, "body": body}))
            return
    print(json.dumps({"status": 404, "headers": {}, "body": "not found"}))

main()
"#;

pub fn run(path: &Path, host: &str, port: u16, fallback: bool) -> Result<(), String> {
    let _ = fallback;
    let root = std::env::current_dir().map_err(|error| error.to_string())?;
    let app = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    if !app.is_file() {
        return Err(format!("rune serve: {} not found", app.display()));
    }
    let stdlib = write_stdlib()?;
    let listener = bind_with_retry(host, port)?;
    serve_listener(listener, app, root, stdlib)
}

fn bind_with_retry(host: &str, port: u16) -> Result<TcpListener, String> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match TcpListener::bind((host, port)) {
            Ok(listener) => return Ok(listener),
            Err(error) if Instant::now() < deadline => {
                let text = error.to_string();
                if text.to_ascii_lowercase().contains("address already in use") {
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
                return Err(text);
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn write_stdlib() -> Result<PathBuf, String> {
    let directory = std::env::temp_dir().join(format!("rune-serve-stdlib-{}", std::process::id()));
    let package = directory.join("rune");
    std::fs::create_dir_all(&package).map_err(|error| error.to_string())?;
    std::fs::write(package.join("__init__.py"), "").map_err(|error| error.to_string())?;
    std::fs::write(package.join("http.py"), RUNE_HTTP_PY).map_err(|error| error.to_string())?;
    Ok(directory)
}

fn serve_listener(
    listener: TcpListener,
    app: PathBuf,
    root: PathBuf,
    stdlib: PathBuf,
) -> Result<(), String> {
    for stream in listener.incoming() {
        let stream = stream.map_err(|error| error.to_string())?;
        let app = app.clone();
        let root = root.clone();
        let stdlib = stdlib.clone();
        thread::spawn(move || {
            let _ = handle_connection(stream, &app, &root, &stdlib);
        });
    }
    Ok(())
}

fn handle_connection(
    mut stream: TcpStream,
    app: &Path,
    root: &Path,
    stdlib: &Path,
) -> Result<(), String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let request = read_request(&mut stream)?;
    let response = respond(&request, app, root, stdlib);
    stream
        .write_all(&response)
        .map_err(|error| error.to_string())?;
    stream.flush().map_err(|error| error.to_string())
}

struct HttpRequest {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: String,
}

fn read_request(stream: &mut TcpStream) -> Result<HttpRequest, String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    let header_end;
    loop {
        let read = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(size) => size,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => break,
            Err(error) => return Err(error.to_string()),
        };
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(index) = find_header_end(&buffer) {
            header_end = index;
            let content_length = content_length(&buffer[..header_end]);
            let total = header_end + 4 + content_length;
            while buffer.len() < total {
                let read = match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(size) => size,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) if error.kind() == std::io::ErrorKind::TimedOut => break,
                    Err(error) => return Err(error.to_string()),
                };
                buffer.extend_from_slice(&chunk[..read]);
            }
            return parse_request(&buffer, header_end);
        }
        if buffer.len() > 1024 * 1024 {
            return Err("request too large".to_string());
        }
    }
    header_end = find_header_end(&buffer).ok_or("incomplete request")?;
    parse_request(&buffer, header_end)
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

fn content_length(header_bytes: &[u8]) -> usize {
    let text = String::from_utf8_lossy(header_bytes);
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            return value.trim().parse().unwrap_or(0);
        }
    }
    0
}

fn parse_request(buffer: &[u8], header_end: usize) -> Result<HttpRequest, String> {
    let header_text = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = header_text.lines();
    let request_line = lines.next().ok_or("missing request line")?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or("missing method")?.to_string();
    let target = parts.next().ok_or("missing path")?.to_string();
    let (path, query) = split_target(&target);
    let mut headers = Vec::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    let length = content_length(&buffer[..header_end]);
    let body_start = header_end + 4;
    let body_end = (body_start + length).min(buffer.len());
    let body = String::from_utf8_lossy(&buffer[body_start..body_end]).into_owned();
    Ok(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn split_target(target: &str) -> (String, String) {
    if let Some((path, query)) = target.split_once('?') {
        (path.to_string(), query.to_string())
    } else {
        (target.to_string(), String::new())
    }
}

fn respond(request: &HttpRequest, app: &Path, root: &Path, stdlib: &Path) -> Vec<u8> {
    if request.method == "GET" {
        if let Some(response) = static_response(&request.path, root) {
            return response;
        }
    }
    match python_response(request, app, stdlib) {
        Ok(response) => response,
        Err(error) => text_response(500, &error),
    }
}

fn static_response(path: &str, root: &Path) -> Option<Vec<u8>> {
    let relative = path.trim_start_matches('/');
    if relative.is_empty() || relative.contains("..") {
        return None;
    }
    let file = root.join("public").join(relative);
    if !file.is_file() {
        return None;
    }
    let body = std::fs::read(&file).ok()?;
    let content_type = content_type_for(&file);
    Some(raw_response(200, "OK", content_type, &body))
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|value| value.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "application/javascript; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn python_response(request: &HttpRequest, app: &Path, stdlib: &Path) -> Result<Vec<u8>, String> {
    let payload = serde_less_json(request);
    let interpreter = crate::test_command::interpreter(std::env::var("RUNE_PYTHON").ok());
    let mut command = ProcessCommand::new(interpreter);
    command
        .arg("-c")
        .arg(BOOTSTRAP_PY)
        .env("RUNE_APP", app)
        .env("PYTHONPATH", python_path(stdlib))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(payload.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "handler failed".to_string()
        } else {
            stderr
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let response = parse_json_response(&stdout)?;
    let body = response.body.as_bytes().to_vec();
    Ok(raw_response(
        response.status,
        reason(response.status),
        "text/plain; charset=utf-8",
        &body,
    ))
}

struct JsonResponse {
    status: u16,
    body: String,
}

fn parse_json_response(text: &str) -> Result<JsonResponse, String> {
    let value: serde_json_like::Value = serde_json_like::parse(text)?;
    let status = value.get("status").and_then(|v| v.as_u64()).unwrap_or(200) as u16;
    let body = value
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok(JsonResponse { status, body })
}

mod serde_json_like {
    pub enum Value {
        Null,
        Bool,
        Number(u64),
        String(String),
        Object(Vec<(String, Value)>),
    }

    impl Value {
        pub fn get(&self, key: &str) -> Option<&Value> {
            match self {
                Value::Object(entries) => entries
                    .iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value),
                _ => None,
            }
        }
        pub fn as_u64(&self) -> Option<u64> {
            match self {
                Value::Number(value) => Some(*value),
                _ => None,
            }
        }
        pub fn as_str(&self) -> Option<&str> {
            match self {
                Value::String(value) => Some(value),
                _ => None,
            }
        }
    }

    pub fn parse(text: &str) -> Result<Value, String> {
        let mut parser = Parser::new(text.as_bytes());
        let value = parser.value()?;
        parser.skip_ws();
        if parser.pos < parser.bytes.len() {
            return Err("invalid json".to_string());
        }
        Ok(value)
    }

    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> Parser<'a> {
        fn new(bytes: &'a [u8]) -> Self {
            Self { bytes, pos: 0 }
        }
        fn skip_ws(&mut self) {
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
        }
        fn value(&mut self) -> Result<Value, String> {
            self.skip_ws();
            match self.bytes.get(self.pos).copied().ok_or("unexpected end")? {
                b'"' => self.string().map(Value::String),
                b'{' => self.object(),
                b't' => self.literal(b"true", Value::Bool),
                b'f' => self.literal(b"false", Value::Bool),
                b'n' => self.literal(b"null", Value::Null),
                b'-' | b'0'..=b'9' => self.number(),
                _ => Err("invalid json".to_string()),
            }
        }
        fn literal(&mut self, expected: &[u8], value: Value) -> Result<Value, String> {
            if self.bytes.get(self.pos..self.pos + expected.len()) == Some(expected) {
                self.pos += expected.len();
                Ok(value)
            } else {
                Err("invalid json".to_string())
            }
        }
        fn number(&mut self) -> Result<Value, String> {
            let start = self.pos;
            if self.bytes.get(self.pos) == Some(&b'-') {
                self.pos += 1;
            }
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            let text =
                std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| "invalid json")?;
            let value = text.parse::<i64>().map_err(|_| "invalid json")?;
            if value < 0 {
                return Err("invalid json".to_string());
            }
            Ok(Value::Number(value as u64))
        }
        fn string(&mut self) -> Result<String, String> {
            if self.bytes.get(self.pos) != Some(&b'"') {
                return Err("invalid json".to_string());
            }
            self.pos += 1;
            let mut out = String::new();
            while self.pos < self.bytes.len() {
                let byte = self.bytes[self.pos];
                self.pos += 1;
                match byte {
                    b'"' => return Ok(out),
                    b'\\' => {
                        let escaped = *self.bytes.get(self.pos).ok_or("invalid json")?;
                        self.pos += 1;
                        match escaped {
                            b'"' => out.push('"'),
                            b'\\' => out.push('\\'),
                            b'/' => out.push('/'),
                            b'b' => out.push('\u{0008}'),
                            b'f' => out.push('\u{000C}'),
                            b'n' => out.push('\n'),
                            b'r' => out.push('\r'),
                            b't' => out.push('\t'),
                            b'u' => {
                                let code = self.unicode_escape()?;
                                if let Some(ch) = char::from_u32(code) {
                                    out.push(ch);
                                }
                            }
                            _ => return Err("invalid json".to_string()),
                        }
                    }
                    _ => out.push(byte as char),
                }
            }
            Err("invalid json".to_string())
        }
        fn unicode_escape(&mut self) -> Result<u32, String> {
            let end = self.pos + 4;
            let slice = self.bytes.get(self.pos..end).ok_or("invalid json")?;
            self.pos = end;
            let text = std::str::from_utf8(slice).map_err(|_| "invalid json")?;
            u32::from_str_radix(text, 16).map_err(|_| "invalid json".to_string())
        }
        fn object(&mut self) -> Result<Value, String> {
            self.pos += 1;
            self.skip_ws();
            let mut entries = Vec::new();
            if self.bytes.get(self.pos) == Some(&b'}') {
                self.pos += 1;
                return Ok(Value::Object(entries));
            }
            loop {
                self.skip_ws();
                let key = self.string()?;
                self.skip_ws();
                if self.bytes.get(self.pos) != Some(&b':') {
                    return Err("invalid json".to_string());
                }
                self.pos += 1;
                let value = self.value()?;
                entries.push((key, value));
                self.skip_ws();
                match self.bytes.get(self.pos).copied().ok_or("invalid json")? {
                    b',' => {
                        self.pos += 1;
                    }
                    b'}' => {
                        self.pos += 1;
                        return Ok(Value::Object(entries));
                    }
                    _ => return Err("invalid json".to_string()),
                }
            }
        }
    }
}

fn serde_less_json(request: &HttpRequest) -> String {
    let headers = request
        .headers
        .iter()
        .map(|(name, value)| format!("{}:{}", json_string(name), json_string(value)))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"method\":{},\"path\":{},\"query\":{},\"headers\":{{{}}},\"body\":{}}}",
        json_string(&request.method),
        json_string(&request.path),
        json_string(&request.query),
        headers,
        json_string(&request.body)
    )
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn python_path(stdlib: &Path) -> String {
    let current = std::env::var("PYTHONPATH").unwrap_or_default();
    let stdlib = stdlib.to_string_lossy().into_owned();
    if current.is_empty() {
        stdlib
    } else {
        let separator = if cfg!(windows) { ";" } else { ":" };
        format!("{stdlib}{separator}{current}")
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

fn raw_response(status: u16, reason: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut response = header.into_bytes();
    response.extend_from_slice(body);
    response
}

fn text_response(status: u16, body: &str) -> Vec<u8> {
    raw_response(
        status,
        reason(status),
        "text/plain; charset=utf-8",
        body.as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_json_string_escapes_control_characters() {
        assert_eq!(json_string("a\n\"b\""), "\"a\\n\\\"b\\\"\"");
    }

    #[test]
    fn test_split_target_separates_query() {
        assert_eq!(
            split_target("/a?b=1"),
            ("/a".to_string(), "b=1".to_string())
        );
    }

    #[test]
    fn test_split_target_defaults_query() {
        assert_eq!(split_target("/a"), ("/a".to_string(), String::new()));
    }
}
