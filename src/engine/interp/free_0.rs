use super::*;

/// Binds call arguments to parameters, following Python's rules.
pub fn bind_arguments(
    name: &str,
    parameters: &[String],
    keyword_only: &[String],
    defaults: &[Option<Value>],
    vararg: Option<&str>,
    kwarg: Option<&str>,
    positional: Vec<Value>,
    keywords: Vec<(String, Value)>,
) -> Result<HashMap<String, Value>, String> {
    let mut scope = HashMap::new();
    let mut positional = positional.into_iter();
    for parameter in parameters
        .iter()
        .filter(|parameter| !keyword_only.contains(parameter))
    {
        match positional.next() {
            Some(value) => {
                scope.insert(parameter.clone(), value);
            }
            None => break,
        }
    }
    let mut extra_keywords = Vec::new();
    for (keyword, value) in keywords {
        if !parameters.contains(&keyword) {
            if kwarg.is_none() {
                return Err(format!(
                    "{name} got an unexpected keyword argument '{keyword}'"
                ));
            }
            extra_keywords.push((Value::Str(keyword), value));
            continue;
        }
        if scope.insert(keyword.clone(), value).is_some() {
            return Err(format!(
                "{name} got multiple values for argument '{keyword}'"
            ));
        }
    }
    for (index, parameter) in parameters.iter().enumerate() {
        if scope.contains_key(parameter) {
            continue;
        }
        match defaults.get(index).cloned().flatten() {
            Some(default) => {
                scope.insert(parameter.clone(), default);
            }
            None => return Err(format!("{name} missing required argument '{parameter}'")),
        }
    }
    let rest: Vec<Value> = positional.collect();
    match vararg {
        Some(vararg) => {
            scope.insert(vararg.to_string(), Value::Tuple(rest));
        }
        None if !rest.is_empty() => {
            return Err(format!(
                "{name} takes {} positional arguments but {} were given",
                parameters.len(),
                parameters.len() + rest.len()
            ))
        }
        None => {}
    }
    if let Some(kwarg) = kwarg {
        scope.insert(kwarg.to_string(), Value::Dict(extra_keywords));
    }
    Ok(scope)
}

/// `"template" % arguments`, the printf style string formatting.
pub fn percent_format(template: &str, arguments: &Value) -> Result<String, String> {
    let positional = match arguments {
        Value::Tuple(items) => items.clone(),
        other => vec![other.clone()],
    };
    let mut next = 0;
    let mut output = String::new();
    let mut characters = template.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '%' {
            output.push(character);
            continue;
        }
        let Some(first) = characters.next() else {
            return Err("ValueError: incomplete format".to_string());
        };
        if first == '%' {
            output.push('%');
            continue;
        }
        let mut flags = String::new();
        let mut mapping_key = None;
        if first == '(' {
            let mut key = String::new();
            loop {
                let Some(character) = characters.next() else {
                    return Err("ValueError: incomplete format key".to_string());
                };
                if character == ')' {
                    break;
                }
                key.push(character);
            }
            mapping_key = Some(key);
        } else if first.is_ascii_digit() || matches!(first, '.' | '-' | '+' | '#' | ' ') {
            flags.push(first);
        } else {
            // `first` is already the conversion type, as in `%s`.
            let value = positional
                .get(next)
                .cloned()
                .ok_or_else(|| "TypeError: not enough arguments for format string".to_string())?;
            next += 1;
            output.push_str(&percent_one("", first, &value)?);
            continue;
        }
        let value = match mapping_key {
            Some(key) => {
                let Value::Dict(entries) = arguments else {
                    return Err("TypeError: format requires a mapping".to_string());
                };
                dict_get(entries, &Value::Str(key.clone()))
                    .ok_or_else(|| format!("KeyError: {}", python_string_repr(&key)))?
            }
            None => {
                let value = positional.get(next).cloned().ok_or_else(|| {
                    "TypeError: not enough arguments for format string".to_string()
                })?;
                next += 1;
                value
            }
        };
        while characters.peek().is_some_and(|c| {
            c.is_ascii_digit()
                || matches!(c, '.' | '-' | '+' | '#')
                || (*c == ' ' && flags.is_empty())
        }) {
            flags.push(characters.next().expect("peeked"));
        }
        let Some(kind) = characters.next() else {
            return Err("ValueError: incomplete format".to_string());
        };
        output.push_str(&percent_one(&flags, kind, &value)?);
    }
    // Only a tuple supplies several arguments, so only it can have
    // leftovers; a mapping is consumed by name.
    if matches!(arguments, Value::Tuple(_)) && next < positional.len() {
        return Err("TypeError: not all arguments converted during string formatting".to_string());
    }
    Ok(output)
}

