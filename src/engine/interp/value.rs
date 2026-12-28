use super::*;

pub use crate::core::element::{Attribute, AttributeValue, Node, Renderer, TextRenderer};
pub use crate::core::syntax::ast::{BinaryOp, Class, Expr, Function, Item, Stmt};
pub use crate::helpers::text::rounding::cmp_int_float;
pub use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub class: String,
    pub fields: HashMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    Dict(Vec<(Value, Value)>),
    /// A set, kept unique in insertion order.
    Set(Vec<Value>),
    /// An open file object.
    File(Box<FileState>),
    Range {
        start: i64,
        stop: i64,
        step: i64,
    },
    /// A dict view such as `dict_keys([...])`.
    View {
        label: &'static str,
        items: Vec<Value>,
    },
    /// A builtin class object such as `int`, used by `type` and `isinstance`.
    Type(&'static str),
    /// A raised or caught exception, such as `ValueError('bad')`.
    Exception {
        kind: String,
        message: String,
    },
    /// A function or lambda used as a value.
    Callable {
        function: std::rc::Rc<Function>,
        defaults: std::rc::Rc<Vec<Option<Value>>>,
        /// The enclosing scope a nested function reads and rebinds
        /// through `nonlocal`.
        closure: Option<std::rc::Rc<std::cell::RefCell<HashMap<String, Value>>>>,
    },
    /// A builtin function such as `len` used as a value.
    Builtin(&'static str),
    /// A class used as a value, such as `Animal` in `Animal.__init__`.
    Class(String),
    /// An imported module.
    Module(String),
    /// `super()` inside a method: the class that called and the instance.
    Super {
        class: String,
        instance: Box<Instance>,
    },
    Element(Vec<Node>),
    Instance(Instance),
}

impl Value {
    /// The integer a value stands for when it is used as one, as Python
    /// treats `bool` as a subclass of `int`.
    pub fn int_value(&self) -> Option<i64> {
        match self {
            Value::Bool(value) => Some(i64::from(*value)),
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }
}

/// Formats a float the way `str()` does in Python.
pub fn format_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let abs = value.abs();
    if abs != 0.0 && (abs < 1e-4 || abs >= 1e16) {
        let formatted = format!("{value:e}");
        let (mantissa, exponent) = formatted.split_once('e').expect("exponent form");
        let exponent: i32 = exponent.parse().expect("an exponent");
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let text = format!("{value}");
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

/// The length of a range, as Python computes it.
/// Whether two ranges denote the same sequence, as CPython compares them.
/// Two ranges with the same length, first element and last element hold the
/// same elements, because the step follows from the length and the bounds.
pub fn ranges_equal(a: (i64, i64, i64), b: (i64, i64, i64)) -> bool {
    let length = range_length(a.0, a.1, a.2);
    if length != range_length(b.0, b.1, b.2) {
        return false;
    }
    if length == 0 {
        return true;
    }
    if a.0 != b.0 {
        return false;
    }
    if length == 1 {
        return true;
    }
    let last =
        |(start, _, step): (i64, i64, i64)| start as i128 + (length as i128 - 1) * step as i128;
    last(a) == last(b)
}

pub fn range_length(start: i64, stop: i64, step: i64) -> usize {
    if step > 0 {
        if stop > start {
            ((stop - start) as u64).div_ceil(step as u64) as usize
        } else {
            0
        }
    } else if start > stop {
        ((start - stop) as u64).div_ceil((-step) as u64) as usize
    } else {
        0
    }
}

impl Value {
    pub fn as_int(&self) -> Result<i64, String> {
        self.int_value()
            .ok_or_else(|| "expected integer".to_string())
    }

    /// An int or a float as a float, for mixed arithmetic.
    pub fn as_float(&self) -> Result<f64, String> {
        match self {
            Value::Bool(value) => Ok(if *value { 1.0 } else { 0.0 }),
            Value::Int(value) => Ok(*value as f64),
            Value::Float(value) => Ok(*value),
            _ => Err("expected number".to_string()),
        }
    }

    pub fn as_str(&self) -> Result<&str, String> {
        match self {
            Value::Str(text) => Ok(text),
            _ => Err(format!("expected str, got {}", self.type_name())),
        }
    }

    /// The pairs of a value used to update a dict.
    pub fn dict_entries(&self) -> Result<Vec<(Value, Value)>, String> {
        match self {
            Value::Dict(entries) => Ok(entries.clone()),
            Value::List(items) => items
                .iter()
                .map(|item| match item {
                    Value::Tuple(pair) if pair.len() == 2 => Ok((pair[0].clone(), pair[1].clone())),
                    _ => Err("dictionary update sequence element is not a pair".to_string()),
                })
                .collect(),
            _ => Err(format!("'{}' object is not a mapping", self.type_name())),
        }
    }

    /// Whether `value` matches the class named `name` for `isinstance`.
    pub fn matches_type(&self, name: &str) -> bool {
        match name {
            "int" => matches!(self, Value::Int(_) | Value::Bool(_)),
            "bool" => matches!(self, Value::Bool(_)),
            "float" => matches!(self, Value::Float(_)),
            "str" => matches!(self, Value::Str(_)),
            "list" => matches!(self, Value::List(_)),
            "tuple" => matches!(self, Value::Tuple(_)),
            "dict" => matches!(self, Value::Dict(_)),
            "range" => matches!(self, Value::Range { .. }),
            "object" => true,
            _ => false,
        }
    }

    /// The items a `for` loop or a template loop visits.
    pub fn items(&self) -> Result<Vec<Value>, String> {
        match self {
            Value::List(items) | Value::Tuple(items) => Ok(items.clone()),
            Value::View { items, .. } => Ok(items.clone()),
            Value::Dict(entries) => Ok(entries.iter().map(|(key, _)| key.clone()).collect()),
            Value::Set(items) => Ok(cpython_set_order(items).unwrap_or_else(|| items.clone())),
            Value::File(state) => Ok(state
                .data
                .get(state.position..)
                .unwrap_or_default()
                .lines()
                .map(|line| Value::Str(format!("{line}\n")))
                .collect()),
            Value::Range { start, stop, step } => Ok((0..range_length(*start, *stop, *step))
                .map(|index| Value::Int(start + index as i64 * step))
                .collect()),
            Value::Str(text) => Ok(text.chars().map(|c| Value::Str(c.to_string())).collect()),
            _ => Err(format!("'{}' object is not iterable", self.display())),
        }
    }

    pub fn len(&self) -> Result<usize, String> {
        match self {
            Value::Str(text) => Ok(text.chars().count()),
            Value::List(items) | Value::Tuple(items) => Ok(items.len()),
            Value::View { items, .. } => Ok(items.len()),
            Value::Dict(entries) => Ok(entries.len()),
            Value::Set(items) => Ok(items.len()),
            Value::Range { start, stop, step } => Ok(range_length(*start, *stop, *step)),
            _ => Err(format!(
                "object of type '{}' has no len()",
                self.type_name()
            )),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::None => "NoneType",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::List(_) => "list",
            Value::Tuple(_) => "tuple",
            Value::Dict(_) => "dict",
            Value::Set(_) => "set",
            Value::File(_) => "TextIOWrapper",
            Value::Range { .. } => "range",
            Value::View { label, .. } => label,
            Value::Type(_) => "type",
            Value::Exception { .. } => "Exception",
            Value::Callable { .. } => "function",
            Value::Builtin(_) => "builtin_function_or_method",
            Value::Class(_) => "type",
            Value::Module(_) => "module",
            Value::Super { .. } => "super",
            Value::Element(_) => "Element",
            Value::Instance(_) => "object",
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(value) => *value,
            Value::Int(value) => *value != 0,
            Value::Float(value) => *value != 0.0,
            Value::Str(value) => !value.is_empty(),
            Value::List(items) | Value::Tuple(items) => !items.is_empty(),
            Value::Dict(entries) => !entries.is_empty(),
            Value::Set(items) => !items.is_empty(),
            Value::File(_) => true,
            Value::Range { start, stop, step } => range_length(*start, *stop, *step) != 0,
            Value::View { items, .. } => !items.is_empty(),
            Value::Type(_) => true,
            Value::Exception { .. } => true,
            Value::Callable { .. } => true,
            Value::Builtin(_) => true,
            Value::Class(_) => true,
            Value::Module(_) => true,
            Value::Super { .. } => true,
            Value::Element(nodes) => !nodes.is_empty(),
            Value::Instance(_) => true,
        }
    }

    /// `str(value)`: what `print` writes.
    pub fn display(&self) -> String {
        match self {
            Value::None => "None".to_string(),
            Value::Bool(value) => {
                if *value {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            Value::Int(value) => value.to_string(),
            Value::Float(value) => format_float(*value),
            Value::Str(value) => value.clone(),
            Value::List(items) => {
                let inner = items.iter().map(Value::repr).collect::<Vec<_>>().join(", ");
                format!("[{inner}]")
            }
            Value::Tuple(items) => {
                let inner = items.iter().map(Value::repr).collect::<Vec<_>>().join(", ");
                if items.len() == 1 {
                    format!("({inner},)")
                } else {
                    format!("({inner})")
                }
            }
            Value::Dict(entries) => {
                let inner = entries
                    .iter()
                    .map(|(key, value)| format!("{}: {}", key.repr(), value.repr()))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{{{inner}}}")
            }
            Value::File(state) => format!("<file '{}'>", state.path),
            Value::Set(items) => {
                if items.is_empty() {
                    return "set()".to_string();
                }
                let ordered = cpython_set_order(items).unwrap_or_else(|| items.clone());
                let inner = ordered
                    .iter()
                    .map(Value::repr)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{{{inner}}}")
            }
            Value::Range { start, stop, step } => {
                if *step == 1 {
                    format!("range({start}, {stop})")
                } else {
                    format!("range({start}, {stop}, {step})")
                }
            }
            Value::View { label, items } => {
                let inner = items.iter().map(Value::repr).collect::<Vec<_>>().join(", ");
                format!("{label}([{inner}])")
            }
            Value::Type(name) => format!("<class '{name}'>"),
            Value::Exception { kind, message } => {
                // str(KeyError("k")) is the repr of the key.
                if kind == "KeyError" && !message.starts_with('\'') && !message.starts_with('"') {
                    python_string_repr(message)
                } else {
                    message.clone()
                }
            }
            Value::Callable { function, .. } => format!("<function {}>", function.name),
            Value::Builtin(name) => format!("<built-in function {name}>"),
            Value::Class(name) => format!("<class '__main__.{name}'>"),
            Value::Module(name) => format!("<module '{name}'>"),
            Value::Super { class, .. } => format!("<super: <class '{class}'> >"),
            Value::Element(nodes) => TextRenderer.render(nodes),
            Value::Instance(instance) => {
                let mut fields: Vec<String> = instance
                    .fields
                    .iter()
                    .map(|(name, value)| format!("{name}={}", value.display()))
                    .collect();
                fields.sort();
                format!("{}({})", instance.class, fields.join(", "))
            }
        }
    }

    /// `repr(value)`: what `print` writes for an item inside a container.
    pub fn repr(&self) -> String {
        match self {
            Value::Str(text) => python_string_repr(text),
            Value::Exception { kind, message } => {
                if message.is_empty() {
                    kind.clone()
                } else {
                    format!("{kind}({})", python_string_repr(message))
                }
            }
            _ => self.display(),
        }
    }
}

/// `repr` of a Python string: quoted, preferring single quotes.
pub fn python_string_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut output = String::new();
    output.push(quote);
    for character in text.chars() {
        match character {
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            c if c == quote => {
                output.push('\\');
                output.push(c);
            }
            c => output.push(c),
        }
    }
    output.push(quote);
    output
}

/// A parsed format spec such as `>10.2f` or `03d`.
#[derive(Default)]
pub struct FormatSpec {
    pub fill: char,
    pub align: Option<char>,
    pub sign: Option<char>,
    pub alternate: bool,
    pub zero: bool,
    pub width: Option<usize>,
    pub comma: bool,
    pub precision: Option<usize>,
    pub kind: Option<char>,
}

pub fn parse_format_spec(spec: &str) -> Result<FormatSpec, String> {
    let mut parsed = FormatSpec {
        fill: ' ',
        ..FormatSpec::default()
    };
    let characters: Vec<char> = spec.chars().collect();
    let mut index = 0;
    if characters.len() >= 2 && matches!(characters[1], '<' | '>' | '^' | '=') {
        parsed.fill = characters[0];
        parsed.align = Some(characters[1]);
        index = 2;
    } else if index < characters.len() && matches!(characters[index], '<' | '>' | '^' | '=') {
        parsed.align = Some(characters[index]);
        index += 1;
    }
    if index < characters.len() && matches!(characters[index], '+' | '-' | ' ') {
        parsed.sign = Some(characters[index]);
        index += 1;
    }
    if index < characters.len() && characters[index] == '#' {
        parsed.alternate = true;
        index += 1;
    }
    if index < characters.len() && characters[index] == '0' {
        parsed.zero = true;
        index += 1;
    }
    let width_start = index;
    while index < characters.len() && characters[index].is_ascii_digit() {
        index += 1;
    }
    if index > width_start {
        let width: String = characters[width_start..index].iter().collect();
        parsed.width = Some(width.parse().map_err(|_| "invalid width".to_string())?);
    }
    if index < characters.len() && characters[index] == ',' {
        parsed.comma = true;
        index += 1;
    }
    if index < characters.len() && characters[index] == '.' {
        index += 1;
        let precision_start = index;
        while index < characters.len() && characters[index].is_ascii_digit() {
            index += 1;
        }
        if index == precision_start {
            return Err("format spec has no precision digits".to_string());
        }
        let precision: String = characters[precision_start..index].iter().collect();
        parsed.precision = Some(
            precision
                .parse()
                .map_err(|_| "invalid precision".to_string())?,
        );
    }
    if index < characters.len() {
        parsed.kind = Some(characters[index]);
        index += 1;
    }
    if index != characters.len() {
        return Err(format!("invalid format spec '{spec}'"));
    }
    Ok(parsed)
}

pub fn sign_text(spec: &FormatSpec) -> &'static str {
    match spec.sign {
        Some('+') => "+",
        Some(' ') => " ",
        _ => "",
    }
}

pub fn pad_text(text: &str, spec: &FormatSpec, default_align: char) -> String {
    let Some(width) = spec.width else {
        return text.to_string();
    };
    let length = text.chars().count();
    if length >= width {
        return text.to_string();
    }
    let padding = width - length;
    let fill = spec.fill.to_string();
    match spec.align.unwrap_or(default_align) {
        '<' => format!("{text}{}", fill.repeat(padding)),
        '^' => {
            let left = padding / 2;
            format!("{}{text}{}", fill.repeat(left), fill.repeat(padding - left))
        }
        _ => format!("{}{text}", fill.repeat(padding)),
    }
}

pub fn pad_number(sign: &str, body: &str, spec: &FormatSpec) -> String {
    let text = format!("{sign}{body}");
    let Some(width) = spec.width else {
        return text;
    };
    let length = text.chars().count();
    if length >= width {
        return text;
    }
    let padding = width - length;
    if spec.zero && spec.align.is_none() {
        return format!("{sign}{}{body}", "0".repeat(padding));
    }
    let fill = spec.fill.to_string();
    match spec.align.unwrap_or('>') {
        '<' => format!("{text}{}", fill.repeat(padding)),
        '^' => {
            let left = padding / 2;
            format!("{}{text}{}", fill.repeat(left), fill.repeat(padding - left))
        }
        _ => format!("{}{text}", fill.repeat(padding)),
    }
}

pub fn group_thousands(digits: &str) -> String {
    let mut grouped = String::new();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(character);
    }
    grouped
}

/// Rewrites a Rust exponent such as `1.5e2` into Python's `1.5e+02`.
pub fn python_exponent(text: &str) -> String {
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return text.to_string();
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{mantissa}e{sign}{:02}", exponent.abs())
}

pub fn format_int(value: i64, spec: &FormatSpec) -> Result<String, String> {
    let negative = value < 0;
    let magnitude = value.unsigned_abs();
    let sign = if negative { "-" } else { sign_text(spec) };
    let (digits, prefix) = match spec.kind {
        None | Some('d') => {
            let digits = magnitude.to_string();
            let digits = if spec.comma {
                group_thousands(&digits)
            } else {
                digits
            };
            (digits, String::new())
        }
        Some('x') => (
            format!("{magnitude:x}"),
            if spec.alternate { "0x" } else { "" }.to_string(),
        ),
        Some('X') => (
            format!("{magnitude:X}"),
            if spec.alternate { "0X" } else { "" }.to_string(),
        ),
        Some('o') => (
            format!("{magnitude:o}"),
            if spec.alternate { "0o" } else { "" }.to_string(),
        ),
        Some('b') => (
            format!("{magnitude:b}"),
            if spec.alternate { "0b" } else { "" }.to_string(),
        ),
        Some('n') => (group_thousands(&magnitude.to_string()), String::new()),
        Some('c') => match char::from_u32(magnitude as u32) {
            Some(character) => (character.to_string(), String::new()),
            None => return Err("invalid character code".to_string()),
        },
        Some('f') | Some('e') | Some('E') | Some('g') | Some('%') => {
            return format_float_spec(value as f64, spec)
        }
        Some(kind) => return Err(format!("unknown format code '{kind}' for int")),
    };
    Ok(pad_number(sign, &format!("{prefix}{digits}"), spec))
}

pub fn format_float_spec(value: f64, spec: &FormatSpec) -> Result<String, String> {
    let precision = spec.precision;
    let body = match spec.kind {
        None => match precision {
            Some(precision) => format!("{value:.precision$}"),
            None => format_float(value),
        },
        Some('f') => format!("{value:.precision$}", precision = precision.unwrap_or(6)),
        Some('e') => python_exponent(&format!(
            "{value:.precision$e}",
            precision = precision.unwrap_or(6)
        )),
        Some('E') => python_exponent(&format!(
            "{value:.precision$e}",
            precision = precision.unwrap_or(6)
        ))
        .to_uppercase(),
        Some('g') => {
            let precision = precision.unwrap_or(6).max(1);
            let magnitude = value.abs();
            if magnitude != 0.0 && (magnitude < 1e-4 || magnitude >= 10f64.powi(precision as i32)) {
                python_exponent(&format!("{value:.prec$e}", prec = precision - 1))
            } else {
                let text = format!("{value:.prec$}", prec = precision);
                let trimmed = text.trim_end_matches('0').trim_end_matches('.');
                if trimmed.is_empty() || trimmed == "-" {
                    "0".to_string()
                } else {
                    trimmed.to_string()
                }
            }
        }
        Some('%') => format!(
            "{:.precision$}%",
            value * 100.0,
            precision = precision.unwrap_or(6)
        ),
        Some('d') => return format_int(value as i64, spec),
        Some(kind) => return Err(format!("unknown format code '{kind}' for float")),
    };
    let negative = body.starts_with('-');
    let magnitude = body.trim_start_matches('-');
    let sign = if negative { "-" } else { sign_text(spec) };
    let body = if spec.comma {
        match magnitude.split_once('.') {
            Some((integer, fraction)) => format!("{}.{fraction}", group_thousands(integer)),
            None => group_thousands(magnitude),
        }
    } else {
        magnitude.to_string()
    };
    Ok(pad_number(sign, &body, spec))
}

pub fn format_text(text: &str, spec: &FormatSpec) -> Result<String, String> {
    let mut text = text.to_string();
    if let Some(precision) = spec.precision {
        text = text.chars().take(precision).collect();
    }
    match spec.kind {
        None | Some('s') => Ok(pad_text(&text, spec, '<')),
        Some(kind) => Err(format!("unknown format code '{kind}' for str")),
    }
}

/// `format(value, spec)`, the engine behind f-string fields.
pub fn format_value(value: &Value, spec: &str) -> Result<String, String> {
    let parsed = parse_format_spec(spec)?;
    match value {
        Value::Int(number) => format_int(*number, &parsed),
        Value::Bool(flag) => match parsed.kind {
            None | Some('s') => format_text(if *flag { "True" } else { "False" }, &parsed),
            _ => format_int(i64::from(*flag), &parsed),
        },
        Value::Float(number) => format_float_spec(*number, &parsed),
        Value::Str(text) => format_text(text, &parsed),
        other if parsed.kind.is_none() && parsed.width.is_none() => Ok(other.display()),
        other => Err(format!(
            "unsupported format string for '{}'",
            other.type_name()
        )),
    }
}

/// How a statement ends: normally, or by leaving its block.
#[derive(Clone, Debug, PartialEq)]
pub enum Flow {
    Normal,
    Return(Value),
    Break,
    Continue,
}
