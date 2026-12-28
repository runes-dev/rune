use super::*;

pub struct FileState {
    path: String,
    mode: String,
    data: String,
    position: usize,
    written: String,
    closed: bool,
}

pub(super) fn open_file(path: &str, mode: &str) -> Result<FileState, String> {
    let data = match mode.chars().next() {
        None | Some('r') => {
            std::fs::read_to_string(path).map_err(|error| format!("FileNotFoundError: {error}"))?
        }
        Some('w') => {
            std::fs::write(path, "").map_err(|error| format!("OSError: {error}"))?;
            String::new()
        }
        Some('a') => std::fs::read_to_string(path).unwrap_or_default(),
        Some(kind) => return Err(format!("ValueError: invalid mode '{kind}'")),
    };
    Ok(FileState {
        path: path.to_string(),
        mode: mode.to_string(),
        data,
        position: 0,
        written: String::new(),
        closed: false,
    })
}

pub(super) fn flush_file(state: &mut FileState) -> Result<(), String> {
    if state.written.is_empty() {
        return Ok(());
    }
    let written = std::mem::take(&mut state.written);
    if state.mode.starts_with('a') {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&state.path)
            .map_err(|error| format!("OSError: {error}"))?;
        file.write_all(written.as_bytes())
            .map_err(|error| format!("OSError: {error}"))?;
    } else {
        std::fs::write(&state.path, &written).map_err(|error| format!("OSError: {error}"))?;
    }
    Ok(())
}

pub(super) fn file_method(state: &mut FileState, name: &str, args: &[Value]) -> Result<Value, String> {
    if state.closed && name != "close" {
        return Err("ValueError: I/O operation on closed file".to_string());
    }
    match name {
        "read" => {
            let text = state.data.get(state.position..).unwrap_or_default();
            state.position = state.data.len();
            Ok(Value::Str(text.to_string()))
        }
        "readline" => {
            let rest = state.data.get(state.position..).unwrap_or_default();
            let line = match rest.find('\n') {
                Some(index) => &rest[..=index],
                None => rest,
            };
            state.position += line.len();
            Ok(Value::Str(line.to_string()))
        }
        "readlines" => {
            let rest = state.data.get(state.position..).unwrap_or_default();
            let lines: Vec<Value> = rest
                .lines()
                .map(|line| Value::Str(format!("{line}\n")))
                .collect();
            state.position = state.data.len();
            Ok(Value::List(lines))
        }
        "write" => {
            let text = one_argument(args, "write")?;
            if state.mode.starts_with('r') {
                return Err("UnsupportedOperation: not writable".to_string());
            }
            let text = text.as_str()?;
            state.written.push_str(text);
            Ok(Value::Int(text.chars().count() as i64))
        }
        "flush" => {
            flush_file(state)?;
            Ok(Value::None)
        }
        "close" => {
            flush_file(state)?;
            state.closed = true;
            Ok(Value::None)
        }
        _ => Err(format!("'TextIOWrapper' object has no attribute '{name}'")),
    }
}

/// Leaves a `with` item: a file flushes and closes.
pub(super) fn close_value(value: Value) -> Result<(), String> {
    match value {
        Value::File(mut state) => {
            flush_file(&mut state)?;
            state.closed = true;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The modules rune provides natively, without a file.