pub fn percent_one(flags: &str, kind: char, value: &Value) -> Result<String, String> {
    let mut spec = String::new();
    for flag in flags.chars() {
        match flag {
            '-' => spec.push('<'),
            other => spec.push(other),
        }
    }
    match kind {
        'd' | 'i' | 'u' => {
            let number = match value {
                Value::Int(number) => *number,
                Value::Bool(flag) => i64::from(*flag),
                Value::Float(number) => math_to_int(*number)?,
                other => {
                    return Err(format!(
                        "TypeError: %{kind} format: a number is required, not {}",
                        other.type_name()
                    ))
                }
            };
            format_value(&Value::Int(number), &format!("{spec}d"))
        }
        's' => format_value(&Value::Str(value.display()), &spec),
        'r' | 'a' => format_value(&Value::Str(value.repr()), &spec),
        'f' | 'F' | 'e' | 'E' | 'g' | 'G' => {
            let number = value.as_float()?;
            format_value(&Value::Float(number), &format!("{spec}{kind}"))
        }
        'x' | 'X' | 'o' => format_value(&Value::Int(value.as_int()?), &format!("{spec}{kind}")),
        'c' => format_value(&Value::Int(value.as_int()?), &format!("{spec}c")),
        other => Err(format!(
            "ValueError: unsupported format character '{other}'"
        )),
    }
}

/// The builtin functions that can be passed around as values.
pub fn builtin_name(name: &str) -> Option<&'static str> {
    match name {
        "len" => Some("len"),
        "abs" => Some("abs"),
        "repr" => Some("repr"),
        "round" => Some("round"),
        "sorted" => Some("sorted"),
        "reversed" => Some("reversed"),
        "min" => Some("min"),
        "max" => Some("max"),
        "sum" => Some("sum"),
        "any" => Some("any"),
        "all" => Some("all"),
        "enumerate" => Some("enumerate"),
        "zip" => Some("zip"),
        "chr" => Some("chr"),
        "ord" => Some("ord"),
        "map" => Some("map"),
        "filter" => Some("filter"),
        "print" => Some("print"),
        "divmod" => Some("divmod"),
        "pow" => Some("pow"),
        "format" => Some("format"),
        _ => None,
    }
}

/// Sorts `(key, item)` pairs by key, keeping equal keys in order.
pub fn sort_keyed(mut keyed: Vec<(Value, Value)>, reverse: bool) -> Result<Vec<Value>, String> {
    let mut error = None;
    keyed.sort_by(|(a, _), (b, _)| match values_compare(a, b) {
        Some(ordering) => {
            if reverse {
                ordering.reverse()
            } else {
                ordering
            }
        }
        None => {
            error = Some(format!(
                "'<' not supported between instances of '{}' and '{}'",
                a.type_name(),
                b.type_name()
            ));
            std::cmp::Ordering::Equal
        }
    });
    match error {
        Some(error) => Err(error),
        None => Ok(keyed.into_iter().map(|(_, item)| item).collect()),
    }
}

/// The exception names of an `except` clause.
pub fn exception_kinds(expression: &Expr) -> Result<Vec<String>, String> {
    match expression {
        Expr::Name(name) => Ok(vec![name.clone()]),
        Expr::Tuple(items) => {
            let mut kinds = Vec::new();
            for item in items {
                kinds.extend(exception_kinds(item)?);
            }
            Ok(kinds)
        }
        _ => Err("invalid exception type".to_string()),
    }
}

/// Whether a name is a builtin exception class.
pub fn is_exception_name(name: &str) -> bool {
    matches!(
        name,
        "Exception"
            | "BaseException"
            | "ArithmeticError"
            | "AssertionError"
            | "AttributeError"
            | "FileNotFoundError"
            | "IndexError"
            | "KeyError"
            | "NameError"
            | "NotImplementedError"
            | "OSError"
            | "OverflowError"
            | "RuntimeError"
            | "StopIteration"
            | "TypeError"
            | "ValueError"
            | "ZeroDivisionError"
    )
}

/// Whether two values are equal, following Python's `==`.
pub fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::Float(a), Value::Float(b)) => a == b,
        (Value::Int(a), Value::Float(b)) | (Value::Float(b), Value::Int(a)) => {
            cmp_int_float(*a, *b) == Some(std::cmp::Ordering::Equal)
        }
        (Value::Bool(a), Value::Float(b)) => {
            cmp_int_float(i64::from(*a), *b) == Some(std::cmp::Ordering::Equal)
        }
        (Value::Float(a), Value::Bool(b)) => {
            cmp_int_float(i64::from(*b), *a) == Some(std::cmp::Ordering::Equal)
        }
        (Value::Str(a), Value::Str(b)) => a == b,
        (
            Value::Range {
                start: a_start,
                stop: a_stop,
                step: a_step,
            },
            Value::Range {
                start: b_start,
                stop: b_stop,
                step: b_step,
            },
        ) => ranges_equal((*a_start, *a_stop, *a_step), (*b_start, *b_stop, *b_step)),
        (Value::List(a), Value::List(b)) | (Value::Tuple(a), Value::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| values_equal(x, y))
        }
        (Value::Set(a), Value::Set(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|item| b.iter().any(|other| values_equal(item, other)))
        }
        (Value::Dict(a), Value::Dict(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| match dict_get(b, key) {
                    Some(other) => values_equal(value, &other),
                    None => false,
                })
        }
        _ => match (left.int_value(), right.int_value()) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        },
    }
}

/// Orders two comparable values, following Python's `<`.
pub fn values_compare(left: &Value, right: &Value) -> Option<std::cmp::Ordering> {
    match (left, right) {
        (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
        (Value::Int(a), Value::Float(b)) => cmp_int_float(*a, *b),
        (Value::Float(a), Value::Int(b)) => cmp_int_float(*b, *a).map(|o| o.reverse()),
        (Value::Bool(a), Value::Float(b)) => cmp_int_float(i64::from(*a), *b),
        (Value::Float(a), Value::Bool(b)) => cmp_int_float(i64::from(*b), *a).map(|o| o.reverse()),
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
        (Value::Str(a), Value::Str(b)) => Some(a.cmp(b)),
        _ => match (left.int_value(), right.int_value()) {
            (Some(a), Some(b)) => Some(a.cmp(&b)),
            _ => None,
        },
    }
}

pub fn overflow_error() -> String {
    "OverflowError: integer overflow".to_string()
}

pub fn checked_int(result: Option<i64>) -> Result<Value, String> {
    result.map(Value::Int).ok_or_else(overflow_error)
}

/// Integer power. A result outside i64 is an overflow error, which the CLI
/// routes to CPython, so the observable result stays CPython's.
pub fn int_pow(base: i64, exponent: i64) -> Result<Value, String> {
    if exponent < 0 {
        return Ok(Value::Float((base as f64).powf(exponent as f64)));
    }
    if base == 0 || base == 1 {
        return Ok(Value::Int(base));
    }
    if base == -1 {
        return Ok(Value::Int(if exponent % 2 == 0 { 1 } else { -1 }));
    }
    let exponent = u32::try_from(exponent).map_err(|_| overflow_error())?;
    checked_int(base.checked_pow(exponent))
}

/// One binary operation with Python semantics.
pub fn binary_values(op: BinaryOp, left: &Value, right: &Value) -> Result<Value, String> {
    if matches!(op, BinaryOp::In | BinaryOp::NotIn) {
        return mixed_binary(op, left, right);
    }
    let (Some(left_int), Some(right_int)) = (left.int_value(), right.int_value()) else {
        return mixed_binary(op, left, right);
    };
    let (left, right) = (left_int, right_int);
    match op {
        BinaryOp::Add => checked_int(left.checked_add(right)),
        BinaryOp::Sub => checked_int(left.checked_sub(right)),
        BinaryOp::Mul => checked_int(left.checked_mul(right)),
        BinaryOp::Div => {
            if right == 0 {
                return Err("ZeroDivisionError: division by zero".to_string());
            }
            Ok(Value::Float(left as f64 / right as f64))
        }
        BinaryOp::FloorDiv => {
            if right == 0 {
                return Err("ZeroDivisionError: division by zero".to_string());
            }
            if left == i64::MIN && right == -1 {
                return Err(overflow_error());
            }
            let quotient = left / right;
            let rounds_down = left % right != 0 && (left < 0) != (right < 0);
            Ok(Value::Int(quotient - i64::from(rounds_down)))
        }
        BinaryOp::Mod => {
            if right == 0 {
                return Err("ZeroDivisionError: division by zero".to_string());
            }
            if left == i64::MIN && right == -1 {
                return Ok(Value::Int(0));
            }
            let mut result = left % right;
            if result != 0 && (result < 0) != (right < 0) {
                result += right;
            }
            Ok(Value::Int(result))
        }
        BinaryOp::Pow => int_pow(left, right),
        BinaryOp::Lt => Ok(Value::Bool(left < right)),
        BinaryOp::Gt => Ok(Value::Bool(left > right)),
        BinaryOp::Le => Ok(Value::Bool(left <= right)),
        BinaryOp::Ge => Ok(Value::Bool(left >= right)),
        BinaryOp::Eq => Ok(Value::Bool(left == right)),
        BinaryOp::Ne => Ok(Value::Bool(left != right)),
        BinaryOp::In | BinaryOp::NotIn => unreachable!("membership is routed to mixed_binary"),
    }
}

/// Arithmetic and comparison when at least one side is not an int.
pub fn mixed_binary(op: BinaryOp, left: &Value, right: &Value) -> Result<Value, String> {
    match op {
        BinaryOp::Eq => return Ok(Value::Bool(values_equal(left, right))),
        BinaryOp::Ne => return Ok(Value::Bool(!values_equal(left, right))),
        BinaryOp::In | BinaryOp::NotIn => {
            let found = contains(right, left)?;
            let result = if op == BinaryOp::In { found } else { !found };
            return Ok(Value::Bool(result));
        }
        BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge => {
            let ordering = values_compare(left, right).ok_or_else(|| {
                format!(
                    "'{}' not supported between instances of '{}' and '{}'",
                    op_symbol(op),
                    left.display(),
                    right.display()
                )
            })?;
            let result = match op {
                BinaryOp::Lt => ordering.is_lt(),
                BinaryOp::Gt => ordering.is_gt(),
                BinaryOp::Le => ordering.is_le(),
                _ => ordering.is_ge(),
            };
            return Ok(Value::Bool(result));
        }
        BinaryOp::Mod => {
            if let Value::Str(template) = left {
                return Ok(Value::Str(percent_format(template, right)?));
            }
        }
        BinaryOp::Add => {
            if let (Value::Str(a), Value::Str(b)) = (left, right) {
                return Ok(Value::Str(format!("{a}{b}")));
            }
            if let (Value::List(a), Value::List(b)) = (left, right) {
                let mut items = a.clone();
                items.extend(b.iter().cloned());
                return Ok(Value::List(items));
            }
            let (a, b) = (left.as_float()?, right.as_float()?);
            return Ok(Value::Float(a + b));
        }
        _ => {}
    }
    let left_number = left.as_float()?;
    let right_number = right.as_float()?;
    match op {
        BinaryOp::Sub => Ok(Value::Float(left_number - right_number)),
        BinaryOp::Mul => Ok(Value::Float(left_number * right_number)),
        BinaryOp::Div => {
            if right_number == 0.0 {
                return Err("ZeroDivisionError: division by zero".to_string());
            }
            Ok(Value::Float(left_number / right_number))
        }
        BinaryOp::FloorDiv => {
            if right_number == 0.0 {
                return Err("ZeroDivisionError: division by zero".to_string());
            }
            Ok(Value::Float((left_number / right_number).floor()))
        }
        BinaryOp::Mod => {
            if right_number == 0.0 {
                return Err("ZeroDivisionError: division by zero".to_string());
            }
            Ok(Value::Float(
                left_number - (left_number / right_number).floor() * right_number,
            ))
        }
        BinaryOp::Pow => Ok(Value::Float(left_number.powf(right_number))),
        _ => Err("unsupported operation".to_string()),
    }
}

/// `start:stop:step` normalized the way Python does for a sequence of
/// `length` items.
pub fn normalize_slice(
    start: Option<i64>,
    stop: Option<i64>,
    step: i64,
    length: i64,
) -> Result<(i64, i64, i64), String> {
    if step == 0 {
        return Err("slice step cannot be zero".to_string());
    }
    let clamp = |value: i64, low: i64, high: i64| value.max(low).min(high);
    let normalize = |value: i64, low: i64, high: i64| {
        clamp(if value < 0 { value + length } else { value }, low, high)
    };
    if step > 0 {
        let start = start.map_or(0, |value| normalize(value, 0, length));
        let stop = stop.map_or(length, |value| normalize(value, 0, length));
        Ok((start, stop, step))
    } else {
        let start = start.map_or(length - 1, |value| normalize(value, -1, length - 1));
        let stop = stop.map_or(-1, |value| normalize(value, -1, length - 1));
        Ok((start, stop, step))
    }
}

/// `value[start:stop:step]` for a list, tuple, string or range.
pub fn slice(
    value: &Value,
    start: Option<i64>,
    stop: Option<i64>,
    step: Option<i64>,
) -> Result<Value, String> {
    let step = step.unwrap_or(1);
    let length = value.len()? as i64;
    let (from, to, step) = normalize_slice(start, stop, step, length)?;
    let indices: Vec<usize> = {
        let mut indices = Vec::new();
        let mut index = from;
        while (step > 0 && index < to) || (step < 0 && index > to) {
            indices.push(index as usize);
            index += step;
        }
        indices
    };
    match value {
        Value::List(items) => Ok(Value::List(
            indices
                .into_iter()
                .map(|index| items[index].clone())
                .collect(),
        )),
        Value::Tuple(items) => Ok(Value::Tuple(
            indices
                .into_iter()
                .map(|index| items[index].clone())
                .collect(),
        )),
        Value::Str(text) => {
            let characters: Vec<char> = text.chars().collect();
            Ok(Value::Str(
                indices.into_iter().map(|index| characters[index]).collect(),
            ))
        }
        Value::Range {
            start,
            step: range_step,
            ..
        } => Ok(Value::Range {
            start: start + from * range_step,
            stop: start + to * range_step,
            step: range_step * step,
        }),
        _ => Err(format!("'{}' object is not sliceable", value.type_name())),
    }
}

/// Whether `needle` is in `haystack`, for the `in` operator.
pub fn contains(haystack: &Value, needle: &Value) -> Result<bool, String> {
    match haystack {
        Value::Str(text) => Ok(text.contains(needle.as_str()?)),
        Value::List(items) | Value::Tuple(items) => {
            Ok(items.iter().any(|item| values_equal(item, needle)))
        }
        Value::Dict(entries) => Ok(entries.iter().any(|(key, _)| values_equal(key, needle))),
        Value::Set(items) => Ok(items.iter().any(|item| values_equal(item, needle))),
        Value::Range { start, stop, step } => {
            let needle = needle.as_int()?;
            if *step > 0 {
                Ok(needle >= *start && needle < *stop && (needle - start) % step == 0)
            } else {
                Ok(needle <= *start && needle > *stop && (start - needle) % -step == 0)
            }
        }
        _ => Err(format!(
            "argument of type '{}' is not iterable",
            haystack.type_name()
        )),
    }
}

/// An open file: read text in `data`, text written since the last flush
/// in `written`.
#[derive(Clone, Debug, PartialEq)]
pub struct FileState {
    pub path: String,
    pub mode: String,
    pub data: String,
    pub position: usize,
    pub written: String,
    pub closed: bool,
}

pub fn open_file(path: &str, mode: &str) -> Result<FileState, String> {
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

pub fn flush_file(state: &mut FileState) -> Result<(), String> {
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

pub fn file_method(state: &mut FileState, name: &str, args: &[Value]) -> Result<Value, String> {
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
pub fn close_value(value: Value) -> Result<(), String> {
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
pub fn native_module(name: &str) -> Option<HashMap<String, Value>> {
    if name != "math" {
        return None;
    }
    let mut scope = HashMap::new();
    scope.insert("pi".to_string(), Value::Float(std::f64::consts::PI));
    scope.insert("e".to_string(), Value::Float(std::f64::consts::E));
    scope.insert("tau".to_string(), Value::Float(std::f64::consts::TAU));
    scope.insert("inf".to_string(), Value::Float(f64::INFINITY));
    scope.insert("nan".to_string(), Value::Float(f64::NAN));
    for (name, implementation) in [
        ("sqrt", "math.sqrt"),
        ("floor", "math.floor"),
        ("ceil", "math.ceil"),
        ("trunc", "math.trunc"),
        ("fabs", "math.fabs"),
        ("exp", "math.exp"),
        ("pow", "math.pow"),
        ("log", "math.log"),
        ("log10", "math.log10"),
        ("log2", "math.log2"),
        ("sin", "math.sin"),
        ("cos", "math.cos"),
        ("tan", "math.tan"),
        ("asin", "math.asin"),
        ("acos", "math.acos"),
        ("atan", "math.atan"),
        ("atan2", "math.atan2"),
        ("hypot", "math.hypot"),
        ("degrees", "math.degrees"),
        ("radians", "math.radians"),
        ("isqrt", "math.isqrt"),
        ("fmod", "math.fmod"),
        ("gcd", "math.gcd"),
        ("factorial", "math.factorial"),
    ] {
        scope.insert(name.to_string(), Value::Builtin(implementation));
    }
    Some(scope)
}

pub fn math_log(value: f64) -> Result<f64, String> {
    if value <= 0.0 {
        return Err("ValueError: expected a positive input".to_string());
    }
    Ok(value.ln())
}

pub fn math_to_int(value: f64) -> Result<i64, String> {
    if value.is_nan() {
        return Err("ValueError: cannot convert float NaN to integer".to_string());
    }
    if value.is_infinite()
        || value >= 9_223_372_036_854_775_808.0
        || value < -9_223_372_036_854_775_808.0
    {
        return Err("OverflowError: cannot convert float to integer".to_string());
    }
    Ok(value as i64)
}

/// `pow(base, exponent, modulus)` with modular exponentiation and an
/// inverse for a negative exponent.
pub fn modular_pow(base: i64, exponent: i64, modulus: i64) -> Result<i64, String> {
    if modulus == 0 {
        return Err("ValueError: pow() 3rd argument cannot be 0".to_string());
    }
    let mut base = base.rem_euclid(modulus);
    let mut result = 1i64.rem_euclid(modulus);
    let mut exponent = match u64::try_from(exponent) {
        Ok(exponent) => exponent,
        Err(_) => {
            base = modular_inverse(base, modulus).ok_or_else(|| {
                "ValueError: base is not invertible for the given modulus".to_string()
            })?;
            exponent.unsigned_abs()
        }
    };
    while exponent > 0 {
        if exponent & 1 == 1 {
            result = (result as i128 * base as i128 % modulus as i128) as i64;
        }
        base = (base as i128 * base as i128 % modulus as i128) as i64;
        exponent >>= 1;
    }
    Ok(result)
}

pub fn modular_inverse(base: i64, modulus: i64) -> Option<i64> {
    let (mut old_r, mut r) = (base, modulus);
    let (mut old_s, mut s) = (1i64, 0i64);
    while r != 0 {
        let quotient = old_r / r;
        (old_r, r) = (r, old_r - quotient * r);
        (old_s, s) = (s, old_s - quotient * s);
    }
    if old_r != 1 {
        return None;
    }
    Some(old_s.rem_euclid(modulus))
}

pub fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The standard library directory of the resolved Python runtime.
pub fn stdlib_directory() -> Option<std::path::PathBuf> {
    let runtime = crate::helpers::runtime::resolve().ok()?;
    let prefix = runtime.path.parent()?.parent()?;
    let lib = prefix.join("lib");
    let mut directories: Vec<std::path::PathBuf> = std::fs::read_dir(&lib)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("python3"))
                && path.is_dir()
        })
        .collect();
    directories.sort();
    directories.pop()
}

/// The hash CPython gives an int or bool, or `None` for other values.
pub fn cpython_int_hash(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(if *number == -1 { -2 } else { *number }),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}
