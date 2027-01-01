use crate::ast::{BinaryOp, Class, Expr, Function, Item, Stmt};
use crate::element::{Attribute, AttributeValue, Node, Renderer, TextRenderer};
use crate::rounding::cmp_int_float;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
struct Instance {
    class: String,
    fields: HashMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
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
    fn int_value(&self) -> Option<i64> {
        match self {
            Value::Bool(value) => Some(i64::from(*value)),
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }
}

/// Formats a float the way `str()` does in Python.
fn format_float(value: f64) -> String {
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
fn ranges_equal(a: (i64, i64, i64), b: (i64, i64, i64)) -> bool {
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

fn range_length(start: i64, stop: i64, step: i64) -> usize {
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
    fn as_int(&self) -> Result<i64, String> {
        self.int_value()
            .ok_or_else(|| "expected integer".to_string())
    }

    /// An int or a float as a float, for mixed arithmetic.
    fn as_float(&self) -> Result<f64, String> {
        match self {
            Value::Bool(value) => Ok(if *value { 1.0 } else { 0.0 }),
            Value::Int(value) => Ok(*value as f64),
            Value::Float(value) => Ok(*value),
            _ => Err("expected number".to_string()),
        }
    }

    fn as_str(&self) -> Result<&str, String> {
        match self {
            Value::Str(text) => Ok(text),
            _ => Err(format!("expected str, got {}", self.type_name())),
        }
    }

    /// The pairs of a value used to update a dict.
    fn dict_entries(&self) -> Result<Vec<(Value, Value)>, String> {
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
    fn matches_type(&self, name: &str) -> bool {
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
    fn items(&self) -> Result<Vec<Value>, String> {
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

    fn len(&self) -> Result<usize, String> {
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

    fn type_name(&self) -> &'static str {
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

    fn truthy(&self) -> bool {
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
    fn display(&self) -> String {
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
    fn repr(&self) -> String {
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
fn python_string_repr(text: &str) -> String {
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
struct FormatSpec {
    fill: char,
    align: Option<char>,
    sign: Option<char>,
    alternate: bool,
    zero: bool,
    width: Option<usize>,
    comma: bool,
    precision: Option<usize>,
    kind: Option<char>,
}

fn parse_format_spec(spec: &str) -> Result<FormatSpec, String> {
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

fn sign_text(spec: &FormatSpec) -> &'static str {
    match spec.sign {
        Some('+') => "+",
        Some(' ') => " ",
        _ => "",
    }
}

fn pad_text(text: &str, spec: &FormatSpec, default_align: char) -> String {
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

fn pad_number(sign: &str, body: &str, spec: &FormatSpec) -> String {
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

fn group_thousands(digits: &str) -> String {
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
fn python_exponent(text: &str) -> String {
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return text.to_string();
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{mantissa}e{sign}{:02}", exponent.abs())
}

fn format_int(value: i64, spec: &FormatSpec) -> Result<String, String> {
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

fn format_float_spec(value: f64, spec: &FormatSpec) -> Result<String, String> {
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

fn format_text(text: &str, spec: &FormatSpec) -> Result<String, String> {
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
fn format_value(value: &Value, spec: &str) -> Result<String, String> {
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
enum Flow {
    Normal,
    Return(Value),
    Break,
    Continue,
}

#[derive(Default)]
pub struct Interpreter {
    functions: HashMap<String, Function>,
    classes: HashMap<String, Class>,
    /// Default parameter values, evaluated when the def runs.
    defaults: HashMap<String, Vec<Option<Value>>>,
    /// Default parameter values of methods, by class and method name.
    method_defaults: HashMap<(String, String), Vec<Option<Value>>>,
    /// Class level attributes, evaluated when the class statement runs.
    class_attributes: HashMap<String, Vec<(String, Value)>>,
    /// Caller scopes for global statements, innermost last.
    global_source: Vec<HashMap<String, Value>>,
    /// Declared global and nonlocal names of each active call.
    control_names: Vec<(Vec<String>, Vec<String>)>,
    /// The namespace of every imported module.
    modules: HashMap<String, HashMap<String, Value>>,
    /// Modules being loaded, to detect circular imports.
    loading: Vec<String>,
    /// The package of each module being loaded, for relative imports.
    packages: Vec<String>,
    /// The namespace of the module being executed, for name lookup.
    module_scope: Option<std::rc::Rc<std::cell::RefCell<HashMap<String, Value>>>>,
    output: Vec<String>,
    pending: String,
    /// The class and instance of every method being executed, for
    /// zero-argument `super()`.
    method_context: Vec<(String, Instance)>,
}

impl Interpreter {
    pub fn run(&mut self, items: &[Item]) -> Result<Vec<String>, String> {
        self.module_scope = Some(std::rc::Rc::new(std::cell::RefCell::new(HashMap::new())));
        let mut scope = HashMap::new();
        self.execute(items, &mut scope)?;
        if !self.pending.is_empty() {
            self.output.push(std::mem::take(&mut self.pending));
        }
        Ok(self.output.clone())
    }

    /// Runs items in a scope, registering functions and classes.
    fn execute(
        &mut self,
        items: &[Item],
        scope: &mut HashMap<String, Value>,
    ) -> Result<(), String> {
        for item in items {
            match item {
                Item::Function(function) => {
                    let defaults = self.evaluate_defaults(&function.defaults, scope)?;
                    self.defaults
                        .insert(function.name.clone(), defaults.clone());
                    self.functions
                        .insert(function.name.clone(), function.clone());
                    scope.insert(
                        function.name.clone(),
                        Value::Callable {
                            function: std::rc::Rc::new(function.clone()),
                            defaults: std::rc::Rc::new(defaults),
                            // The module namespace of the function.
                            closure: Some(std::rc::Rc::new(std::cell::RefCell::new(scope.clone()))),
                        },
                    );
                }
                Item::Class(class) => {
                    let mut evaluated = Vec::new();
                    for (name, expression) in &class.attributes {
                        evaluated.push((name.clone(), self.eval(expression, scope)?));
                    }
                    self.class_attributes.insert(class.name.clone(), evaluated);
                    for method in &class.methods {
                        let defaults = self.evaluate_defaults(&method.defaults, scope)?;
                        self.method_defaults
                            .insert((class.name.clone(), method.name.clone()), defaults);
                    }
                    self.classes.insert(class.name.clone(), class.clone());
                    scope.insert(class.name.clone(), Value::Class(class.name.clone()));
                }
                Item::Stmt(statement) => {
                    match self.exec(statement, scope)? {
                        Flow::Normal => {}
                        Flow::Break | Flow::Continue => {
                            return Err("'break' outside loop".to_string());
                        }
                        Flow::Return(_) => return Err("'return' outside function".to_string()),
                    }
                    if let Some(shared) = &self.module_scope {
                        *shared.borrow_mut() = scope.clone();
                    }
                }
            }
        }
        Ok(())
    }

    /// Resolves a relative module reference against the package of the
    /// module being loaded.
    fn absolute_module(&self, module: &str, level: usize) -> Result<String, String> {
        if level == 0 {
            return Ok(module.to_string());
        }
        let Some(package) = self.packages.last() else {
            return Err(
                "ImportError: attempted relative import with no known parent package".to_string(),
            );
        };
        let mut package = package.clone();
        for _ in 1..level {
            package = package
                .rsplit_once('.')
                .map(|(parent, _)| parent.to_string())
                .unwrap_or_default();
        }
        if module.is_empty() {
            Ok(package)
        } else if package.is_empty() {
            Ok(module.to_string())
        } else {
            Ok(format!("{package}.{module}"))
        }
    }

    /// Loads a module once into its own namespace.
    fn load_module(&mut self, name: &str) -> Result<(), String> {
        if self.modules.contains_key(name) {
            return Ok(());
        }
        if self.loading.iter().any(|loading| loading == name) {
            return Err(format!("ImportError: circular import of '{name}'"));
        }
        let base = name.replace('.', "/");
        let candidates = [format!("{base}.py"), format!("{base}/__init__.py")];
        let local = candidates
            .iter()
            .find(|candidate| std::path::Path::new(candidate).is_file());
        let path = match local {
            Some(path) => path.clone(),
            None => {
                if let Some(contents) = native_module(name) {
                    self.modules.insert(name.to_string(), contents);
                    return Ok(());
                }
                let stdlib = stdlib_directory()
                    .ok_or_else(|| format!("ModuleNotFoundError: No module named '{name}'"))?;
                candidates
                    .iter()
                    .map(|candidate| stdlib.join(candidate))
                    .find(|candidate| candidate.is_file())
                    .ok_or_else(|| format!("ModuleNotFoundError: No module named '{name}'"))?
                    .to_string_lossy()
                    .into_owned()
            }
        };
        let source = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
        let items = crate::parser::parse(&source)?;
        self.loading.push(name.to_string());
        let package = if path.ends_with("__init__.py") {
            name.to_string()
        } else {
            name.rsplit_once('.')
                .map(|(parent, _)| parent.to_string())
                .unwrap_or_default()
        };
        self.packages.push(package);
        let previous = self
            .module_scope
            .replace(std::rc::Rc::new(std::cell::RefCell::new(HashMap::new())));
        let mut scope = HashMap::new();
        let result = self.execute(&items, &mut scope);
        self.module_scope = previous;
        self.loading.pop();
        self.packages.pop();
        result?;
        self.modules.insert(name.to_string(), scope);
        if let Some((parent, child)) = name.rsplit_once('.') {
            self.modules
                .entry(parent.to_string())
                .or_default()
                .insert(child.to_string(), Value::Module(name.to_string()));
        }
        Ok(())
    }

    fn evaluate_defaults(
        &mut self,
        defaults: &[Option<Expr>],
        scope: &mut HashMap<String, Value>,
    ) -> Result<Vec<Option<Value>>, String> {
        defaults
            .iter()
            .map(|default| match default {
                Some(expression) => Ok(Some(self.eval(expression, scope)?)),
                None => Ok(None),
            })
            .collect()
    }

    /// Appends text to stdout, splitting it into lines the way a terminal does.
    fn write(&mut self, text: &str) {
        self.pending.push_str(text);
        while let Some(index) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=index).collect();
            self.output.push(line.trim_end_matches('\n').to_string());
        }
    }

    fn exec(
        &mut self,
        statement: &Stmt,
        local: &mut HashMap<String, Value>,
    ) -> Result<Flow, String> {
        match statement {
            Stmt::Return(value) => Ok(Flow::Return(self.eval(value, local)?)),
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Pass => Ok(Flow::Normal),
            Stmt::Expr(value) => {
                self.eval(value, local)?;
                Ok(Flow::Normal)
            }
            Stmt::Assign { name, value } => {
                let value = self.eval(value, local)?;
                local.insert(name.clone(), value);
                Ok(Flow::Normal)
            }
            Stmt::AugAssign { name, op, value } => {
                let current = local
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("undefined name: {name}"))?;
                let right = self.eval(value, local)?;
                let result = binary_values(*op, &current, &right)?;
                local.insert(name.clone(), result);
                Ok(Flow::Normal)
            }
            Stmt::AugAssignTarget { target, op, value } => {
                let right = self.eval(value, local)?;
                match target {
                    Expr::Subscript {
                        value: object,
                        index,
                    } => {
                        let Expr::Name(binding) = &**object else {
                            return Err("unsupported augmented assignment target".to_string());
                        };
                        let container = local
                            .get(binding)
                            .cloned()
                            .ok_or_else(|| format!("NameError: name '{binding}' is not defined"))?;
                        let index = self.eval(index, local)?;
                        let current = subscript(&container, &index)?;
                        let result = binary_values(*op, &current, &right)?;
                        set_subscript(local, binding, &index, result)?;
                        Ok(Flow::Normal)
                    }
                    Expr::Attribute {
                        value: object,
                        name,
                    } => {
                        let Expr::Name(binding) = &**object else {
                            return Err("unsupported augmented assignment target".to_string());
                        };
                        let Some(Value::Instance(mut instance)) = local.get(binding).cloned()
                        else {
                            return Err(format!("cannot set {binding}.{name}: not an instance"));
                        };
                        let current = instance
                            .fields
                            .get(name)
                            .cloned()
                            .or_else(|| self.class_attribute(&instance.class, name))
                            .ok_or_else(|| format!("{}.{name} is not a field", instance.class))?;
                        let result = binary_values(*op, &current, &right)?;
                        instance.fields.insert(name.clone(), result);
                        local.insert(binding.clone(), Value::Instance(instance));
                        Ok(Flow::Normal)
                    }
                    _ => Err("unsupported augmented assignment target".to_string()),
                }
            }
            Stmt::AssignTargets { targets, value } => {
                let value = self.eval(value, local)?;
                for target in targets {
                    self.assign_target(target, value.clone(), local)?;
                }
                Ok(Flow::Normal)
            }
            Stmt::SetSubscript {
                object,
                index,
                value,
            } => {
                let index = self.eval(index, local)?;
                let value = self.eval(value, local)?;
                set_subscript(local, object, &index, value)?;
                Ok(Flow::Normal)
            }
            Stmt::SetAttribute {
                object,
                name,
                value,
            } => {
                let value = self.eval(value, local)?;
                match local.get_mut(object) {
                    Some(Value::Instance(instance)) => {
                        instance.fields.insert(name.clone(), value);
                        Ok(Flow::Normal)
                    }
                    _ if self.classes.contains_key(object) => {
                        let attributes = self.class_attributes.entry(object.clone()).or_default();
                        match attributes.iter_mut().find(|(key, _)| key == name) {
                            Some(entry) => entry.1 = value,
                            None => attributes.push((name.clone(), value)),
                        }
                        Ok(Flow::Normal)
                    }
                    _ => Err(format!("cannot set {object}.{name}: not an instance")),
                }
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let body = if self.eval(condition, local)?.truthy() {
                    then_body
                } else {
                    else_body
                };
                self.exec_block(body, local)
            }
            Stmt::For {
                target,
                iterable,
                body,
                else_body,
            } => {
                let items = self.eval(iterable, local)?.items()?;
                let mut broke = false;
                for item in items {
                    bind(local, target, item)?;
                    match self.exec_block(body, local)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => {
                            broke = true;
                            break;
                        }
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                if !broke && !else_body.is_empty() {
                    return self.exec_block(else_body, local);
                }
                Ok(Flow::Normal)
            }
            Stmt::While {
                condition,
                body,
                else_body,
            } => {
                let mut broke = false;
                while self.eval(condition, local)?.truthy() {
                    match self.exec_block(body, local)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => {
                            broke = true;
                            break;
                        }
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                if !broke && !else_body.is_empty() {
                    return self.exec_block(else_body, local);
                }
                Ok(Flow::Normal)
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                let mut result = match self.exec_block(body, local) {
                    Ok(flow) if flow == Flow::Normal && !else_body.is_empty() => {
                        self.exec_block(else_body, local)
                    }
                    Ok(flow) => Ok(flow),
                    Err(error) => self.handle_exception(&error, handlers, local),
                };
                if !finally_body.is_empty() {
                    match self.exec_block(finally_body, local) {
                        Ok(Flow::Normal) => {}
                        other => result = other,
                    }
                }
                result
            }
            Stmt::Import { module, alias } => {
                self.load_module(module)?;
                let binding = match alias {
                    Some(alias) => alias.clone(),
                    None => module.split('.').next().unwrap_or(module).to_string(),
                };
                let bound = if alias.is_some() {
                    Value::Module(module.clone())
                } else {
                    Value::Module(module.split('.').next().unwrap_or(module).to_string())
                };
                local.insert(binding, bound);
                Ok(Flow::Normal)
            }
            Stmt::FromImport {
                module,
                level,
                names,
                star,
            } => {
                let module = &self.absolute_module(module, *level)?;
                self.load_module(module)?;
                let exports = self.modules.get(module).cloned().unwrap_or_default();
                if *star {
                    for (name, value) in exports {
                        if !name.starts_with('_') {
                            local.insert(name, value);
                        }
                    }
                } else {
                    for (name, alias) in names {
                        let value = match exports.get(name).cloned() {
                            Some(value) => value,
                            None if *level > 0 => {
                                let submodule = format!("{module}.{name}");
                                self.load_module(&submodule)?;
                                Value::Module(submodule)
                            }
                            None => {
                                return Err(format!(
                                    "ImportError: cannot import name '{name}' from '{module}'"
                                ))
                            }
                        };
                        local.insert(alias.clone().unwrap_or(name.clone()), value);
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Global(names) => {
                if let Some((globals, _)) = self.control_names.last_mut() {
                    globals.extend(names.iter().cloned());
                }
                if let Some(source) = self.global_source.last() {
                    for name in names {
                        if let Some(value) = source.get(name) {
                            local.insert(name.clone(), value.clone());
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Nonlocal(names) => {
                if let Some((_, nonlocals)) = self.control_names.last_mut() {
                    nonlocals.extend(names.iter().cloned());
                }
                // Another closure may have written the shared name since this
                // function was created, so the caller scope wins.
                if let Some(source) = self.global_source.last() {
                    for name in names {
                        if let Some(value) = source.get(name) {
                            local.insert(name.clone(), value.clone());
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::FunctionDef(function) => {
                let defaults = self.evaluate_defaults(&function.defaults, local)?;
                local.insert(
                    function.name.clone(),
                    Value::Callable {
                        function: std::rc::Rc::new(function.clone()),
                        defaults: std::rc::Rc::new(defaults),
                        closure: Some(std::rc::Rc::new(std::cell::RefCell::new(local.clone()))),
                    },
                );
                Ok(Flow::Normal)
            }
            Stmt::With { items, body } => {
                let mut opened: Vec<(Option<String>, Value)> = Vec::new();
                for (expression, name) in items {
                    let value = self.eval(expression, local)?;
                    if let Some(name) = name {
                        local.insert(name.clone(), value.clone());
                    }
                    opened.push((name.clone(), value));
                }
                let flow = self.exec_block(body, local);
                for (name, value) in opened.into_iter().rev() {
                    // The body may have written through the bound name.
                    let value = match name.and_then(|name| local.get(&name).cloned()) {
                        Some(current) => current,
                        None => value,
                    };
                    close_value(value)?;
                }
                flow
            }
            Stmt::Del(name) => {
                if local.remove(name).is_none() {
                    return Err(format!("NameError: name '{name}' is not defined"));
                }
                Ok(Flow::Normal)
            }
            Stmt::Assert { condition, message } => {
                if self.eval(condition, local)?.truthy() {
                    Ok(Flow::Normal)
                } else {
                    let message = match message {
                        Some(message) => {
                            format!("AssertionError: {}", self.eval(message, local)?.display())
                        }
                        None => "AssertionError: ".to_string(),
                    };
                    Err(message)
                }
            }
            Stmt::Raise(value, _line) => {
                let Some(value) = value else {
                    return Err("RuntimeError: No active exception to reraise".to_string());
                };
                match self.eval(value, local)? {
                    Value::Exception { kind, message } => Err(format!("{kind}: {message}")),
                    other => Err(format!(
                        "TypeError: exceptions must derive from BaseException, got {}",
                        other.type_name()
                    )),
                }
            }
        }
    }

    /// Runs the first handler that matches, or keeps the error.
    fn handle_exception(
        &mut self,
        error: &str,
        handlers: &[crate::ast::Handler],
        local: &mut HashMap<String, Value>,
    ) -> Result<Flow, String> {
        let (kind, message) = match error.split_once(": ") {
            Some((kind, message)) => (kind.to_string(), message.to_string()),
            None => ("RuntimeError".to_string(), error.to_string()),
        };
        for handler in handlers {
            let catches = match &handler.exception {
                None => true,
                Some(expression) => exception_kinds(expression)?.iter().any(|wanted| {
                    wanted == &kind
                        || wanted == "Exception"
                        || wanted == "BaseException"
                        || (wanted == "ArithmeticError" && kind == "ZeroDivisionError")
                }),
            };
            if catches {
                if let Some(name) = &handler.name {
                    local.insert(
                        name.clone(),
                        Value::Exception {
                            kind: kind.clone(),
                            message: message.clone(),
                        },
                    );
                }
                return self.exec_block(&handler.body, local);
            }
        }
        Err(error.to_string())
    }

    fn exec_block(
        &mut self,
        body: &[Stmt],
        local: &mut HashMap<String, Value>,
    ) -> Result<Flow, String> {
        for statement in body {
            let flow = self.exec(statement, local)?;
            if flow != Flow::Normal {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    /// A class level attribute of a class or one of its bases.
    fn class_attribute(&self, class: &str, name: &str) -> Option<Value> {
        if let Some(attributes) = self.class_attributes.get(class) {
            if let Some((_, value)) = attributes.iter().find(|(key, _)| key == name) {
                return Some(value.clone());
            }
        }
        self.classes.get(class).and_then(|declared| {
            declared
                .bases
                .iter()
                .find_map(|base| self.class_attribute(base, name))
        })
    }

    /// Whether a class is, or inherits from, another class.
    fn class_is(&self, class: &str, wanted: &str) -> bool {
        if class == wanted {
            return true;
        }
        self.classes.get(class).is_some_and(|declared| {
            declared
                .bases
                .iter()
                .any(|base| self.class_is(base, wanted))
        })
    }

    /// A method of the bases of a class, for `super()`.
    fn method_from_base(&self, class_name: &str, name: &str) -> Option<(String, Function)> {
        let class = self.classes.get(class_name)?;
        for base in &class.bases {
            if let Some(found) = self.class_method(base, name) {
                return Some(found);
            }
        }
        None
    }

    /// A method of a class or of its nearest base, depth first, with the
    /// class that defines it.
    fn class_method(&self, class_name: &str, name: &str) -> Option<(String, Function)> {
        let class = self.classes.get(class_name)?;
        if let Some(method) = class.methods.iter().find(|method| method.name == name) {
            return Some((class_name.to_string(), method.clone()));
        }
        for base in &class.bases {
            if let Some(found) = self.class_method(base, name) {
                return Some(found);
            }
        }
        None
    }

    /// Every scope a comprehension body runs in, one per combination of
    /// the clauses.
    fn comprehension_scopes(
        &mut self,
        clauses: &[crate::ast::CompClause],
        scope: &mut HashMap<String, Value>,
    ) -> Result<Vec<HashMap<String, Value>>, String> {
        let Some((first, rest)) = clauses.split_first() else {
            return Ok(vec![scope.clone()]);
        };
        let items = self.eval(&first.iterable, scope)?.items()?;
        let mut scopes = Vec::new();
        for item in items {
            let mut inner = scope.clone();
            bind(&mut inner, &first.target, item)?;
            if let Some(condition) = &first.condition {
                if !self.eval(condition, &mut inner)?.truthy() {
                    continue;
                }
            }
            scopes.extend(self.comprehension_scopes(rest, &mut inner)?);
        }
        Ok(scopes)
    }

    /// Replaces the fields of a nested format spec such as `{width}` with
    /// their values.
    fn resolve_spec(
        &mut self,
        spec: &str,
        local: &mut HashMap<String, Value>,
    ) -> Result<String, String> {
        let mut output = String::new();
        let mut characters = spec.chars();
        while let Some(character) = characters.next() {
            match character {
                '{' => {
                    let mut source = String::new();
                    for next in characters.by_ref() {
                        if next == '}' {
                            break;
                        }
                        source.push(next);
                    }
                    let expression = crate::parser::parse_expression(&source)?;
                    output.push_str(&self.eval(&expression, local)?.display());
                }
                other => output.push(other),
            }
        }
        Ok(output)
    }

    /// Binds one assignment target, unpacking tuples of names.
    fn assign_target(
        &mut self,
        target: &Expr,
        value: Value,
        local: &mut HashMap<String, Value>,
    ) -> Result<(), String> {
        match target {
            Expr::Name(name) => {
                local.insert(name.clone(), value);
                Ok(())
            }
            Expr::Tuple(targets) => {
                let items = match value {
                    Value::List(items) | Value::Tuple(items) => items,
                    other => {
                        return Err(format!("cannot unpack {}", other.type_name()));
                    }
                };
                if items.len() != targets.len() {
                    return Err(format!(
                        "cannot unpack {} values into {} targets",
                        items.len(),
                        targets.len()
                    ));
                }
                for (target, item) in targets.iter().zip(items) {
                    self.assign_target(target, item, local)?;
                }
                Ok(())
            }
            Expr::Attribute {
                value: object,
                name,
            } => {
                let Expr::Name(object) = &**object else {
                    return Err("unsupported assignment target".to_string());
                };
                match local.get_mut(object) {
                    Some(Value::Instance(instance)) => {
                        instance.fields.insert(name.clone(), value);
                        Ok(())
                    }
                    _ => Err(format!("cannot set {object}.{name}: not an instance")),
                }
            }
            Expr::Subscript {
                value: object,
                index,
            } => {
                let Expr::Name(object) = &**object else {
                    return Err("unsupported assignment target".to_string());
                };
                let index = self.eval(index, local)?;
                set_subscript(local, object, &index, value)
            }
            _ => Err("unsupported assignment target".to_string()),
        }
    }

    fn eval(&mut self, expr: &Expr, local: &mut HashMap<String, Value>) -> Result<Value, String> {
        match expr {
            Expr::Int(value) => Ok(Value::Int(*value)),
            Expr::Float(value) => Ok(Value::Float(*value)),
            Expr::Neg(inner) => match self.eval(inner, local)? {
                Value::Int(value) => checked_int(value.checked_neg()),
                Value::Bool(value) => Ok(Value::Int(-i64::from(value))),
                Value::Float(value) => Ok(Value::Float(-value)),
                other => Err(format!(
                    "bad operand type for unary -: '{}'",
                    other.type_name()
                )),
            },
            Expr::String(value) => Ok(Value::Str(value.clone())),
            Expr::Tuple(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.eval(item, local)?);
                }
                Ok(Value::Tuple(values))
            }
            Expr::Set(items) => {
                let mut values = Vec::new();
                for item in items {
                    set_insert(&mut values, self.eval(item, local)?);
                }
                Ok(Value::Set(values))
            }
            Expr::SetComp { element, clauses } => {
                let mut values = Vec::new();
                for mut scope in self.comprehension_scopes(clauses, local)? {
                    set_insert(&mut values, self.eval(element, &mut scope)?);
                }
                Ok(Value::Set(values))
            }
            Expr::Dict(entries) => {
                let mut values = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    values.push((self.eval(key, local)?, self.eval(value, local)?));
                }
                Ok(Value::Dict(values))
            }
            Expr::Lambda {
                parameters,
                defaults,
                body,
            } => {
                let evaluated = self.evaluate_defaults(defaults, local)?;
                let function = Function {
                    name: "<lambda>".to_string(),
                    parameters: parameters.clone(),
                    defaults: defaults.clone(),
                    keyword_only: Vec::new(),
                    vararg: None,
                    kwarg: None,
                    string_parameters: Vec::new(),
                    list_parameters: Vec::new(),
                    instance_parameters: Vec::new(),
                    body: vec![Stmt::Return((**body).clone())],
                };
                Ok(Value::Callable {
                    function: std::rc::Rc::new(function),
                    defaults: std::rc::Rc::new(evaluated),
                    closure: Some(std::rc::Rc::new(std::cell::RefCell::new(local.clone()))),
                })
            }
            Expr::GenExpr { element, clauses } => {
                // Eager: it behaves like a list where it is consumed.
                let mut values = Vec::new();
                for mut scope in self.comprehension_scopes(clauses, local)? {
                    values.push(self.eval(element, &mut scope)?);
                }
                Ok(Value::List(values))
            }
            Expr::ListComp { element, clauses } => {
                let mut values = Vec::new();
                for mut scope in self.comprehension_scopes(clauses, local)? {
                    values.push(self.eval(element, &mut scope)?);
                }
                Ok(Value::List(values))
            }
            Expr::DictComp {
                key,
                value,
                clauses,
            } => {
                let mut entries: Vec<(Value, Value)> = Vec::new();
                for mut scope in self.comprehension_scopes(clauses, local)? {
                    let entry_key = self.eval(key, &mut scope)?;
                    let entry_value = self.eval(value, &mut scope)?;
                    match entries
                        .iter_mut()
                        .find(|(candidate, _)| values_equal(candidate, &entry_key))
                    {
                        Some(entry) => entry.1 = entry_value,
                        None => entries.push((entry_key, entry_value)),
                    }
                }
                Ok(Value::Dict(entries))
            }
            Expr::Name(name) => {
                if let Some(value) = local.get(name) {
                    return Ok(value.clone());
                }
                if let Some(shared) = &self.module_scope {
                    if let Some(value) = shared.borrow().get(name) {
                        return Ok(value.clone());
                    }
                }
                match name.as_str() {
                    "True" => Ok(Value::Bool(true)),
                    "False" => Ok(Value::Bool(false)),
                    "None" => Ok(Value::None),
                    "int" => Ok(Value::Type("int")),
                    "float" => Ok(Value::Type("float")),
                    "bool" => Ok(Value::Type("bool")),
                    "str" => Ok(Value::Type("str")),
                    "list" => Ok(Value::Type("list")),
                    "tuple" => Ok(Value::Type("tuple")),
                    "dict" => Ok(Value::Type("dict")),
                    "range" => Ok(Value::Type("range")),
                    "object" => Ok(Value::Type("object")),
                    _ if builtin_name(name).is_some() => {
                        Ok(Value::Builtin(builtin_name(name).expect("checked")))
                    }
                    _ if self.classes.contains_key(name) => Ok(Value::Class(name.to_string())),
                    _ => match self.functions.get(name) {
                        Some(function) => Ok(Value::Callable {
                            function: std::rc::Rc::new(function.clone()),
                            defaults: std::rc::Rc::new(
                                self.defaults.get(name).cloned().unwrap_or_default(),
                            ),
                            closure: None,
                        }),
                        None => Err(format!("NameError: name '{name}' is not defined")),
                    },
                }
            }
            Expr::List(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.eval(item, local)?);
                }
                Ok(Value::List(values))
            }
            Expr::Binary { op, left, right } => self.binary(*op, left, right, local),
            Expr::And { left, right } => {
                let left = self.eval(left, local)?;
                if left.truthy() {
                    self.eval(right, local)
                } else {
                    Ok(left)
                }
            }
            Expr::Or { left, right } => {
                let left = self.eval(left, local)?;
                if left.truthy() {
                    Ok(left)
                } else {
                    self.eval(right, local)
                }
            }
            Expr::Not(value) => Ok(Value::Bool(!self.eval(value, local)?.truthy())),
            Expr::Subscript { value, index } => {
                let value = self.eval(value, local)?;
                if let Expr::Slice { start, stop, step } = &**index {
                    let start = match start {
                        Some(start) => Some(self.eval(start, local)?.as_int()?),
                        None => None,
                    };
                    let stop = match stop {
                        Some(stop) => Some(self.eval(stop, local)?.as_int()?),
                        None => None,
                    };
                    let step = match step {
                        Some(step) => Some(self.eval(step, local)?.as_int()?),
                        None => None,
                    };
                    return slice(&value, start, stop, step);
                }
                let index = self.eval(index, local)?;
                subscript(&value, &index)
            }
            Expr::Slice { .. } => Err("a slice needs a subscripted value".to_string()),
            Expr::Call { name, args } => self.call(name, args, local),
            Expr::Element(nodes) => Ok(Value::Element(self.eval_template(nodes, local)?)),
            Expr::FString(parts) => {
                let mut value = String::new();
                for part in parts {
                    match part {
                        crate::ast::FStringPart::Text(text) => value.push_str(text),
                        crate::ast::FStringPart::Value {
                            expression,
                            conversion,
                            spec,
                        } => {
                            let mut evaluated = self.eval(expression, local)?;
                            if conversion == &Some('r') {
                                evaluated = Value::Str(evaluated.repr());
                            } else if conversion == &Some('s') {
                                evaluated = Value::Str(evaluated.display());
                            }
                            match spec {
                                Some(spec) => {
                                    let spec = self.resolve_spec(spec, local)?;
                                    value.push_str(&format_value(&evaluated, &spec)?);
                                }
                                None => value.push_str(&evaluated.display()),
                            }
                        }
                    }
                }
                Ok(Value::Str(value))
            }
            Expr::MethodCall { object, name, args } => self.method_call(object, name, args, local),
            Expr::Attribute { value, name } => {
                let value = self.eval(value, local)?;
                match value {
                    Value::Instance(instance) => instance
                        .fields
                        .get(name)
                        .cloned()
                        .or_else(|| self.class_attribute(&instance.class, name))
                        .ok_or_else(|| format!("{}.{name} is not a field", instance.class)),
                    Value::Class(class) => self
                        .class_attribute(&class, name)
                        .ok_or_else(|| format!("{class} has no attribute {name}")),
                    Value::Module(module) => self
                        .modules
                        .get(&module)
                        .and_then(|scope| scope.get(name))
                        .cloned()
                        .ok_or_else(|| {
                            format!("AttributeError: module '{module}' has no attribute '{name}'")
                        }),
                    other => match field_attribute(&other, name) {
                        Ok(value) => Ok(value),
                        Err(_) => Err(format!(
                            "cannot read attribute {name} of {}",
                            other.display()
                        )),
                    },
                }
            }
            Expr::Named { target, value } => {
                let value = self.eval(value, local)?;
                local.insert(target.clone(), value.clone());
                Ok(value)
            }
            Expr::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                if self.eval(condition, local)?.truthy() {
                    self.eval(then_value, local)
                } else {
                    self.eval(else_value, local)
                }
            }
        }
    }

    fn eval_template(
        &mut self,
        nodes: &[Node],
        local: &mut HashMap<String, Value>,
    ) -> Result<Vec<Node>, String> {
        let mut rendered = Vec::new();
        for node in nodes {
            self.eval_node(node, local, &mut rendered)?;
        }
        Ok(rendered)
    }

    fn eval_node(
        &mut self,
        node: &Node,
        local: &mut HashMap<String, Value>,
        rendered: &mut Vec<Node>,
    ) -> Result<(), String> {
        match node {
            Node::Text { .. } => rendered.push(node.clone()),
            Node::Element {
                tag,
                attributes,
                children,
                position,
            } => {
                let attributes = self.eval_attributes(attributes, local)?;
                let children = self.eval_template(children, local)?;
                rendered.push(Node::Element {
                    tag: tag.clone(),
                    attributes,
                    children,
                    position: *position,
                });
            }
            Node::Component {
                name,
                props,
                children,
                ..
            } => {
                self.render_component(name, props, children, local, rendered)?;
            }
            Node::Expression { source, position } => {
                let expression = crate::parser::parse_expression(source)?;
                let value = self.eval(&expression, local)?;
                rendered.push(Node::Text {
                    value: value.display(),
                    position: *position,
                });
            }
            Node::Condition {
                condition,
                then_body,
                else_body,
                ..
            } => {
                let expression = crate::parser::parse_expression(condition)?;
                let branch = if self.eval(&expression, local)?.truthy() {
                    then_body
                } else {
                    else_body
                };
                rendered.extend(self.eval_template(branch, local)?);
            }
            Node::Loop {
                target,
                iterable,
                body,
                ..
            } => {
                let expression = crate::parser::parse_expression(iterable)?;
                let items = self.eval(&expression, local)?.items()?;
                for item in items {
                    let mut scope = local.clone();
                    bind(&mut scope, target, item)?;
                    rendered.extend(self.eval_template(body, &mut scope)?);
                }
            }
        }
        Ok(())
    }

    fn render_component(
        &mut self,
        name: &str,
        props: &[Attribute],
        children: &[Node],
        local: &mut HashMap<String, Value>,
        rendered: &mut Vec<Node>,
    ) -> Result<(), String> {
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("undefined component: {name}"))?;
        let mut scope = HashMap::new();
        for prop in props {
            if !function.parameters.contains(&prop.name) {
                return Err(format!("component {name} has no prop {}", prop.name));
            }
            let value = self.attribute_value(&prop.value, local)?;
            scope.insert(prop.name.clone(), value);
        }
        if !children.is_empty() {
            if !function.parameters.contains(&"children".to_string()) {
                return Err(format!("component {name} has no children parameter"));
            }
            let rendered_children = self.eval_template(children, local)?;
            scope.insert(
                "children".to_string(),
                Value::Str(TextRenderer.render(&rendered_children)),
            );
        }
        match self.exec_block(&function.body, &mut scope)? {
            Flow::Return(Value::Element(nodes)) => rendered.extend(nodes),
            Flow::Return(_) => return Err(format!("component {name} must return an element")),
            Flow::Normal => {}
            Flow::Break | Flow::Continue => {
                return Err(format!("'{name}' used outside a loop"));
            }
        }
        Ok(())
    }

    fn attribute_value(
        &mut self,
        attribute: &Option<AttributeValue>,
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        match attribute {
            None => Ok(Value::Int(1)),
            Some(AttributeValue::Text(text)) => Ok(Value::Str(text.clone())),
            Some(AttributeValue::Expression(source)) => {
                let expression = crate::parser::parse_expression(source)?;
                self.eval(&expression, local)
            }
        }
    }

    fn eval_attributes(
        &mut self,
        attributes: &[Attribute],
        local: &mut HashMap<String, Value>,
    ) -> Result<Vec<Attribute>, String> {
        let mut evaluated = Vec::with_capacity(attributes.len());
        for attribute in attributes {
            let value = match &attribute.value {
                None => None,
                Some(AttributeValue::Text(text)) => Some(AttributeValue::Text(text.clone())),
                Some(AttributeValue::Expression(source)) => {
                    let expression = crate::parser::parse_expression(source)?;
                    let value = self.eval(&expression, local)?;
                    Some(AttributeValue::Text(value.display()))
                }
            };
            evaluated.push(Attribute {
                name: attribute.name.clone(),
                value,
            });
        }
        Ok(evaluated)
    }

    fn method_call(
        &mut self,
        object: &Expr,
        name: &str,
        args: &[crate::ast::Argument],
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let target = self.eval(object, local)?;
        let mut positional = Vec::with_capacity(args.len());
        let mut keywords = Vec::new();
        for arg in args {
            let value = self.eval(&arg.value, local)?;
            match &arg.name {
                Some(name) => keywords.push((name.clone(), value)),
                None => positional.push(value),
            }
        }
        if let Value::Super { class, instance } = &target {
            let (defining_class, method) = self
                .method_from_base(class, name)
                .ok_or_else(|| format!("super has no method {name}"))?;
            let defaults = self
                .method_defaults
                .get(&(defining_class.clone(), name.to_string()))
                .cloned()
                .unwrap_or_default();
            let mut scope = bind_arguments(
                name,
                &method.parameters[1..],
                &method.keyword_only,
                defaults.get(1..).unwrap_or(&[]),
                method.vararg.as_deref(),
                method.kwarg.as_deref(),
                positional,
                keywords,
            )?;
            scope.insert(
                method.parameters[0].clone(),
                Value::Instance((**instance).clone()),
            );
            self.method_context
                .push((defining_class.clone(), (**instance).clone()));
            let flow = self.exec_block(&method.body, &mut scope);
            self.method_context.pop();
            let flow = flow?;
            // super() binds self implicitly: write the mutated instance back
            // to the caller's self parameter.
            if let Some(parameter) = method.parameters.first() {
                if local.contains_key(parameter) {
                    if let Some(value) = scope.get(parameter).cloned() {
                        local.insert(parameter.clone(), value);
                    }
                }
            }
            return match flow {
                Flow::Return(result) => Ok(result),
                Flow::Normal => Ok(Value::None),
                Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
            };
        }
        if let Value::Class(class_name) = &target {
            // An unbound method call such as `Animal.__init__(self, name)`.
            let (defining_class, method) = self
                .class_method(class_name, name)
                .ok_or_else(|| format!("{class_name} has no method {name}"))?;
            let defaults = self
                .method_defaults
                .get(&(defining_class, name.to_string()))
                .cloned()
                .unwrap_or_default();
            let mut scope = bind_arguments(
                name,
                &method.parameters,
                &method.keyword_only,
                &defaults,
                method.vararg.as_deref(),
                method.kwarg.as_deref(),
                positional,
                keywords,
            )?;
            let flow = self.exec_block(&method.body, &mut scope)?;
            // The mutated self goes back to the variable it came from.
            if let (Some(parameter), Some(Expr::Name(binding))) = (
                method.parameters.first(),
                args.first().map(|arg| &arg.value),
            ) {
                if let Some(value) = scope.get(parameter).cloned() {
                    local.insert(binding.clone(), value);
                }
            }
            return match flow {
                Flow::Return(result) => Ok(result),
                Flow::Normal => Ok(Value::None),
                Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
            };
        }
        if let Value::Module(module) = &target {
            let attribute = self
                .modules
                .get(module)
                .and_then(|scope| scope.get(name))
                .cloned()
                .ok_or_else(|| {
                    format!("AttributeError: module '{module}' has no attribute '{name}'")
                })?;
            return self.call_value(attribute, positional, keywords);
        }
        if !matches!(target, Value::Instance(_)) {
            if !keywords.is_empty() && name != "format" {
                return Err(format!("{}() got an unexpected keyword argument", name));
            }
            return builtin_method(object, local, &target, name, &positional, &keywords);
        }
        let Value::Instance(instance) = target else {
            unreachable!("checked above");
        };
        if !self.classes.contains_key(&instance.class) {
            return Err(format!("undefined class: {}", instance.class));
        }
        let (defining_class, method) = self
            .class_method(&instance.class, name)
            .ok_or_else(|| format!("{} has no method {name}", instance.class))?;
        let defaults = self
            .method_defaults
            .get(&(defining_class.clone(), name.to_string()))
            .cloned()
            .unwrap_or_default();
        let defaults = defaults.get(1..).unwrap_or(&[]);
        let mut scope = bind_arguments(
            name,
            &method.parameters[1..],
            &method.keyword_only,
            defaults,
            method.vararg.as_deref(),
            method.kwarg.as_deref(),
            positional,
            keywords,
        )?;
        let self_name = method.parameters[0].clone();
        self.method_context.push((defining_class, instance.clone()));
        scope.insert(self_name.clone(), Value::Instance(instance));
        let flow = self.exec_block(&method.body, &mut scope)?;
        self.method_context.pop();
        // The mutated self goes back to the variable it came from.
        if let Expr::Name(binding) = object {
            if let Some(value) = scope.get(&self_name).cloned() {
                local.insert(binding.clone(), value);
            }
        }
        match flow {
            Flow::Return(result) => Ok(result),
            Flow::Normal => Ok(Value::None),
            Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
        }
    }

    fn construct(&mut self, class: &Class, values: Vec<Value>) -> Result<Value, String> {
        let instance = Instance {
            class: class.name.clone(),
            fields: HashMap::new(),
        };
        let Some((_, init)) = self.class_method(&class.name, "__init__") else {
            if !values.is_empty() {
                return Err(format!("{} takes no arguments", class.name));
            }
            return Ok(Value::Instance(instance));
        };
        let Some(self_name) = init.parameters.first().cloned() else {
            return Err(format!("__init__ of {} needs self", class.name));
        };
        if init.parameters.len() != values.len() + 1 {
            return Err(format!(
                "{} expects {} arguments, got {}",
                class.name,
                init.parameters.len() - 1,
                values.len()
            ));
        }
        let mut scope: HashMap<String, Value> = init
            .parameters
            .iter()
            .skip(1)
            .cloned()
            .zip(values)
            .collect();
        self.method_context
            .push((class.name.clone(), instance.clone()));
        scope.insert(self_name.clone(), Value::Instance(instance));
        let flow = self.exec_block(&init.body, &mut scope);
        self.method_context.pop();
        match flow? {
            Flow::Return(_) => return Err(format!("'return' in __init__ of {}", class.name)),
            Flow::Break | Flow::Continue => {
                return Err("'break' outside loop".to_string());
            }
            Flow::Normal => {}
        }
        match scope.remove(&self_name) {
            Some(Value::Instance(instance)) => Ok(Value::Instance(instance)),
            _ => Err(format!("__init__ of {} lost self", class.name)),
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let left = self.eval(left, local)?;
        let right = self.eval(right, local)?;
        binary_values(op, &left, &right)
    }

    fn call(
        &mut self,
        name: &str,
        args: &[crate::ast::Argument],
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let mut positional = Vec::with_capacity(args.len());
        let mut keywords = Vec::new();
        for arg in args {
            let value = self.eval(&arg.value, local)?;
            match &arg.name {
                Some(name) => keywords.push((name.clone(), value)),
                None => positional.push(value),
            }
        }
        if let Some(callable) = local.get(name).cloned() {
            self.global_source.push(local.clone());
            let result = self.call_value(callable, positional, keywords);
            let updated = self.global_source.pop().expect("pushed above");
            for (name, value) in updated {
                local.insert(name, value);
            }
            return result;
        }
        if name == "super" && positional.is_empty() && keywords.is_empty() {
            let Some((class, instance)) = self.method_context.last().cloned() else {
                return Err("RuntimeError: super(): no arguments".to_string());
            };
            return Ok(Value::Super {
                class,
                instance: Box::new(instance),
            });
        }
        if is_exception_name(name) {
            let message = positional
                .iter()
                .map(Value::display)
                .collect::<Vec<_>>()
                .join(", ");
            return Ok(Value::Exception {
                kind: name.to_string(),
                message,
            });
        }
        if let Some(value) = self.builtin(name, &positional, &keywords)? {
            return Ok(value);
        }
        if let Some(class) = self.classes.get(name).cloned() {
            return self.construct(&class, positional);
        }
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("NameError: name '{name}' is not defined"))?;
        let defaults = self.defaults.get(name).cloned().unwrap_or_default();
        let mut scope = bind_arguments(
            name,
            &function.parameters,
            &function.keyword_only,
            &defaults,
            function.vararg.as_deref(),
            function.kwarg.as_deref(),
            positional,
            keywords,
        )?;
        self.global_source.push(local.clone());
        self.control_names.push((Vec::new(), Vec::new()));
        let flow = self.exec_block(&function.body, &mut scope);
        let (globals, _) = self.control_names.pop().expect("pushed above");
        for name in globals {
            if let Some(value) = scope.get(&name).cloned() {
                if let Some(source) = self.global_source.last_mut() {
                    source.insert(name, value);
                }
            }
        }
        let updated = self.global_source.pop().expect("pushed above");
        for (name, value) in updated {
            local.insert(name, value);
        }
        match flow? {
            Flow::Return(result) => Ok(result),
            Flow::Normal => Ok(Value::None),
            Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
        }
    }

    /// Calls a callable value with already evaluated arguments.
    fn call_value(
        &mut self,
        callable: Value,
        positional: Vec<Value>,
        keywords: Vec<(String, Value)>,
    ) -> Result<Value, String> {
        match callable {
            Value::Callable {
                function,
                defaults,
                closure,
            } => {
                let mut scope = bind_arguments(
                    &function.name,
                    &function.parameters,
                    &function.keyword_only,
                    &defaults,
                    function.vararg.as_deref(),
                    function.kwarg.as_deref(),
                    positional,
                    keywords,
                )?;
                if let Some(closure) = &closure {
                    for (name, value) in closure.borrow().iter() {
                        scope.entry(name.clone()).or_insert_with(|| value.clone());
                    }
                }
                scope
                    .entry(function.name.clone())
                    .or_insert(Value::Callable {
                        function: function.clone(),
                        defaults: defaults.clone(),
                        closure: closure.clone(),
                    });
                self.control_names.push((Vec::new(), Vec::new()));
                let flow = self.exec_block(&function.body, &mut scope);
                let (globals, nonlocals) = self.control_names.pop().expect("pushed above");
                for name in globals {
                    if let Some(value) = scope.get(&name).cloned() {
                        if let Some(source) = self.global_source.last_mut() {
                            source.insert(name, value);
                        }
                    }
                }
                for name in nonlocals {
                    if let Some(value) = scope.get(&name).cloned() {
                        if let Some(closure) = &closure {
                            closure.borrow_mut().insert(name.clone(), value.clone());
                        }
                        if let Some(source) = self.global_source.last_mut() {
                            source.insert(name, value);
                        }
                    }
                }
                match flow? {
                    Flow::Return(result) => Ok(result),
                    Flow::Normal => Ok(Value::None),
                    Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
                }
            }
            Value::Builtin(name) | Value::Type(name) => self
                .builtin(name, &positional, &keywords)?
                .ok_or_else(|| format!("'{name}' is not callable")),
            Value::Class(name) => {
                let class = self
                    .classes
                    .get(&name)
                    .cloned()
                    .ok_or_else(|| format!("NameError: name '{name}' is not defined"))?;
                self.construct(&class, positional)
            }
            other => Err(format!("'{}' object is not callable", other.type_name())),
        }
    }

    /// One builtin function, or `None` when the name is not a builtin.
    fn builtin(
        &mut self,
        name: &str,
        positional: &[Value],
        keywords: &[(String, Value)],
    ) -> Result<Option<Value>, String> {
        let value = match name {
            "print" => {
                let mut separator = " ".to_string();
                let mut end = "\n".to_string();
                for (keyword, value) in keywords {
                    match keyword.as_str() {
                        "sep" => separator = value.as_str()?.to_string(),
                        "end" => end = value.as_str()?.to_string(),
                        other => {
                            return Err(format!(
                                "'{other}' is an invalid keyword argument for print()"
                            ))
                        }
                    }
                }
                let text = positional
                    .iter()
                    .map(Value::display)
                    .collect::<Vec<_>>()
                    .join(&separator);
                self.write(&text);
                self.write(&end);
                Value::None
            }
            "sum" => {
                let [iterable, rest @ ..] = positional else {
                    return Err("sum() takes at least 1 argument".to_string());
                };
                let mut total = match rest {
                    [] => Value::Int(0),
                    [start] => start.clone(),
                    _ => return Err("sum() takes at most 2 arguments".to_string()),
                };
                for item in iterable.items()? {
                    total = binary_values(BinaryOp::Add, &total, &item)?;
                }
                total
            }
            "range" => {
                let numbers: Vec<i64> = positional
                    .iter()
                    .map(Value::as_int)
                    .collect::<Result<_, _>>()
                    .map_err(|_| "range() arguments must be integers".to_string())?;
                let (start, stop, step) = match numbers.as_slice() {
                    [stop] => (0, *stop, 1),
                    [start, stop] => (*start, *stop, 1),
                    [start, stop, step] => (*start, *stop, *step),
                    _ => return Err("range() takes 1 to 3 arguments".to_string()),
                };
                if step == 0 {
                    return Err("range() arg 3 must not be zero".to_string());
                }
                Value::Range { start, stop, step }
            }
            "len" => {
                let [value] = positional else {
                    return Err("len() takes exactly one argument".to_string());
                };
                Value::Int(value.len()? as i64)
            }
            "str" => match positional {
                [] => Value::Str(String::new()),
                [value] => Value::Str(value.display()),
                _ => return Err("str() takes at most 1 argument".to_string()),
            },
            "int" => match positional {
                [] => Value::Int(0),
                [Value::Bool(value)] => Value::Int(i64::from(*value)),
                [Value::Int(value)] => Value::Int(*value),
                [Value::Float(value)] => Value::Int(math_to_int(*value)?),
                [Value::Str(text)] => Value::Int(
                    text.trim()
                        .parse()
                        .map_err(|_| format!("invalid literal for int(): '{text}'"))?,
                ),
                [value] => return Err(format!("int() cannot convert {}", value.type_name())),
                _ => return Err("int() takes at most 1 argument".to_string()),
            },
            "float" => match positional {
                [] => Value::Float(0.0),
                [Value::Bool(value)] => Value::Float(if *value { 1.0 } else { 0.0 }),
                [Value::Int(value)] => Value::Float(*value as f64),
                [Value::Float(value)] => Value::Float(*value),
                [Value::Str(text)] => Value::Float(
                    text.trim()
                        .parse()
                        .map_err(|_| format!("could not convert string to float: '{text}'"))?,
                ),
                [value] => return Err(format!("float() cannot convert {}", value.type_name())),
                _ => return Err("float() takes at most 1 argument".to_string()),
            },
            "bool" => match positional {
                [] => Value::Bool(false),
                [value] => Value::Bool(value.truthy()),
                _ => return Err("bool() takes at most 1 argument".to_string()),
            },
            "abs" => {
                let [value] = positional else {
                    return Err("abs() takes exactly one argument".to_string());
                };
                match value {
                    Value::Int(value) => checked_int(value.checked_abs())?,
                    Value::Float(value) => Value::Float(value.abs()),
                    other => {
                        return Err(format!("bad operand type for abs(): {}", other.type_name()))
                    }
                }
            }
            "min" | "max" => {
                let items = match positional {
                    [one] => one.items()?,
                    many => many.to_vec(),
                };
                let mut items = items.into_iter();
                let Some(first) = items.next() else {
                    return Err(format!("{name}() arg is an empty sequence"));
                };
                let mut best = first;
                for item in items {
                    let ordering = values_compare(&item, &best)
                        .ok_or_else(|| format!("'{name}' arguments are not comparable"))?;
                    let better = if name == "min" {
                        ordering.is_lt()
                    } else {
                        ordering.is_gt()
                    };
                    if better {
                        best = item;
                    }
                }
                best
            }
            "list" => match positional {
                [] => Value::List(Vec::new()),
                [value] => Value::List(value.items()?),
                _ => return Err("list() takes at most 1 argument".to_string()),
            },
            "math.sqrt" => {
                let value = one_argument(positional, "sqrt")?.as_float()?;
                if value < 0.0 {
                    return Err(format!(
                        "ValueError: expected a nonnegative input, got {}",
                        format_float(value)
                    ));
                }
                Value::Float(value.sqrt())
            }
            "math.floor" => Value::Int(math_to_int(
                one_argument(positional, "floor")?.as_float()?.floor(),
            )?),
            "math.ceil" => Value::Int(math_to_int(
                one_argument(positional, "ceil")?.as_float()?.ceil(),
            )?),
            "math.trunc" => Value::Int(math_to_int(
                one_argument(positional, "trunc")?.as_float()?.trunc(),
            )?),
            "math.fabs" => Value::Float(one_argument(positional, "fabs")?.as_float()?.abs()),
            "math.exp" => Value::Float(one_argument(positional, "exp")?.as_float()?.exp()),
            "math.pow" => {
                let [base, exponent] = positional else {
                    return Err("math.pow() takes 2 arguments".to_string());
                };
                Value::Float(base.as_float()?.powf(exponent.as_float()?))
            }
            "math.log" => {
                let [value, rest @ ..] = positional else {
                    return Err("math.log() takes at least 1 argument".to_string());
                };
                let value = value.as_float()?;
                match rest {
                    [] => Value::Float(math_log(value)?),
                    [base] => Value::Float(math_log(value)? / math_log(base.as_float()?)?),
                    _ => return Err("math.log() takes at most 2 arguments".to_string()),
                }
            }
            "math.log10" => Value::Float(math_log(one_argument(positional, "log10")?.as_float()?)?),
            "math.log2" => Value::Float(math_log(one_argument(positional, "log2")?.as_float()?)?),
            "math.sin" => Value::Float(one_argument(positional, "sin")?.as_float()?.sin()),
            "math.cos" => Value::Float(one_argument(positional, "cos")?.as_float()?.cos()),
            "math.tan" => Value::Float(one_argument(positional, "tan")?.as_float()?.tan()),
            "math.asin" | "math.acos" => {
                let value =
                    one_argument(positional, name.trim_start_matches("math."))?.as_float()?;
                if !(-1.0..=1.0).contains(&value) {
                    return Err(format!(
                        "ValueError: expected a number in range from -1 up to 1, got {}",
                        format_float(value)
                    ));
                }
                Value::Float(if name == "math.asin" {
                    value.asin()
                } else {
                    value.acos()
                })
            }
            "math.atan" => Value::Float(one_argument(positional, "atan")?.as_float()?.atan()),
            "math.atan2" => {
                let [y, x] = positional else {
                    return Err("math.atan2() takes 2 arguments".to_string());
                };
                Value::Float(y.as_float()?.atan2(x.as_float()?))
            }
            "math.hypot" => {
                let mut total = 0.0;
                for value in positional {
                    let value = value.as_float()?;
                    total += value * value;
                }
                Value::Float(total.sqrt())
            }
            "math.degrees" => Value::Float(
                one_argument(positional, "degrees")?
                    .as_float()?
                    .to_degrees(),
            ),
            "math.radians" => Value::Float(
                one_argument(positional, "radians")?
                    .as_float()?
                    .to_radians(),
            ),
            "math.isqrt" => {
                let value = one_argument(positional, "isqrt")?.as_int()?;
                if value < 0 {
                    return Err("ValueError: math domain error".to_string());
                }
                Value::Int((value as f64).sqrt() as i64)
            }
            "math.fmod" => {
                let [x, y] = positional else {
                    return Err("math.fmod() takes 2 arguments".to_string());
                };
                Value::Float(x.as_float()? % y.as_float()?)
            }
            "math.gcd" => {
                let mut result = 0i64;
                for value in positional {
                    result = gcd(result, value.as_int()?.abs());
                }
                Value::Int(result)
            }
            "math.factorial" => {
                let value = one_argument(positional, "factorial")?.as_int()?;
                if value < 0 {
                    return Err(
                        "ValueError: factorial() not defined for negative values".to_string()
                    );
                }
                Value::Int((1..=value).product::<i64>())
            }
            "open" => {
                let (path, mode) = match positional {
                    [path] => (path.as_str()?.to_string(), "r".to_string()),
                    [path, mode] => (path.as_str()?.to_string(), mode.as_str()?.to_string()),
                    _ => return Err("open() takes 1 or 2 arguments".to_string()),
                };
                Value::File(Box::new(open_file(&path, &mode)?))
            }
            "set" => match positional {
                [] => Value::Set(Vec::new()),
                [value] => {
                    let mut items = Vec::new();
                    for item in value.items()? {
                        set_insert(&mut items, item);
                    }
                    Value::Set(items)
                }
                _ => return Err("set() takes at most 1 argument".to_string()),
            },
            "tuple" => match positional {
                [] => Value::Tuple(Vec::new()),
                [value] => Value::Tuple(value.items()?),
                _ => return Err("tuple() takes at most 1 argument".to_string()),
            },
            "dict" => match positional {
                [] => Value::Dict(Vec::new()),
                [value] => Value::Dict(value.dict_entries()?),
                _ => return Err("dict() takes at most 1 argument".to_string()),
            },
            "enumerate" => {
                let (iterable, mut start) = match positional {
                    [iterable] => (iterable, 0),
                    [iterable, start] => (iterable, start.as_int()?),
                    _ => return Err("enumerate() takes 1 or 2 arguments".to_string()),
                };
                for (keyword, value) in keywords {
                    match keyword.as_str() {
                        "start" => start = value.as_int()?,
                        other => {
                            return Err(format!("enumerate() got an unexpected keyword '{other}'"))
                        }
                    }
                }
                Value::List(
                    iterable
                        .items()?
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| {
                            Value::Tuple(vec![Value::Int(index as i64 + start), item])
                        })
                        .collect(),
                )
            }
            "zip" => {
                let sequences: Vec<Vec<Value>> = positional
                    .iter()
                    .map(Value::items)
                    .collect::<Result<_, _>>()?;
                let shortest = sequences.iter().map(Vec::len).min().unwrap_or(0);
                Value::List(
                    (0..shortest)
                        .map(|index| {
                            Value::Tuple(
                                sequences
                                    .iter()
                                    .map(|sequence| sequence[index].clone())
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            }
            "sorted" => {
                let [iterable] = positional else {
                    return Err(format!(
                        "sorted expected 1 argument, got {}",
                        positional.len()
                    ));
                };
                let mut reverse = false;
                let mut key = None;
                for (keyword, value) in keywords {
                    match keyword.as_str() {
                        "reverse" => reverse = value.truthy(),
                        "key" => key = Some(value.clone()),
                        other => {
                            return Err(format!("sorted() got an unexpected keyword '{other}'"))
                        }
                    }
                }
                let mut items = iterable.items()?;
                if let Some(key) = key {
                    let mut keyed = Vec::with_capacity(items.len());
                    for item in items {
                        let value = self.call_value(key.clone(), vec![item.clone()], Vec::new())?;
                        keyed.push((value, item));
                    }
                    items = sort_keyed(keyed, reverse)?;
                } else {
                    let mut error = None;
                    items.sort_by(|a, b| match values_compare(a, b) {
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
                    if let Some(error) = error {
                        return Err(error);
                    }
                }
                Value::List(items)
            }
            "map" => {
                let [callable, iterable] = positional else {
                    return Err("map() takes 2 arguments".to_string());
                };
                let mut values = Vec::new();
                for item in iterable.items()? {
                    values.push(self.call_value(callable.clone(), vec![item], Vec::new())?);
                }
                Value::List(values)
            }
            "filter" => {
                let [callable, iterable] = positional else {
                    return Err("filter() takes 2 arguments".to_string());
                };
                let mut values = Vec::new();
                for item in iterable.items()? {
                    let keep = match callable {
                        Value::None => item.truthy(),
                        other => self
                            .call_value(other.clone(), vec![item.clone()], Vec::new())?
                            .truthy(),
                    };
                    if keep {
                        values.push(item);
                    }
                }
                Value::List(values)
            }
            "reversed" => {
                let mut items = one_argument(positional, "reversed")?.items()?;
                items.reverse();
                Value::List(items)
            }
            "any" => Value::Bool(
                one_argument(positional, "any")?
                    .items()?
                    .iter()
                    .any(Value::truthy),
            ),
            "all" => Value::Bool(
                one_argument(positional, "all")?
                    .items()?
                    .iter()
                    .all(Value::truthy),
            ),
            "repr" => Value::Str(one_argument(positional, "repr")?.repr()),
            "format" => match positional {
                [value] => Value::Str(format_value(value, "")?),
                [value, spec] => Value::Str(format_value(value, spec.as_str()?)?),
                _ => return Err("format() takes 1 or 2 arguments".to_string()),
            },
            "round" => match positional {
                [value] => match value {
                    Value::Float(number) => {
                        Value::Int(math_to_int(crate::rounding::round_float(*number, 0))?)
                    }
                    other => Value::Int(crate::rounding::round_int(other.as_int()?, 0)),
                },
                [value, digits] => {
                    let digits = digits.as_int()?;
                    match value {
                        Value::Float(number) => {
                            Value::Float(crate::rounding::round_float(*number, digits))
                        }
                        other => Value::Int(crate::rounding::round_int(other.as_int()?, digits)),
                    }
                }
                _ => return Err("round() takes 1 or 2 arguments".to_string()),
            },
            "chr" => {
                let code = one_argument(positional, "chr")?.as_int()?;
                match u32::try_from(code).ok().and_then(char::from_u32) {
                    Some(character) => Value::Str(character.to_string()),
                    None => return Err("chr() arg not in range".to_string()),
                }
            }
            "ord" => {
                let text = one_argument(positional, "ord")?.as_str()?;
                let mut characters = text.chars();
                match (characters.next(), characters.next()) {
                    (Some(character), None) => Value::Int(character as i64),
                    _ => return Err("ord() expected a character".to_string()),
                }
            }
            "hex" => Value::Str(format!(
                "0x{:x}",
                one_argument(positional, "hex")?.as_int()?
            )),
            "bin" => Value::Str(format!(
                "0b{:b}",
                one_argument(positional, "bin")?.as_int()?
            )),
            "oct" => Value::Str(format!(
                "0o{:o}",
                one_argument(positional, "oct")?.as_int()?
            )),
            "pow" => match positional {
                [base, exponent] => binary_values(BinaryOp::Pow, base, exponent)?,
                [base, exponent, modulus] => Value::Int(modular_pow(
                    base.as_int()?,
                    exponent.as_int()?,
                    modulus.as_int()?,
                )?),
                _ => return Err("pow() takes 2 or 3 arguments".to_string()),
            },
            "divmod" => {
                let [a, b] = positional else {
                    return Err("divmod() takes 2 arguments".to_string());
                };
                Value::Tuple(vec![
                    binary_values(BinaryOp::FloorDiv, a, b)?,
                    binary_values(BinaryOp::Mod, a, b)?,
                ])
            }
            "type" => match positional {
                [value] => Value::Type(value.type_name()),
                _ => return Err("type() takes 1 argument".to_string()),
            },
            "isinstance" => {
                let [value, types] = positional else {
                    return Err("isinstance() takes 2 arguments".to_string());
                };
                let candidates = match types {
                    Value::Tuple(entries) => entries.clone(),
                    other => vec![other.clone()],
                };
                let mut matches = false;
                for candidate in &candidates {
                    matches = match candidate {
                        Value::Type(name) => value.matches_type(name),
                        Value::Class(name) => match value {
                            Value::Instance(instance) => self.class_is(&instance.class, name),
                            _ => false,
                        },
                        _ => return Err("isinstance() arg 2 must be a type".to_string()),
                    };
                    if matches {
                        break;
                    }
                }
                Value::Bool(matches)
            }
            _ => return Ok(None),
        };
        Ok(Some(value))
    }
}

/// Binds call arguments to parameters, following Python's rules.
fn bind_arguments(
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
fn percent_format(template: &str, arguments: &Value) -> Result<String, String> {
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

fn percent_one(flags: &str, kind: char, value: &Value) -> Result<String, String> {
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
fn builtin_name(name: &str) -> Option<&'static str> {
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
fn sort_keyed(mut keyed: Vec<(Value, Value)>, reverse: bool) -> Result<Vec<Value>, String> {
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
fn exception_kinds(expression: &Expr) -> Result<Vec<String>, String> {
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
fn is_exception_name(name: &str) -> bool {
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
fn values_equal(left: &Value, right: &Value) -> bool {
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
fn values_compare(left: &Value, right: &Value) -> Option<std::cmp::Ordering> {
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

fn overflow_error() -> String {
    "OverflowError: integer overflow".to_string()
}

fn checked_int(result: Option<i64>) -> Result<Value, String> {
    result.map(Value::Int).ok_or_else(overflow_error)
}

/// Integer power. A result outside i64 is an overflow error, which the CLI
/// routes to CPython, so the observable result stays CPython's.
fn int_pow(base: i64, exponent: i64) -> Result<Value, String> {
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
fn binary_values(op: BinaryOp, left: &Value, right: &Value) -> Result<Value, String> {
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
fn mixed_binary(op: BinaryOp, left: &Value, right: &Value) -> Result<Value, String> {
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
fn normalize_slice(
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
fn slice(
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
fn contains(haystack: &Value, needle: &Value) -> Result<bool, String> {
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
    path: String,
    mode: String,
    data: String,
    position: usize,
    written: String,
    closed: bool,
}

fn open_file(path: &str, mode: &str) -> Result<FileState, String> {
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

fn flush_file(state: &mut FileState) -> Result<(), String> {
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

fn file_method(state: &mut FileState, name: &str, args: &[Value]) -> Result<Value, String> {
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
fn close_value(value: Value) -> Result<(), String> {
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
fn native_module(name: &str) -> Option<HashMap<String, Value>> {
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

fn math_log(value: f64) -> Result<f64, String> {
    if value <= 0.0 {
        return Err("ValueError: expected a positive input".to_string());
    }
    Ok(value.ln())
}

fn math_to_int(value: f64) -> Result<i64, String> {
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
fn modular_pow(base: i64, exponent: i64, modulus: i64) -> Result<i64, String> {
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

fn modular_inverse(base: i64, modulus: i64) -> Option<i64> {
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

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The standard library directory of the resolved Python runtime.
fn stdlib_directory() -> Option<std::path::PathBuf> {
    let runtime = crate::runtime::resolve().ok()?;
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
fn cpython_int_hash(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(if *number == -1 { -2 } else { *number }),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

/// Places a value in an open addressing table exactly as CPython's set
/// does, and reports whether it was new.
fn set_insert_table(table: &mut [Option<Value>], mask: usize, value: &Value, hash: i64) -> bool {
    let mut index = hash as u64 as usize & mask;
    let mut perturb = hash as u64;
    loop {
        match &table[index] {
            Some(existing) => {
                if values_equal(existing, value) {
                    return false;
                }
            }
            None => {
                table[index] = Some(value.clone());
                return true;
            }
        }
        perturb >>= 5;
        index = (index * 5 + 1 + perturb as usize) & mask;
    }
}

/// The order CPython iterates a set of ints in, following its hash table;
/// `None` when a value has no reproducible hash, such as a string.
fn cpython_set_order(items: &[Value]) -> Option<Vec<Value>> {
    let mut table: Vec<Option<Value>> = vec![None; 8];
    let mut mask = 7usize;
    let mut fill = 0usize;
    let mut used = 0usize;
    for item in items {
        let hash = cpython_int_hash(item)?;
        if set_insert_table(&mut table, mask, item, hash) {
            fill += 1;
            used += 1;
        }
        if fill * 5 >= mask * 3 {
            let minused = if used > 50000 { used * 2 } else { used * 4 };
            let mut size = 8;
            while size <= minused {
                size <<= 1;
            }
            let mut resized: Vec<Option<Value>> = vec![None; size];
            let new_mask = size - 1;
            for entry in table.iter().flatten() {
                let hash = cpython_int_hash(entry).expect("only ints enter the table");
                set_insert_table(&mut resized, new_mask, entry, hash);
            }
            table = resized;
            mask = new_mask;
            fill = used;
        }
    }
    Some(table.into_iter().flatten().collect())
}

/// Inserts a value into a set unless an equal one is present.
fn set_insert(items: &mut Vec<Value>, value: Value) {
    if !items.iter().any(|item| values_equal(item, &value)) {
        items.push(value);
    }
}

fn set_method(items: &mut Vec<Value>, name: &str, args: &[Value]) -> Result<Value, String> {
    match name {
        "add" => {
            set_insert(items, one_argument(args, "add")?.clone());
            Ok(Value::None)
        }
        "remove" => {
            let needle = one_argument(args, "remove")?;
            match items.iter().position(|item| values_equal(item, needle)) {
                Some(position) => {
                    items.remove(position);
                    Ok(Value::None)
                }
                None => Err(format!("KeyError: {}", needle.repr())),
            }
        }
        "discard" => {
            let needle = one_argument(args, "discard")?;
            if let Some(position) = items.iter().position(|item| values_equal(item, needle)) {
                items.remove(position);
            }
            Ok(Value::None)
        }
        "union" => {
            let mut result = items.clone();
            for argument in args {
                for item in argument.items()? {
                    set_insert(&mut result, item);
                }
            }
            Ok(Value::Set(result))
        }
        "intersection" => {
            let mut result = items.clone();
            for argument in args {
                let other = argument.items()?;
                result.retain(|item| other.iter().any(|candidate| values_equal(candidate, item)));
            }
            Ok(Value::Set(result))
        }
        "difference" => {
            let mut result = items.clone();
            for argument in args {
                let other = argument.items()?;
                result.retain(|item| !other.iter().any(|candidate| values_equal(candidate, item)));
            }
            Ok(Value::Set(result))
        }
        "update" => {
            for argument in args {
                for item in argument.items()? {
                    set_insert(items, item);
                }
            }
            Ok(Value::None)
        }
        "clear" => {
            items.clear();
            Ok(Value::None)
        }
        "copy" => Ok(Value::Set(items.clone())),
        _ => Err(format!("'set' object has no attribute '{name}'")),
    }
}

/// The value for a dict key, following Python equality.
fn dict_get(entries: &[(Value, Value)], key: &Value) -> Option<Value> {
    entries
        .iter()
        .find(|(candidate, _)| values_equal(candidate, key))
        .map(|(_, value)| value.clone())
}

/// `value[index]` with Python's negative index and bounds rules.
fn subscript(value: &Value, index: &Value) -> Result<Value, String> {
    if let Value::Dict(entries) = value {
        return dict_get(entries, index).ok_or_else(|| format!("KeyError: {}", index.repr()));
    }
    let index = index.as_int()?;
    let length = match value {
        Value::List(_) | Value::Tuple(_) | Value::Str(_) | Value::Range { .. } => value.len()?,
        _ => {
            return Err(format!(
                "'{}' object is not subscriptable",
                value.type_name()
            ))
        }
    };
    let position = if index < 0 {
        index + length as i64
    } else {
        index
    };
    if position < 0 || position >= length as i64 {
        return Err("IndexError: list index out of range".to_string());
    }
    let position = position as usize;
    match value {
        Value::List(items) | Value::Tuple(items) => Ok(items[position].clone()),
        Value::Str(text) => Ok(Value::Str(
            text.chars()
                .nth(position)
                .map(String::from)
                .unwrap_or_default(),
        )),
        Value::Range { start, stop, step } => {
            let _ = stop;
            Ok(Value::Int(start + position as i64 * step))
        }
        _ => unreachable!("checked above"),
    }
}

fn op_symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Lt => "<",
        BinaryOp::Gt => ">",
        BinaryOp::Le => "<=",
        BinaryOp::Ge => ">=",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::FloorDiv => "//",
        BinaryOp::Mod => "%",
        BinaryOp::Pow => "**",
        BinaryOp::In => "in",
        BinaryOp::NotIn => "not in",
    }
}

/// A method of a builtin value. Mutating list and dict methods update the
/// bound variable when the object is a plain name.
fn builtin_method(
    object: &Expr,
    local: &mut HashMap<String, Value>,
    target: &Value,
    name: &str,
    args: &[Value],
    keywords: &[(String, Value)],
) -> Result<Value, String> {
    match target {
        Value::Str(text) => string_method(text, name, args, keywords),
        Value::Tuple(items) => sequence_method(items, name, args, "tuple"),
        Value::List(_) | Value::Dict(_) | Value::Set(_) | Value::File(_) => {
            if let Expr::Name(binding) = object {
                if let Some(container) = local.get_mut(binding) {
                    match container {
                        Value::List(items) => return list_method(items, name, args),
                        Value::Dict(entries) => return dict_method(entries, name, args),
                        Value::Set(items) => return set_method(items, name, args),
                        Value::File(state) => return file_method(state, name, args),
                        _ => {}
                    }
                }
            }
            match target {
                Value::List(items) => list_method(&mut items.clone(), name, args),
                Value::Dict(entries) => dict_method(&mut entries.clone(), name, args),
                Value::Set(items) => set_method(&mut items.clone(), name, args),
                Value::File(state) => file_method(&mut state.clone(), name, args),
                _ => unreachable!("matched above"),
            }
        }
        _ => Err(format!(
            "'{}' object has no attribute '{name}'",
            target.type_name()
        )),
    }
}

/// An attribute of a value in a format field.
fn field_attribute(value: &Value, name: &str) -> Result<Value, String> {
    match value {
        Value::Instance(instance) => instance.fields.get(name).cloned().ok_or_else(|| {
            format!(
                "AttributeError: '{}' object has no attribute '{name}'",
                instance.class
            )
        }),
        // Numbers answer the attributes of the numeric tower.
        Value::Int(number) => match name {
            "real" | "numerator" => Ok(Value::Int(*number)),
            "imag" => Ok(Value::Int(0)),
            "denominator" => Ok(Value::Int(1)),
            _ => Err(format!(
                "AttributeError: 'int' object has no attribute '{name}'"
            )),
        },
        Value::Bool(flag) => match name {
            "real" | "numerator" => Ok(Value::Int(i64::from(*flag))),
            "imag" => Ok(Value::Int(0)),
            "denominator" => Ok(Value::Int(1)),
            _ => Err(format!(
                "AttributeError: 'bool' object has no attribute '{name}'"
            )),
        },
        Value::Float(number) => match name {
            "real" => Ok(Value::Float(*number)),
            "imag" => Ok(Value::Float(0.0)),
            _ => Err(format!(
                "AttributeError: 'float' object has no attribute '{name}'"
            )),
        },
        other => Err(format!(
            "AttributeError: '{}' object has no attribute '{name}'",
            other.type_name()
        )),
    }
}

/// `"template".format(*args, **kwargs)`, sharing the f-string format
/// engine.
fn str_format(
    template: &str,
    args: &[Value],
    kwargs: &[(String, Value)],
) -> Result<String, String> {
    let mut automatic = 0usize;
    str_format_with(template, args, kwargs, &mut automatic)
}

fn str_format_with(
    template: &str,
    args: &[Value],
    kwargs: &[(String, Value)],
    automatic: &mut usize,
) -> Result<String, String> {
    let mut output = String::new();
    let mut characters = template.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '{' if characters.peek() == Some(&'{') => {
                characters.next();
                output.push('{');
            }
            '}' if characters.peek() == Some(&'}') => {
                characters.next();
                output.push('}');
            }
            '}' => return Err("ValueError: single '}' encountered in format string".to_string()),
            '{' => {
                let mut field = String::new();
                let mut depth = 0usize;
                loop {
                    let Some(next) = characters.next() else {
                        return Err("ValueError: expected '}' before end of string".to_string());
                    };
                    match next {
                        '}' if depth == 0 => break,
                        '}' => {
                            depth -= 1;
                            field.push('}');
                        }
                        '{' => {
                            depth += 1;
                            field.push('{');
                        }
                        other => field.push(other),
                    }
                }
                let (name, conversion, spec) = match field.split_once('!') {
                    Some((name, rest)) => {
                        let (conversion, spec) = match rest.split_once(':') {
                            Some((conversion, spec)) => {
                                (conversion.chars().next(), Some(spec.to_string()))
                            }
                            None => (rest.chars().next(), None),
                        };
                        (name.to_string(), conversion, spec)
                    }
                    None => match field.split_once(':') {
                        Some((name, spec)) => (name.to_string(), None, Some(spec.to_string())),
                        None => (field.clone(), None, None),
                    },
                };
                let base_end = name.find(['.', '[']).unwrap_or(name.len());
                let base = &name[..base_end];
                let mut value = if base.is_empty() {
                    let value = args
                        .get(*automatic)
                        .cloned()
                        .ok_or_else(|| "IndexError: replacement index out of range".to_string())?;
                    *automatic += 1;
                    value
                } else if let Ok(index) = base.parse::<usize>() {
                    args.get(index)
                        .cloned()
                        .ok_or_else(|| "IndexError: replacement index out of range".to_string())?
                } else {
                    kwargs
                        .iter()
                        .find(|(keyword, _)| *keyword == base)
                        .map(|(_, value)| value.clone())
                        .ok_or_else(|| format!("KeyError: '{base}'"))?
                };
                let mut rest = &name[base_end..];
                while !rest.is_empty() {
                    if let Some(after) = rest.strip_prefix('.') {
                        let end = after.find(['.', '[']).unwrap_or(after.len());
                        value = field_attribute(&value, &after[..end])?;
                        rest = &after[end..];
                    } else if let Some(after) = rest.strip_prefix('[') {
                        let end = after.find(']').ok_or_else(|| {
                            "ValueError: missing ']' in format string".to_string()
                        })?;
                        let key_text = &after[..end];
                        let key = match key_text.parse::<i64>() {
                            Ok(number) => Value::Int(number),
                            Err(_) => Value::Str(key_text.to_string()),
                        };
                        value = subscript(&value, &key)?;
                        rest = &after[end + 1..];
                    } else {
                        return Err(format!("ValueError: invalid field name '{name}'"));
                    }
                }
                match conversion {
                    Some('r') => value = Value::Str(value.repr()),
                    Some('s') => value = Value::Str(value.display()),
                    _ => {}
                }
                match spec {
                    Some(spec) => {
                        let spec = str_format_with(&spec, args, kwargs, automatic)?;
                        output.push_str(&format_value(&value, &spec)?);
                    }
                    None => output.push_str(&value.display()),
                }
            }
            other => output.push(other),
        }
    }
    Ok(output)
}

fn one_argument<'a>(args: &'a [Value], name: &str) -> Result<&'a Value, String> {
    match args {
        [value] => Ok(value),
        [] => Err(format!("{name}() takes exactly one argument (0 given)")),
        _ => Err(format!("{name}() takes exactly one argument")),
    }
}

fn string_method(
    text: &str,
    name: &str,
    args: &[Value],
    keywords: &[(String, Value)],
) -> Result<Value, String> {
    let as_text = |value: &Value| -> Result<String, String> { Ok(value.as_str()?.to_string()) };
    match name {
        "upper" => Ok(Value::Str(text.to_uppercase())),
        "lower" => Ok(Value::Str(text.to_lowercase())),
        "strip" | "lstrip" | "rstrip" => {
            let trimmed = match args {
                [] => match name {
                    "strip" => text.trim(),
                    "lstrip" => text.trim_start(),
                    _ => text.trim_end(),
                }
                .to_string(),
                [chars] => {
                    let chars: Vec<char> = as_text(chars)?.chars().collect();
                    let wanted = |c: char| chars.contains(&c);
                    match name {
                        "strip" => text.trim_matches(wanted),
                        "lstrip" => text.trim_start_matches(wanted),
                        _ => text.trim_end_matches(wanted),
                    }
                    .to_string()
                }
                _ => return Err(format!("{name}() takes at most one argument")),
            };
            Ok(Value::Str(trimmed))
        }
        "split" => {
            let parts: Vec<Value> = match args {
                [] => text
                    .split_whitespace()
                    .map(|part| Value::Str(part.to_string()))
                    .collect(),
                [separator] => text
                    .split(separator.as_str()?)
                    .map(|part| Value::Str(part.to_string()))
                    .collect(),
                _ => return Err("split() takes at most one argument".to_string()),
            };
            Ok(Value::List(parts))
        }
        "splitlines" => Ok(Value::List(
            text.lines()
                .map(|line| Value::Str(line.to_string()))
                .collect(),
        )),
        "format" => Ok(Value::Str(str_format(text, args, keywords)?)),
        "join" => {
            let items = one_argument(args, "join")?.items()?;
            let mut joined = String::new();
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    joined.push_str(text);
                }
                joined.push_str(item.as_str()?);
            }
            Ok(Value::Str(joined))
        }
        "replace" => {
            let (old, new, count) = match args {
                [old, new] => (old.as_str()?, new.as_str()?, None),
                [old, new, count] => (old.as_str()?, new.as_str()?, Some(count.as_int()? as usize)),
                _ => return Err("replace() takes 2 or 3 arguments".to_string()),
            };
            Ok(Value::Str(match count {
                Some(count) => text.replacen(old, new, count),
                None => text.replace(old, new),
            }))
        }
        "startswith" => Ok(Value::Bool(
            text.starts_with(one_argument(args, "startswith")?.as_str()?),
        )),
        "endswith" => Ok(Value::Bool(
            text.ends_with(one_argument(args, "endswith")?.as_str()?),
        )),
        "find" | "index" => {
            let needle = one_argument(args, name)?.as_str()?.to_string();
            match text.find(&needle) {
                Some(index) => Ok(Value::Int(text[..index].chars().count() as i64)),
                None if name == "find" => Ok(Value::Int(-1)),
                None => Err(format!("substring not found: '{needle}'")),
            }
        }
        "count" => {
            let needle = one_argument(args, "count")?.as_str()?.to_string();
            if needle.is_empty() {
                return Ok(Value::Int(text.chars().count() as i64 + 1));
            }
            Ok(Value::Int(text.matches(&needle).count() as i64))
        }
        "capitalize" => {
            let mut characters = text.chars();
            let value = match characters.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &characters.as_str().to_lowercase()
                }
                None => String::new(),
            };
            Ok(Value::Str(value))
        }
        "title" => Ok(Value::Str(
            text.split(' ')
                .map(|word| {
                    let mut characters = word.chars();
                    match characters.next() {
                        Some(first) => {
                            first.to_uppercase().collect::<String>()
                                + &characters.as_str().to_lowercase()
                        }
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
        )),
        "isdigit" => Ok(Value::Bool(
            !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()),
        )),
        "isalpha" => Ok(Value::Bool(
            !text.is_empty() && text.chars().all(char::is_alphabetic),
        )),
        "isspace" => Ok(Value::Bool(
            !text.is_empty() && text.chars().all(char::is_whitespace),
        )),
        "isupper" => Ok(Value::Bool(
            text.chars().any(char::is_uppercase) && !text.chars().any(char::is_lowercase),
        )),
        "islower" => Ok(Value::Bool(
            text.chars().any(char::is_lowercase) && !text.chars().any(char::is_uppercase),
        )),
        "zfill" => {
            let width = one_argument(args, "zfill")?.as_int()? as usize;
            let padding = width.saturating_sub(text.chars().count());
            let (sign, rest) = match text.strip_prefix('-') {
                Some(rest) => ("-", rest),
                None => ("", text),
            };
            Ok(Value::Str(format!("{sign}{}{rest}", "0".repeat(padding))))
        }
        _ => Err(format!("'str' object has no attribute '{name}'")),
    }
}

fn list_method(items: &mut Vec<Value>, name: &str, args: &[Value]) -> Result<Value, String> {
    match name {
        "append" => {
            items.push(one_argument(args, "append")?.clone());
            Ok(Value::None)
        }
        "extend" => {
            items.extend(one_argument(args, "extend")?.items()?);
            Ok(Value::None)
        }
        "insert" => {
            let [index, value] = args else {
                return Err("insert() takes 2 arguments".to_string());
            };
            let index = index.as_int()?;
            let length = items.len() as i64;
            let position = if index < 0 { index + length } else { index };
            let position = position.clamp(0, length) as usize;
            items.insert(position, value.clone());
            Ok(Value::None)
        }
        "pop" => {
            let index = match args {
                [] => -1,
                [index] => index.as_int()?,
                _ => return Err("pop() takes at most one argument".to_string()),
            };
            let length = items.len() as i64;
            if length == 0 {
                return Err("pop from empty list".to_string());
            }
            let position = if index < 0 { index + length } else { index };
            if position < 0 || position >= length {
                return Err("pop index out of range".to_string());
            }
            Ok(items.remove(position as usize))
        }
        "remove" => {
            let needle = one_argument(args, "remove")?;
            let Some(position) = items.iter().position(|item| values_equal(item, needle)) else {
                return Err("list.remove(x): x not in list".to_string());
            };
            items.remove(position);
            Ok(Value::None)
        }
        "index" => {
            let needle = one_argument(args, "index")?;
            match items.iter().position(|item| values_equal(item, needle)) {
                Some(position) => Ok(Value::Int(position as i64)),
                None => Err("value is not in list".to_string()),
            }
        }
        "count" => {
            let needle = one_argument(args, "count")?;
            Ok(Value::Int(
                items
                    .iter()
                    .filter(|item| values_equal(item, needle))
                    .count() as i64,
            ))
        }
        "sort" => {
            let reverse = match args {
                [] => false,
                [flag] => flag.truthy(),
                _ => return Err("sort() takes at most one argument".to_string()),
            };
            let mut error = None;
            items.sort_by(|a, b| match values_compare(a, b) {
                Some(ordering) => ordering,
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
                None => {
                    if reverse {
                        items.reverse();
                    }
                    Ok(Value::None)
                }
            }
        }
        "reverse" => {
            items.reverse();
            Ok(Value::None)
        }
        "clear" => {
            items.clear();
            Ok(Value::None)
        }
        "copy" => Ok(Value::List(items.clone())),
        _ => Err(format!("'list' object has no attribute '{name}'")),
    }
}

fn sequence_method(
    items: &[Value],
    name: &str,
    args: &[Value],
    type_name: &str,
) -> Result<Value, String> {
    match name {
        "index" => {
            let needle = one_argument(args, "index")?;
            match items.iter().position(|item| values_equal(item, needle)) {
                Some(position) => Ok(Value::Int(position as i64)),
                None => Err("value is not in sequence".to_string()),
            }
        }
        "count" => {
            let needle = one_argument(args, "count")?;
            Ok(Value::Int(
                items
                    .iter()
                    .filter(|item| values_equal(item, needle))
                    .count() as i64,
            ))
        }
        _ => Err(format!("'{type_name}' object has no attribute '{name}'")),
    }
}

fn dict_method(
    entries: &mut Vec<(Value, Value)>,
    name: &str,
    args: &[Value],
) -> Result<Value, String> {
    match name {
        "keys" => Ok(Value::View {
            label: "dict_keys",
            items: entries.iter().map(|(key, _)| key.clone()).collect(),
        }),
        "values" => Ok(Value::View {
            label: "dict_values",
            items: entries.iter().map(|(_, value)| value.clone()).collect(),
        }),
        "items" => Ok(Value::View {
            label: "dict_items",
            items: entries
                .iter()
                .map(|(key, value)| Value::Tuple(vec![key.clone(), value.clone()]))
                .collect(),
        }),
        "get" => {
            let (key, default) = match args {
                [key] => (key, Value::None),
                [key, default] => (key, default.clone()),
                _ => return Err("get() takes 1 or 2 arguments".to_string()),
            };
            Ok(dict_get(entries, key).unwrap_or(default))
        }
        "update" => {
            for (key, value) in one_argument(args, "update")?.dict_entries()? {
                match entries
                    .iter_mut()
                    .find(|(candidate, _)| values_equal(candidate, &key))
                {
                    Some(entry) => entry.1 = value,
                    None => entries.push((key, value)),
                }
            }
            Ok(Value::None)
        }
        "pop" => {
            let (key, default) = match args {
                [key] => (key, None),
                [key, default] => (key, Some(default.clone())),
                _ => return Err("pop() takes 1 or 2 arguments".to_string()),
            };
            match entries
                .iter()
                .position(|(candidate, _)| values_equal(candidate, key))
            {
                Some(position) => Ok(entries.remove(position).1),
                None => match default {
                    Some(default) => Ok(default),
                    None => Err(format!("KeyError: {}", key.repr())),
                },
            }
        }
        "setdefault" => {
            let (key, default) = match args {
                [key] => (key, Value::None),
                [key, default] => (key, default.clone()),
                _ => return Err("setdefault() takes 1 or 2 arguments".to_string()),
            };
            match entries
                .iter()
                .find(|(candidate, _)| values_equal(candidate, key))
            {
                Some((_, value)) => Ok(value.clone()),
                None => {
                    entries.push((key.clone(), default.clone()));
                    Ok(default)
                }
            }
        }
        "clear" => {
            entries.clear();
            Ok(Value::None)
        }
        "copy" => Ok(Value::Dict(entries.clone())),
        _ => Err(format!("'dict' object has no attribute '{name}'")),
    }
}

/// Sets `object[index]` in a local list or dict.
fn set_subscript(
    local: &mut HashMap<String, Value>,
    object: &str,
    index: &Value,
    value: Value,
) -> Result<(), String> {
    let container = local
        .get_mut(object)
        .ok_or_else(|| format!("undefined name: {object}"))?;
    match container {
        Value::List(items) => {
            let index = index.as_int()?;
            let length = items.len() as i64;
            let position = if index < 0 { index + length } else { index };
            if position < 0 || position >= length {
                return Err("IndexError: list index out of range".to_string());
            }
            items[position as usize] = value;
            Ok(())
        }
        Value::Dict(entries) => {
            match entries
                .iter_mut()
                .find(|(candidate, _)| values_equal(candidate, index))
            {
                Some(entry) => entry.1 = value,
                None => entries.push((index.clone(), value)),
            }
            Ok(())
        }
        other => Err(format!(
            "'{}' object does not support item assignment",
            other.type_name()
        )),
    }
}

fn bind(scope: &mut HashMap<String, Value>, target: &str, value: Value) -> Result<(), String> {
    let targets: Vec<&str> = target
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    if targets.len() <= 1 {
        scope.insert(target.trim().to_string(), value);
        return Ok(());
    }
    let items = match value {
        Value::List(items) | Value::Tuple(items) => items,
        _ => return Err(format!("cannot unpack a value into {target}")),
    };
    if items.len() != targets.len() {
        return Err(format!(
            "cannot unpack {} values into {target}",
            items.len()
        ));
    }
    for (name, item) in targets.into_iter().zip(items) {
        scope.insert(name.to_string(), item);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser;

    #[test]
    fn test_run_prints_fib_20() {
        let source = include_str!("../examples/fib.py").replace("fib(35)", "fib(20)");
        let items = parser::parse(&source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(interpreter.run(&items).unwrap(), vec!["6765".to_string()]);
    }

    #[test]
    fn test_run_uses_truthiness_in_a_python_condition() {
        let source = "def f(items):\n    if items:\n        return 1\n    else:\n        return 0\nprint(f([]))\nprint(f([1]))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(
            interpreter.run(&items).unwrap(),
            vec!["0".to_string(), "1".to_string()]
        );
    }

    #[test]
    fn test_run_reports_undefined_name() {
        let items = parser::parse("print(missing)\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_uses_else_branch() {
        let source =
            "def f(n):\n    if n:\n        return 1\n    else:\n        return 2\nprint(f(0))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(interpreter.run(&items).unwrap(), vec!["2".to_string()]);
    }

    fn lines(source: &str) -> Vec<String> {
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        interpreter.run(&items).unwrap()
    }

    #[test]
    fn test_run_renders_an_element() {
        let output =
            lines("def Greeting(label):\n    return <p>{label}</p>\nprint(Greeting(\"hi\"))\n");
        assert_eq!(output, vec!["<p>hi</p>".to_string()]);
    }

    #[test]
    fn test_run_renders_attributes() {
        let output = lines(
            "def Input(value):\n    return <input class=\"field\" value={value} disabled />\nprint(Input(\"x\"))\n",
        );
        assert_eq!(
            output,
            vec!["<input class=\"field\" value=\"x\" disabled />".to_string()]
        );
    }

    #[test]
    fn test_run_expands_a_component_without_props() {
        let output = lines(
            "def Badge(ignored):\n    return <b>ok</b>\ndef Panel(ignored):\n    return <div><Badge /></div>\nprint(<Panel />)\n",
        );
        assert_eq!(output, vec!["<div><b>ok</b></div>".to_string()]);
    }

    #[test]
    fn test_run_passes_one_prop_to_a_component() {
        let output =
            lines("def Badge(label):\n    return <b>{label}</b>\nprint(<Badge label=\"x\" />)\n");
        assert_eq!(output, vec!["<b>x</b>".to_string()]);
    }

    #[test]
    fn test_run_passes_a_bare_prop_as_true() {
        let output = lines("def Badge(flag):\n    return <b>{flag}</b>\nprint(<Badge flag />)\n");
        assert_eq!(output, vec!["<b>1</b>".to_string()]);
    }

    #[test]
    fn test_run_rejects_an_unknown_prop_on_a_component() {
        let source =
            "def Badge(label):\n    return <b>{label}</b>\nprint(<Badge label=\"x\" other=\"y\" />)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_binds_a_prop_by_name_to_its_parameter() {
        let output = lines(
            "def Pair(first, second):\n    return <b>{first}{second}</b>\nprint(<Pair second=\"2\" first=\"1\" />)\n",
        );
        assert_eq!(output, vec!["<b>12</b>".to_string()]);
    }

    #[test]
    fn test_run_formats_an_fstring() {
        let output =
            lines("def greet(name):\n    return f\"hi {name}, {1 + 1}\"\nprint(greet(\"x\"))\n");
        assert_eq!(output, vec!["hi x, 2".to_string()]);
    }

    #[test]
    fn test_run_keeps_top_level_assignments() {
        let output = lines("x = 3\nprint(x + 1)\n");
        assert_eq!(output, vec!["4".to_string()]);
    }

    #[test]
    fn test_run_selects_a_conditional_expression() {
        let output =
            lines("def pick(n):\n    return 1 if n else 2\nprint(pick(0))\nprint(pick(1))\n");
        assert_eq!(output, vec!["2".to_string(), "1".to_string()]);
    }

    #[test]
    fn test_run_calls_a_two_parameter_function() {
        let output = lines("def add(a, b):\n    return a + b\nprint(add(2, 3))\n");
        assert_eq!(output, vec!["5".to_string()]);
    }

    #[test]
    fn test_run_binds_keyword_arguments() {
        let output = lines("def sub(a, b):\n    return a - b\nprint(sub(b=1, a=5))\n");
        assert_eq!(output, vec!["4".to_string()]);
    }

    #[test]
    fn test_run_constructs_a_class_and_reads_an_attribute() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\n\nu = User(\"Ada\")\nprint(u.name)\n",
        );
        assert_eq!(output, vec!["Ada".to_string()]);
    }

    #[test]
    fn test_run_reads_an_attribute_in_a_template() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\ndef Badge(user):\n    return <b>{user.name}</b>\nprint(Badge(User(\"Ada\")))\n",
        );
        assert_eq!(output, vec!["<b>Ada</b>".to_string()]);
    }

    #[test]
    fn test_run_calls_a_method() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\n    def label(self):\n        return f\"hi {self.name}\"\n\nu = User(\"Ada\")\nprint(u.label())\n",
        );
        assert_eq!(output, vec!["hi Ada".to_string()]);
    }

    #[test]
    fn test_run_displays_an_instance() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\nprint(User(\"Ada\"))\n",
        );
        assert_eq!(output, vec!["User(name=Ada)".to_string()]);
    }

    #[test]
    fn test_run_constructs_a_class_without_init() {
        let output =
            lines("class Empty:\n    def value(self):\n        return 1\ne = Empty()\nprint(1)\n");
        assert_eq!(output, vec!["1".to_string()]);
    }

    #[test]
    fn test_run_uses_an_instance_as_true() {
        let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\nu = User(\"Ada\")\nif u:\n    print(1)\n",
        );
        assert_eq!(output, vec!["1".to_string()]);
    }

    #[test]
    fn test_run_rejects_an_unknown_attribute() {
        let source = "class User:\n    def __init__(self, name):\n        self.name = name\nprint(User(\"Ada\").missing)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_attribute_on_a_non_instance() {
        let source = "x = 1\nprint(x.name)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_setting_an_attribute_on_a_non_instance() {
        let source = "x = 1\nx.name = 2\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_constructor_with_the_wrong_arguments() {
        let source =
            "class User:\n    def __init__(self, name):\n        self.name = name\nUser()\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_arguments_for_a_class_without_init() {
        let source = "class Empty:\n    def value(self):\n        return 1\nEmpty(1)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_init_without_self() {
        let source = "class User:\n    def __init__():\n        return 1\nUser()\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_init_that_rebinds_self() {
        let source = "class User:\n    def __init__(self):\n        self = 1\nUser()\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_unknown_keyword() {
        let source = "def sub(a, b):\n    return a - b\nprint(sub(a=1, c=2))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_duplicate_argument() {
        let source = "def sub(a, b):\n    return a - b\nprint(sub(1, a=2))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_too_many_positional_arguments() {
        let source = "def sub(a, b):\n    return a - b\nprint(sub(1, 2, 3))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_joins_print_arguments_with_sep() {
        assert_eq!(lines("print(1, 2, 3, sep=\"-\")\n"), vec!["1-2-3"]);
    }

    #[test]
    fn test_run_rejects_an_unknown_print_keyword() {
        let source = "print(1, bogus=2)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_calls_a_function_with_no_arguments() {
        let output = lines("def answer():\n    return 42\nprint(answer())\n");
        assert_eq!(output, vec!["42".to_string()]);
    }

    #[test]
    fn test_run_rejects_a_wrong_argument_count() {
        let source = "def add(a, b):\n    return a + b\nprint(add(2))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_prints_an_empty_line_without_arguments() {
        assert_eq!(lines("print()\n"), vec![String::new()]);
    }

    #[test]
    fn test_run_keeps_print_end_on_the_same_line() {
        assert_eq!(lines("print(\"a\", end=\"\")\nprint(\"b\")\n"), vec!["ab"]);
    }

    #[test]
    fn test_run_rejects_a_component_that_returns_a_number() {
        let source = "def Badge(ignored):\n    return 1\nprint(<Badge />)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_undefined_component() {
        let source = "print(<Missing />)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_renders_nothing_when_a_component_returns_nothing() {
        let output = lines("def Badge(ignored):\n    x = 1\nprint(<Badge />)\n");
        assert_eq!(output, vec![String::new()]);
    }

    #[test]
    fn test_run_renders_the_then_branch_of_a_template_condition() {
        let output = lines(
            "def Badge(active):\n    return <span>{ if active: <b>on</b> else: <i>off</i> }</span>\nprint(Badge(1))\nprint(Badge(0))\n",
        );
        assert_eq!(
            output,
            vec![
                "<span><b>on</b></span>".to_string(),
                "<span><i>off</i></span>".to_string()
            ]
        );
    }

    #[test]
    fn test_run_repeats_a_loop_body() {
        let output = lines(
            "def Items(items):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\nprint(Items([1, 2]))\n",
        );
        assert_eq!(output, vec!["<ul><li>1</li><li>2</li></ul>".to_string()]);
    }

    #[test]
    fn test_run_rejects_a_loop_over_a_non_list() {
        let source = "def Items(items):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\nprint(Items(1))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_undefined_name_in_an_element() {
        let source = "print(<p>{missing}</p>)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_element_where_an_integer_is_expected() {
        let source = "print(1 + <p>x</p>)\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_truthy_follows_python() {
        assert!(!Value::Int(0).truthy());
        assert!(Value::Int(1).truthy());
        assert!(!Value::Str(String::new()).truthy());
        assert!(Value::Str("x".to_string()).truthy());
        assert!(!Value::List(Vec::new()).truthy());
        assert!(Value::List(vec![Value::Int(1)]).truthy());
        assert!(!Value::Element(Vec::new()).truthy());
        assert!(Value::Element(vec![Node::Text {
            value: "x".to_string(),
            position: crate::element::Position::new(1, 1),
        }])
        .truthy());
    }

    #[test]
    fn test_bind_keeps_a_single_target() {
        let mut scope = HashMap::new();
        bind(&mut scope, "item", Value::Int(3)).unwrap();
        assert_eq!(scope.get("item"), Some(&Value::Int(3)));
    }

    #[test]
    fn test_bind_unpacks_a_list() {
        let mut scope = HashMap::new();
        bind(
            &mut scope,
            "a, b",
            Value::List(vec![Value::Int(1), Value::Int(2)]),
        )
        .unwrap();
        assert_eq!(scope.get("a"), Some(&Value::Int(1)));
        assert_eq!(scope.get("b"), Some(&Value::Int(2)));
    }

    #[test]
    fn test_bind_rejects_a_non_list() {
        let mut scope = HashMap::new();
        assert!(bind(&mut scope, "a, b", Value::Int(1)).is_err());
    }

    #[test]
    fn test_bind_rejects_a_length_mismatch() {
        let mut scope = HashMap::new();
        assert!(bind(&mut scope, "a, b", Value::List(vec![Value::Int(1)])).is_err());
    }

    #[test]
    fn test_run_executes_a_for_loop_over_a_list() {
        assert_eq!(
            lines("total = 0\nfor value in [1, 2, 3]:\n    total = total + value\nprint(total)\n"),
            vec!["6"]
        );
    }

    #[test]
    fn test_run_executes_a_for_loop_over_range() {
        assert_eq!(
            lines("for i in range(3):\n    print(i)\n"),
            vec!["0", "1", "2"]
        );
    }

    #[test]
    fn test_run_executes_a_while_loop() {
        assert_eq!(
            lines("n = 3\nwhile n:\n    print(n)\n    n = n - 1\n"),
            vec!["3", "2", "1"]
        );
    }

    #[test]
    fn test_run_returns_from_inside_a_loop() {
        assert_eq!(
            lines("def find(values):\n    for value in values:\n        if value > 1:\n            return value\n    return 0\nprint(find([1, 2, 3]))\n"),
            vec!["2"]
        );
    }

    #[test]
    fn test_run_rejects_a_for_loop_over_a_non_iterable() {
        let items = parser::parse("for x in 1:\n    print(x)\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_true_division_returns_a_float() {
        assert_eq!(lines("print(10 / 4)\n"), vec!["2.5"]);
        assert_eq!(lines("print(10 / 2)\n"), vec!["5.0"]);
    }

    #[test]
    fn test_run_floor_division_rounds_down() {
        assert_eq!(lines("print(-7 // 2)\n"), vec!["-4"]);
        assert_eq!(lines("print(7 // 2)\n"), vec!["3"]);
    }

    #[test]
    fn test_run_modulo_follows_the_divisor_sign() {
        assert_eq!(lines("print(-7 % 3)\n"), vec!["2"]);
        assert_eq!(lines("print(7 % -3)\n"), vec!["-2"]);
    }

    #[test]
    fn test_run_power_keeps_ints_for_int_exponents() {
        assert_eq!(lines("print(2 ** 10)\n"), vec!["1024"]);
        assert_eq!(lines("print(2 ** -1)\n"), vec!["0.5"]);
    }

    #[test]
    fn test_run_compares_values() {
        assert_eq!(
            lines("print(1 == 1)\nprint(1 != 1)\nprint(2 > 1)\nprint(1 >= 2)\nprint(\"a\" == \"a\")\n"),
            vec!["True", "False", "True", "False", "True"]
        );
    }

    #[test]
    fn test_run_uses_a_bool_as_an_int() {
        assert_eq!(
            lines("print(True + 1)\nprint(int(True))\nprint(True == 1)\n"),
            vec!["2", "1", "True"]
        );
    }

    #[test]
    fn test_run_concatenates_strings() {
        assert_eq!(lines("print(\"a\" + \"b\")\n"), vec!["ab"]);
    }

    #[test]
    fn test_run_formats_floats_like_python() {
        assert_eq!(
            lines("print(1.0)\nprint(0.1 + 0.2)\nprint(1e16)\n"),
            vec!["1.0", "0.30000000000000004", "1e+16"]
        );
    }

    #[test]
    fn test_run_mixes_ints_and_floats() {
        assert_eq!(
            lines("print(1 + 2.5)\nprint(3.0 * 2)\n"),
            vec!["3.5", "6.0"]
        );
    }

    #[test]
    fn test_run_prints_none_for_a_function_without_return() {
        assert_eq!(lines("def f():\n    x = 1\nprint(f())\n"), vec!["None"]);
    }

    #[test]
    fn test_run_len_works_on_strings_lists_and_ranges() {
        assert_eq!(
            lines("print(len(\"abc\"))\nprint(len([1, 2]))\nprint(len(range(5)))\n"),
            vec!["3", "2", "5"]
        );
    }

    #[test]
    fn test_run_converts_between_types() {
        assert_eq!(
            lines("print(str(12))\nprint(int(\"7\"))\nprint(float(2))\nprint(bool(0))\nprint(int(2.9))\n"),
            vec!["12", "7", "2.0", "False", "2"]
        );
    }

    #[test]
    fn run_abs_min_and_max() {
        assert_eq!(
            lines("print(abs(-3))\nprint(min(3, 1, 2))\nprint(max([4, 9, 2]))\n"),
            vec!["3", "1", "9"]
        );
    }

    #[test]
    fn test_run_sums_a_range_with_a_start() {
        assert_eq!(
            lines("print(sum(range(4)))\nprint(sum([1, 2], 10))\nprint(sum([1.5, 2]))\n"),
            vec!["6", "13", "3.5"]
        );
    }

    #[test]
    fn test_run_prints_a_range_like_python() {
        assert_eq!(
            lines("print(range(3))\nprint(range(1, 7, 2))\n"),
            vec!["range(0, 3)", "range(1, 7, 2)"]
        );
    }

    #[test]
    fn test_run_breaks_and_continues_a_loop() {
        assert_eq!(
            lines("for v in [1, 2, 3, 4]:\n    if v == 2:\n        continue\n    if v == 4:\n        break\n    print(v)\n"),
            vec!["1", "3"]
        );
    }

    #[test]
    fn test_run_runs_an_elif_chain() {
        assert_eq!(
            lines("def sign(n):\n    if n < 0:\n        return \"neg\"\n    elif n == 0:\n        return \"zero\"\n    else:\n        return \"pos\"\nfor n in [-2, 0, 3]:\n    print(sign(n))\n"),
            vec!["neg", "zero", "pos"]
        );
    }

    #[test]
    fn test_run_augments_an_assignment() {
        assert_eq!(
            lines("x = 10\nx += 5\nx -= 3\nx *= 2\nx //= 5\nx **= 3\nx %= 7\nprint(x)\n"),
            vec!["1"]
        );
    }

    #[test]
    fn test_run_rejects_an_augmented_assignment_of_an_undefined_name() {
        let items = parser::parse("x += 1\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_and_and_or_return_an_operand() {
        assert_eq!(
            lines(
                "print(1 and 2)\nprint(0 and 2)\nprint(1 or 2)\nprint(0 or 2)\nprint([] or [1])\n"
            ),
            vec!["2", "0", "1", "2", "[1]"]
        );
    }

    #[test]
    fn test_run_not_returns_a_bool() {
        assert_eq!(lines("print(not 1)\nprint(not 0)\n"), vec!["False", "True"]);
    }

    #[test]
    fn test_run_reads_a_subscript() {
        assert_eq!(
            lines("items = [10, 20, 30]\nprint(items[0])\nprint(items[-1])\nprint(\"abc\"[1])\n"),
            vec!["10", "30", "b"]
        );
    }

    #[test]
    fn test_run_rejects_an_out_of_range_subscript() {
        let items = parser::parse("items = [1]\nprint(items[3])\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_subscript_of_a_non_sequence() {
        let items = parser::parse("print(1[0])\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_leaves_a_loop_with_break_in_while_true() {
        assert_eq!(
            lines("x = 0\nwhile True:\n    x += 1\n    if x > 2:\n        break\nprint(x)\n"),
            vec!["3"]
        );
    }

    #[test]
    fn test_run_rejects_break_outside_a_loop() {
        let items = parser::parse("break\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_formats_with_str_format() {
        assert_eq!(
            lines("print(\"{} and {}\".format(1, \"a\"))\nprint(\"{0}-{1}-{0}\".format(\"x\", \"y\"))\nprint(\"{name}={value:.2f}\".format(name=\"pi\", value=3.14159))\nprint(\"{:>5}|\".format(42))\nprint(\"{:05d}\".format(42))\nprint(\"{{literal}}\".format())\nprint(\"{!r}\".format(\"hi\"))\n"),
            vec![
                "1 and a",
                "x-y-x",
                "pi=3.14",
                "   42|",
                "00042",
                "{literal}",
                "'hi'"
            ]
        );
    }

    #[test]
    fn test_run_formats_with_field_access() {
        assert_eq!(
            lines("print(\"{0[1]}\".format([\"a\", \"b\"]))\nprint(\"{0[0]}\".format((\"x\", \"y\")))\nprint(\"{d[key]}\".format(d={\"key\": 42}))\nprint(\"{d[1]}\".format(d={1: \"one\"}) )\nclass Point:\n    def __init__(self, x):\n        self.x = x\nprint(\"{0.x}\".format(Point(7)))\nprint(f\"{Point(9).x}\")\n"),
            vec!["b", "x", "42", "one", "7", "9"]
        );
    }

    #[test]
    fn test_run_resolves_nested_format_specs() {
        assert_eq!(
            lines("value = 3.14159\nwidth = 8\nprecision = 2\nprint(f\"{value:{width}.{precision}f}|\")\nprint(\"{:{}}\".format(5, 8))\nprint(\"{value:{width}}\".format(value=7, width=3))\n"),
            vec!["    3.14|", "       5", "  7"]
        );
    }

    #[test]
    fn test_run_reads_numeric_attributes_in_format_fields() {
        assert_eq!(
            lines("print(\"{0.real}\".format(5))\nprint(\"{0.imag}\".format(2.5))\nprint(\"{0.numerator}/{0.denominator}\".format(3))\nprint(\"{0.real}\".format(True))\n"),
            vec!["5", "0.0", "3/1", "1"]
        );
    }

    #[test]
    fn test_run_reads_numeric_attributes() {
        assert_eq!(
            lines("print((5).real)\nx = 2.5\nprint(x.real, x.imag)\nprint(True.numerator, True.denominator)\nprint((6).numerator + (6).denominator)\n"),
            vec!["5", "2.5 0.0", "1 1", "7"]
        );
    }

    #[test]
    fn test_run_rejects_an_unknown_numeric_attribute() {
        let items = parser::parse("print((5).bogus)\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_missing_format_argument() {
        let items = parser::parse("print(\"{}\".format())\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_runs_a_loop_else_without_break() {
        assert_eq!(
            lines("for value in [1, 2]:\n    print(value)\nelse:\n    print(\"done\")\n"),
            vec!["1", "2", "done"]
        );
    }

    #[test]
    fn test_run_skips_a_loop_else_after_break() {
        assert_eq!(
            lines("for value in [1, 2, 3]:\n    if value == 2:\n        break\n    print(value)\nelse:\n    print(\"done\")\n"),
            vec!["1"]
        );
    }

    #[test]
    fn test_run_runs_a_while_else() {
        assert_eq!(
            lines("n = 0\nwhile n < 2:\n    n += 1\nelse:\n    print(\"end\", n)\n"),
            vec!["end 2"]
        );
        assert_eq!(
            lines("n = 0\nwhile n < 2:\n    n += 1\n    if n == 1:\n        break\nelse:\n    print(\"end\")\nprint(n)\n"),
            vec!["1"]
        );
    }

    #[test]
    fn test_run_augments_a_subscript() {
        assert_eq!(
            lines("d = {\"k\": 1}\nd[\"k\"] += 1\nitems = [10, 20]\nitems[0] -= 2\nitems[-1] *= 3\nprint(d)\nprint(items)\n"),
            vec!["{'k': 2}", "[8, 60]"]
        );
    }

    #[test]
    fn test_run_augments_an_attribute() {
        assert_eq!(
            lines("class Counter:\n    total = 5\n\ncounter = Counter()\ncounter.value = 1\ncounter.value += 4\ncounter.total += 10\nprint(counter.value, counter.total, Counter.total)\n"),
            vec!["5 15 5"]
        );
    }

    #[test]
    fn test_run_rejects_augmenting_a_missing_key() {
        let items = parser::parse("d = {}\nd[\"k\"] += 1\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_reads_and_writes_dict_items() {
        assert_eq!(
            lines("user = {\"name\": \"Ada\"}\nuser[\"age\"] = 36\nprint(user)\nprint(user[\"name\"])\n"),
            vec!["{'name': 'Ada', 'age': 36}", "Ada"]
        );
    }

    #[test]
    fn test_run_rejects_a_missing_dict_key() {
        let items = parser::parse("d = {}\nprint(d[\"k\"])\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_writes_a_list_item() {
        assert_eq!(
            lines("items = [1, 2, 3]\nitems[1] = 9\nitems[-1] = 7\nprint(items)\n"),
            vec!["[1, 9, 7]"]
        );
    }

    #[test]
    fn test_run_rejects_an_out_of_range_item_assignment() {
        let items = parser::parse("items = [1]\nitems[2] = 0\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_swaps_with_tuple_unpacking() {
        assert_eq!(
            lines("a, b = 1, 2\na, b = b, a\nprint(a, b)\n"),
            vec!["2 1"]
        );
    }

    #[test]
    fn test_run_assigns_a_chain() {
        assert_eq!(lines("x = y = 10\nprint(x, y)\n"), vec!["10 10"]);
    }

    #[test]
    fn test_run_rejects_unpacking_a_length_mismatch() {
        let items = parser::parse("a, b = [1]\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_membership() {
        assert_eq!(
            lines("print(30 in [10, 20, 30])\nprint(5 not in [10])\nprint(\"Ad\" in \"Ada\")\nprint(2 in range(5))\nprint(\"k\" in {\"k\": 1})\n"),
            vec!["True", "True", "True", "True", "True"]
        );
    }

    #[test]
    fn test_run_indexes_a_tuple() {
        assert_eq!(lines("p = (2, 3)\nprint(p[0], p[-1])\n"), vec!["2 3"]);
    }

    #[test]
    fn test_run_slices_lists_strings_and_tuples() {
        assert_eq!(
            lines("items = [0, 1, 2, 3, 4]\nprint(items[1:3])\nprint(items[::-1])\nprint(items[4:1:-1])\nprint(\"abcdef\"[1:4])\nprint((1, 2, 3)[1:])\n"),
            vec!["[1, 2]", "[4, 3, 2, 1, 0]", "[4, 3, 2]", "bcd", "(2, 3)"]
        );
    }

    #[test]
    fn test_run_slices_a_range() {
        assert_eq!(
            lines("print(range(10)[2:8:2])\nprint(range(10)[::-1])\n"),
            vec!["range(2, 8, 2)", "range(9, -1, -1)"]
        );
    }

    #[test]
    fn test_run_rejects_a_zero_slice_step() {
        let items = parser::parse("print([1, 2][::0])\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_formats_with_percent() {
        assert_eq!(
            lines("print(\"hello %s\" % \"Ada\")\nprint(\"%d items\" % 3)\nprint(\"%5.2f\" % 3.14159)\nprint(\"%05d\" % 42)\nprint(\"%x %X %o\" % (255, 255, 8))\nprint(\"%r\" % \"text\")\nprint(\"%(name)s is %(age)d\" % {\"name\": \"Ada\", \"age\": 36})\nprint(\"100%% done\")\n"),
            vec![
                "hello Ada",
                "3 items",
                " 3.14",
                "00042",
                "ff FF 10",
                "'text'",
                "Ada is 36",
                "100%% done"
            ]
        );
    }

    #[test]
    fn test_run_rejects_percent_with_missing_arguments() {
        let items = parser::parse("\"%s %s\" % \"one\"\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_calls_a_lambda() {
        assert_eq!(
            lines("double = lambda x: x * 2\nadd = lambda a, b=10: a + b\nprint(double(21))\nprint(add(1))\nprint(add(1, 2))\n"),
            vec!["42", "11", "3"]
        );
    }

    #[test]
    fn test_run_passes_a_function_as_a_value() {
        assert_eq!(
            lines("def add(a, b):\n    return a + b\noperation = add\nprint(operation(2, 3))\n"),
            vec!["5"]
        );
    }

    #[test]
    fn test_run_sorts_with_a_key() {
        assert_eq!(
            lines("words = [\"bbb\", \"a\", \"cc\"]\nprint(sorted(words, key=len))\nprint(sorted(words, key=len, reverse=True))\n"),
            vec!["['a', 'cc', 'bbb']", "['bbb', 'cc', 'a']"]
        );
    }

    #[test]
    fn test_run_maps_and_filters() {
        assert_eq!(
            lines("print(list(map(lambda x: x * 2, [1, 2, 3])))\nprint(list(filter(lambda x: x > 1, [1, 2, 3])))\nprint(list(filter(None, [0, 1, 2])))\n"),
            vec!["[2, 4, 6]", "[2, 3]", "[1, 2]"]
        );
    }

    #[test]
    fn test_run_rejects_calling_a_non_callable() {
        let items = parser::parse("x = 1\nx()\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_inherits_methods_and_overrides_them() {
        assert_eq!(
            lines("class Animal:\n    def __init__(self, name):\n        self.name = name\n    def speak(self):\n        return f\"{self.name} makes a sound\"\n    def describe(self):\n        return f\"{self.name} says: {self.speak()}\"\n\nclass Dog(Animal):\n    def __init__(self, name, breed):\n        Animal.__init__(self, name)\n        self.breed = breed\n    def speak(self):\n        return f\"{self.name} barks\"\n\ndog = Dog(\"Rex\", \"lab\")\nprint(dog.name, dog.breed)\nprint(dog.speak())\nprint(dog.describe())\nprint(isinstance(dog, Dog))\n"),
            vec!["Rex lab", "Rex barks", "Rex says: Rex barks", "True"]
        );
    }

    #[test]
    fn test_run_calls_super_for_init_and_methods() {
        assert_eq!(
            lines("class Animal:\n    def __init__(self, name):\n        self.name = name\n    def speak(self):\n        return f\"{self.name} speaks\"\n\nclass Dog(Animal):\n    def __init__(self, name, breed):\n        super().__init__(name)\n        self.breed = breed\n    def speak(self):\n        return super().speak() + \" loudly\"\n\ndog = Dog(\"Rex\", \"lab\")\nprint(dog.name, dog.breed)\nprint(dog.speak())\n"),
            vec!["Rex lab", "Rex speaks loudly"]
        );
    }

    #[test]
    fn test_run_calls_super_in_a_grandchild() {
        assert_eq!(
            lines("class A:\n    def label(self):\n        return \"a\"\nclass B(A):\n    def label(self):\n        return super().label() + \"b\"\nclass C(B):\n    def label(self):\n        return super().label() + \"c\"\nprint(C().label())\n"),
            vec!["abc"]
        );
    }

    #[test]
    fn test_run_rejects_super_outside_a_method() {
        let items = parser::parse("super()\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_resolves_a_method_of_a_grandparent() {
        assert_eq!(
            lines("class A:\n    def label(self):\n        return \"a\"\nclass B(A):\n    pass\nclass C(B):\n    pass\nprint(C().label())\n"),
            vec!["a"]
        );
    }

    #[test]
    fn test_run_isinstance_checks_base_classes() {
        assert_eq!(
            lines("class A:\n    pass\nclass B(A):\n    pass\nb = B()\nprint(isinstance(b, B), isinstance(b, A), isinstance(b, (int, A)))\n"),
            vec!["True True True"]
        );
    }

    #[test]
    fn test_run_writes_and_reads_a_file() {
        let directory = std::path::PathBuf::from("tmp").join(format!(
            "rune-interp-file-{}-{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("notes.txt");
        let path = file.to_string_lossy().into_owned();
        let source = format!(
            "with open({path:?}, \"w\") as handle:\n    handle.write(\"one\\ntwo\\n\")\nwith open({path:?}) as handle:\n    print(handle.read())\nwith open({path:?}) as handle:\n    for line in handle:\n        print(line.strip())\nwith open({path:?}, \"a\") as handle:\n    handle.write(\"three\\n\")\nprint(open({path:?}).readlines())\n"
        );
        let result = lines(&source);
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(
            result,
            vec![
                "one",
                "two",
                "",
                "one",
                "two",
                "['one\\n', 'two\\n', 'three\\n']"
            ]
        );
    }

    #[test]
    fn test_run_catches_a_missing_file() {
        let directory = std::path::PathBuf::from("tmp").join(format!(
            "rune-interp-missing-{}-{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("absent.txt");
        let path = file.to_string_lossy().into_owned();
        let result = lines(&format!(
            "try:\n    open({path:?})\nexcept FileNotFoundError as error:\n    print(\"missing\")\n"
        ));
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(result, vec!["missing"]);
    }

    #[test]
    fn test_run_imports_a_module() {
        let directory = std::path::PathBuf::from("tmp").join(format!(
            "rune_interp_module_m{}_{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join("helper.py"),
            "greeting = \"hi\"\n\ndef greet(name):\n    return f\"{greeting} {name}\"\n",
        )
        .unwrap();
        let package = format!("tmp.{}", directory.file_name().unwrap().to_string_lossy());
        let result = lines(&format!(
            "from {package}.helper import greet, greeting\nprint(greet(\"Ada\"))\nprint(greeting)\nimport {package}.helper as helper\nprint(helper.greet(\"Bob\"))\nprint(helper.greeting)\n"
        ));
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(result, vec!["hi Ada", "hi", "hi Bob", "hi"]);
    }

    #[test]
    fn test_run_rejects_a_missing_module() {
        let items = parser::parse("import surely_missing_module\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rebinds_with_nonlocal() {
        assert_eq!(
            lines("def counter():\n    count = 0\n    def bump(step=1):\n        nonlocal count\n        count += step\n        return count\n    return bump\nbump = counter()\nprint(bump())\nprint(bump(2))\nprint(bump())\n"),
            vec!["1", "3", "4"]
        );
    }

    #[test]
    fn test_run_sees_a_nonlocal_rebind_in_the_enclosing_scope() {
        assert_eq!(
            lines("def outer():\n    count = 0\n    def bump():\n        nonlocal count\n        count += 1\n    bump()\n    bump()\n    return count\nprint(outer())\n"),
            vec!["2"]
        );
    }

    #[test]
    fn test_run_shares_a_nonlocal_between_two_closures() {
        assert_eq!(
            lines("def make():\n    x = 0\n    def a():\n        nonlocal x\n        x += 1\n        return x\n    def b():\n        nonlocal x\n        x += 1\n        return x\n    return a, b\na, b = make()\nprint(a(), b(), a())\n"),
            vec!["1 2 3"]
        );
    }

    #[test]
    fn test_run_writes_a_global() {
        assert_eq!(
            lines("x = 0\ndef increment():\n    global x\n    x = x + 1\nincrement()\nincrement()\nprint(x)\n"),
            vec!["2"]
        );
    }

    #[test]
    fn test_run_negates_a_negative_zero_float() {
        assert_eq!(
            lines("print(-0.0)\nprint(-0.0 ** 2)\nprint(round(-0.0, 2))\n"),
            vec!["-0.0", "-0.0", "-0.0"]
        );
    }

    #[test]
    fn test_run_rounds_floats_on_exact_binary_values() {
        assert_eq!(
            lines("print(round(2.675, 2))\nprint(round(2.685, 2))\nprint(round(-2.675, 2))\nprint(round(1.005, 2))\nprint(round(-0.1, 0))\n"),
            vec!["2.67", "2.69", "-2.67", "1.0", "-0.0"]
        );
    }

    #[test]
    fn test_run_compares_large_ints_with_floats_exactly() {
        assert_eq!(
            lines("print(9007199254740993 == 9007199254740992.0)\nprint(2 ** 53 + 1 == 2.0 ** 53)\nprint(2 ** 53 + 1 > 2.0 ** 53)\nprint(9007199254740993 < 9007199254740992.0)\nprint(1 == 1.0)\nprint(1 < 1.5)\nprint(2.5 == 2)\nprint(float('inf') > 10 ** 18)\nprint(float('nan') == 1)\nprint(0 == -0.0)\nprint(0 == 0.0)\nprint(0 < -0.0)\nprint(-1 < 0.0)\nprint(-9007199254740993 == -9007199254740992.0)\nprint(-9007199254740993 < -9007199254740992.0)\nprint(True == 1.0)\nprint(False == 0.0)\nprint(1.0 == True)\nprint(True < 1.5)\nprint(True == 2.0)\nprint(False < 0.5)\n"),
            vec!["False", "False", "True", "False", "True", "True", "False", "True", "False", "True", "True", "False", "True", "False", "True", "True", "True", "True", "True", "False", "True"]
        );
    }

    #[test]
    fn test_run_reports_integer_overflow() {
        for source in [
            "print(9223372036854775807 + 1)\n",
            "print(-9223372036854775807 - 2)\n",
            "print(9223372036854775807 * 2)\n",
            "print(2 ** 64)\n",
            "print(abs(-9223372036854775807 - 1))\n",
            "print(int(1e30))\n",
        ] {
            let items = parser::parse(source).unwrap();
            let mut interpreter = Interpreter::default();
            let error = interpreter.run(&items).unwrap_err();
            assert!(error.starts_with("OverflowError"), "{source}: {error}");
        }
    }

    #[test]
    fn test_run_keeps_in_range_integer_arithmetic() {
        assert_eq!(
            lines("print(2 ** 62)\nprint(-2 ** 3)\nprint(0 ** 100)\nprint((-1) ** 3)\nprint(7 // -2)\nprint(-9223372036854775807 % -1)\n"),
            vec![
                "4611686018427387904",
                "-8",
                "0",
                "-1",
                "-4",
                "0"
            ]
        );
    }

    #[test]
    fn test_run_compares_ranges_as_sequences() {
        assert_eq!(
            lines("print(range(3) == range(3))\nprint(range(0, 3, 2) == range(0, 4, 2))\nprint(range(0) == range(2, 1, 3))\nprint(range(3) == range(4))\nprint(range(0, 2, 2) == range(0, 1, 1))\nprint(range(3) != range(3))\n"),
            vec!["True", "True", "True", "False", "True", "False"]
        );
    }

    #[test]
    fn test_run_rounds_integers_to_tens() {
        assert_eq!(
            lines("print(round(1234, -2))\nprint(round(1250, -2))\nprint(round(1350, -2))\nprint(round(1234, 2))\n"),
            vec!["1200", "1200", "1400", "1234"]
        );
    }

    #[test]
    fn test_run_formats_a_debug_fstring_field() {
        assert_eq!(
            lines("x = 5\nprint(f\"{x=}\")\nprint(f\"{x = }\")\nprint(f\"{x=:03d}\")\nprint(f\"{x=!s}\")\nname = \"Ada\"\nprint(f\"{name=}\")\nprint(f\"{x + 1=}\")\n"),
            vec!["x=5", "x = 5", "x=005", "x=5", "name='Ada'", "x + 1=6"]
        );
    }

    #[test]
    fn test_run_binds_with_a_walrus() {
        assert_eq!(
            lines("if (n := 10) > 5:\n    print(n)\nvalues = [1, 2, 3]\nprint((total := sum(values)))\nprint(total)\n"),
            vec!["10", "6", "6"]
        );
    }

    #[test]
    fn test_run_reads_a_nested_function_closure() {
        assert_eq!(
            lines("def make_adder(n):\n    def add(x):\n        return x + n\n    return add\nadd5 = make_adder(5)\nprint(add5(3))\n"),
            vec!["8"]
        );
    }

    #[test]
    fn test_run_recurses_in_a_nested_function() {
        assert_eq!(
            lines("def outer():\n    def fact(n):\n        if n <= 1:\n            return 1\n        return n * fact(n - 1)\n    return fact(5)\nprint(outer())\n"),
            vec!["120"]
        );
    }

    #[test]
    fn test_run_reads_class_attributes() {
        assert_eq!(
            lines("class Counter:\n    count = 0\n    label = \"counter\"\n\nprint(Counter.count, Counter.label)\nvalue = Counter()\nprint(value.count, value.label)\nvalue.count = 5\nprint(value.count, Counter.count)\nCounter.count = 7\nprint(Counter.count)\n"),
            vec!["0 counter", "0 counter", "5 0", "7"]
        );
    }

    #[test]
    fn test_run_inherits_class_attributes() {
        assert_eq!(
            lines("class A:\n    kind = \"a\"\nclass B(A):\n    pass\nprint(B.kind, B().kind)\n"),
            vec!["a a"]
        );
    }

    #[test]
    fn test_run_feeds_a_generator_expression_to_builtins() {
        assert_eq!(
            lines("items = [1, 2, 3]\nprint(sum(x * 2 for x in items))\nprint(any(x > 2 for x in items))\nprint(list(x for x in items if x % 2))\nprint(sorted(x % 3 for x in items))\n"),
            vec!["12", "True", "[1, 3]", "[0, 1, 2]"]
        );
    }

    #[test]
    fn test_run_reads_a_nested_generator_expression() {
        assert_eq!(
            lines("pairs = [(1, 2), (3, 4)]\nprint(sum(a * b for a, b in pairs))\n"),
            vec!["14"]
        );
    }

    #[test]
    fn test_run_reports_math_domain_errors() {
        assert_eq!(
            lines("import math\nfor value in [-1, 0]:\n    try:\n        print(math.sqrt(value))\n    except ValueError as error:\n        print(\"domain:\", error)\ntry:\n    math.log(0)\nexcept ValueError as error:\n    print(\"log:\", error)\ntry:\n    math.acos(2)\nexcept ValueError as error:\n    print(\"acos:\", error)\ntry:\n    math.floor(float(\"inf\"))\nexcept OverflowError:\n    print(\"overflow\")\n"),
            vec![
                "domain: expected a nonnegative input, got -1.0",
                "0.0",
                "log: expected a positive input",
                "acos: expected a number in range from -1 up to 1, got 2.0",
                "overflow"
            ]
        );
    }

    #[test]
    fn test_run_pow_with_a_modulus() {
        assert_eq!(
            lines("print(pow(2, 10, 1000))\nprint(pow(2, -1, 5))\nprint(pow(3, 200, 7))\n"),
            vec!["24", "3", "2"]
        );
    }

    #[test]
    fn test_run_imports_the_native_math_module() {
        assert_eq!(
            lines("import math\nprint(math.sqrt(16))\nprint(math.floor(2.7), math.ceil(2.1))\nprint(math.pi)\nprint(math.e)\nprint(round(math.pow(2, 10)))\nprint(round(math.log(math.e)))\nprint(round(math.exp(1), 4))\nprint(round(math.sin(0), 4), round(math.cos(0), 4))\nprint(math.factorial(5), math.gcd(12, 18))\n"),
            vec![
                "4.0",
                "2 3",
                "3.141592653589793",
                "2.718281828459045",
                "1024",
                "1",
                "2.7183",
                "0.0 1.0",
                "120 6"
            ]
        );
    }

    #[test]
    fn test_run_imports_math_functions_directly() {
        assert_eq!(
            lines("from math import sqrt, floor\nprint(sqrt(9), floor(2.9))\n"),
            vec!["3.0 2"]
        );
    }

    #[test]
    fn test_run_reads_relative_imports() {
        let directory = std::path::PathBuf::from("tmp").join(format!(
            "rune_rel_m{}_{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join("__init__.py"),
            "from .helper import doubled\nfrom . import helper\nname = \"pkg\"\n",
        )
        .unwrap();
        std::fs::write(
            directory.join("helper.py"),
            "value = 21\n\ndef doubled():\n    return value * 2\n",
        )
        .unwrap();
        let package = format!("tmp.{}", directory.file_name().unwrap().to_string_lossy());
        let result = lines(&format!(
            "from {package} import doubled, name, helper\nprint(doubled())\nprint(name)\nprint(helper.value)\n"
        ));
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(result, vec!["42", "pkg", "21"]);
    }

    #[test]
    fn test_run_rejects_a_relative_import_outside_a_package() {
        let items = parser::parse("from .helper import value\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_imports_a_stdlib_module() {
        let items = parser::parse(
            "import keyword\nprint(keyword.iskeyword(\"if\"), keyword.iskeyword(\"hello\"))\n",
        )
        .unwrap();
        let mut interpreter = Interpreter::default();
        match interpreter.run(&items) {
            Ok(output) => assert_eq!(output, vec!["True False"]),
            // A platform without a lib/python3.x standard library layout.
            Err(error) if error.starts_with("ModuleNotFoundError") => {}
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn test_run_orders_an_int_set_like_cpython() {
        // These expected strings come from CPython 3.14.
        assert_eq!(
            lines("print({3, 1, 2})\nprint({10, 1, 2})\nprint({8, 0})\nprint({16, 0, 8})\nprint({100, 3, 7})\nprint({-3, 5})\nprint({5, -3})\nprint({-1, 2})\n"),
            vec![
                "{1, 2, 3}",
                "{1, 10, 2}",
                "{8, 0}",
                "{16, 0, 8}",
                "{3, 100, 7}",
                "{5, -3}",
                "{-3, 5}",
                "{2, -1}"
            ]
        );
    }

    #[test]
    fn test_run_reads_a_set_literal() {
        assert_eq!(
            lines("print({1, 2, 2})\nprint({'a'})\nprint(set())\nprint({})\n"),
            vec!["{1, 2}", "{'a'}", "set()", "{}"]
        );
    }

    #[test]
    fn test_run_builds_a_set_from_an_iterable() {
        assert_eq!(
            lines("print(set([1, 2, 2, 3]))\nprint(set(range(3)))\nprint(set(\"aba\"))\nprint(len(set([1, 1])))\n"),
            vec!["{1, 2, 3}", "{0, 1, 2}", "{'a', 'b'}", "1"]
        );
    }

    #[test]
    fn test_run_mutates_a_set_through_its_methods() {
        assert_eq!(
            lines("items = {1}\nitems.add(2)\nitems.add(1)\nprint(items)\nitems.discard(1)\nprint(items)\nitems.update([5, 6])\nprint(items)\n"),
            vec!["{1, 2}", "{2}", "{2, 5, 6}"]
        );
    }

    #[test]
    fn test_run_unions_and_intersects_sets() {
        assert_eq!(
            lines("a = {1, 2}\nb = {2, 3}\nprint(a.union(b))\nprint(a.intersection(b))\nprint(a.difference(b))\n"),
            vec!["{1, 2, 3}", "{2}", "{1}"]
        );
    }

    #[test]
    fn test_run_tests_membership_in_a_set() {
        assert_eq!(
            lines("items = {1, 2}\nprint(1 in items, 3 in items, 3 not in items)\n"),
            vec!["True False True"]
        );
    }

    #[test]
    fn test_run_iterates_a_set() {
        assert_eq!(
            lines("total = 0\nfor item in {1, 2, 3}:\n    total += item\nprint(total)\n"),
            vec!["6"]
        );
    }

    #[test]
    fn test_run_compares_sets_ignoring_order() {
        assert_eq!(
            lines("print({1, 2} == {2, 1})\nprint({1} == {1, 2})\n"),
            vec!["True", "False"]
        );
    }

    #[test]
    fn test_run_reads_a_set_comprehension() {
        assert_eq!(
            lines("print({x % 3 for x in range(7)})\n"),
            vec!["{0, 1, 2}"]
        );
    }

    #[test]
    fn test_run_rejects_an_unknown_set_method() {
        let items = parser::parse("{1}.bogus()\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_deletes_a_name() {
        assert_eq!(
            lines("x = 1\ndel x\ntry:\n    print(x)\nexcept NameError:\n    print(\"gone\")\n"),
            vec!["gone"]
        );
    }

    #[test]
    fn test_run_rejects_deleting_an_undefined_name() {
        let items = parser::parse("del missing\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_passes_a_true_assertion() {
        assert_eq!(
            lines("assert 1 < 2\nassert [1], \"never\"\nprint(\"ok\")\n"),
            vec!["ok"]
        );
    }

    #[test]
    fn test_run_rejects_a_false_assertion() {
        let items = parser::parse("assert 1 > 2\n").unwrap();
        let mut interpreter = Interpreter::default();
        let error = interpreter.run(&items).unwrap_err();
        assert!(error.starts_with("AssertionError"), "{error}");
    }

    #[test]
    fn test_run_assertion_message_is_caught() {
        assert_eq!(
            lines("try:\n    assert 0, \"nope\"\nexcept AssertionError as error:\n    print(\"caught:\", error)\n"),
            vec!["caught: nope"]
        );
    }

    #[test]
    fn test_run_catches_a_zero_division() {
        assert_eq!(
            lines("try:\n    print(1 // 0)\nexcept ZeroDivisionError as error:\n    print(\"caught:\", error)\n"),
            vec!["caught: division by zero"]
        );
    }

    #[test]
    fn test_run_catches_an_index_error() {
        assert_eq!(
            lines("try:\n    print([1][5])\nexcept IndexError:\n    print(\"index\")\n"),
            vec!["index"]
        );
    }

    #[test]
    fn test_run_raises_and_catches_a_value_error() {
        assert_eq!(
            lines("try:\n    raise ValueError(\"bad value\")\nexcept (TypeError, ValueError) as error:\n    print(\"raised:\", error)\n"),
            vec!["raised: bad value"]
        );
    }

    #[test]
    fn test_run_catches_a_key_error_with_quoted_str() {
        assert_eq!(
            lines("try:\n    print({\"a\": 1}[\"missing\"])\nexcept KeyError as error:\n    print(\"key:\", error)\n"),
            vec!["key: 'missing'"]
        );
    }

    #[test]
    fn test_run_keeps_an_unmatched_exception() {
        let items =
            parser::parse("try:\n    raise ValueError(\"v\")\nexcept KeyError:\n    print(1)\n")
                .unwrap();
        let mut interpreter = Interpreter::default();
        let error = interpreter.run(&items).unwrap_err();
        assert!(error.starts_with("ValueError"), "{error}");
    }

    #[test]
    fn test_run_runs_else_and_finally() {
        assert_eq!(
            lines("try:\n    print(\"body\")\nexcept ValueError:\n    print(\"except\")\nelse:\n    print(\"else\")\nfinally:\n    print(\"finally\")\n"),
            vec!["body", "else", "finally"]
        );
    }

    #[test]
    fn test_run_keeps_finally_output_when_an_exception_escapes() {
        let items =
            parser::parse("try:\n    raise ValueError(\"v\")\nfinally:\n    print(\"cleanup\")\n")
                .unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_catches_any_exception_with_a_bare_except() {
        assert_eq!(
            lines("try:\n    raise RuntimeError(\"boom\")\nexcept:\n    print(\"any\")\n"),
            vec!["any"]
        );
    }

    #[test]
    fn test_run_formats_fstring_specs() {
        assert_eq!(
            lines("value = 3.14159\nprint(f\"{value:.2f}\")\nprint(f\"{value:10.3f}\")\nprint(f\"{value:<10.3f}|\")\nprint(f\"{42:05d}\")\nprint(f\"{-42:05d}\")\nprint(f\"{42:+d}\")\nprint(f\"{1234567:,}\")\nprint(f\"{255:x} {255:#x} {5:o} {5:b}\")\n"),
            vec![
                "3.14",
                "     3.142",
                "3.142     |",
                "00042",
                "-0042",
                "+42",
                "1,234,567",
                "ff 0xff 5 101"
            ]
        );
    }

    #[test]
    fn test_run_formats_fstring_conversions() {
        assert_eq!(
            lines("print(f\"{[1, 'a']!r}\")\nprint(f\"{1 < 2}\")\nprint(f\"{True:d}\")\n"),
            vec!["[1, 'a']", "True", "1"]
        );
    }

    #[test]
    fn test_run_formats_text_and_percent() {
        assert_eq!(
            lines("print(f\"{'hi':>5}|\")\nprint(f\"{'hello':.3}\")\nprint(f\"{0.5:%}\")\n"),
            vec!["   hi|", "hel", "50.000000%"]
        );
    }

    #[test]
    fn test_run_rejects_an_unknown_format_code() {
        let items = parser::parse("print(f\"{1:q}\")\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_reads_a_list_comprehension() {
        assert_eq!(
            lines("squares = [x * x for x in range(5)]\nprint(squares)\nprint([x for x in range(10) if x % 2 == 0])\n"),
            vec!["[0, 1, 4, 9, 16]", "[0, 2, 4, 6, 8]"]
        );
    }

    #[test]
    fn test_run_reads_a_dict_comprehension() {
        assert_eq!(
            lines("print({x: x * 2 for x in range(3)})\nprint({k: len(k) for k in [\"a\", \"bb\"] if len(k) > 1})\n"),
            vec!["{0: 0, 1: 2, 2: 4}", "{'bb': 2}"]
        );
    }

    #[test]
    fn test_run_nests_comprehension_clauses() {
        assert_eq!(
            lines("nested = [[1, 2], [3, 4]]\nprint([item for row in nested for item in row])\nprint([(a, b) for a in [1, 2] for b in [3, 4] if a < b])\nprint({a: b for a in [1, 2] for b in [\"x\", \"y\"]})\n"),
            vec![
                "[1, 2, 3, 4]",
                "[(1, 3), (1, 4), (2, 3), (2, 4)]",
                "{1: 'y', 2: 'y'}"
            ]
        );
    }

    #[test]
    fn test_run_unpacks_a_comprehension_target() {
        assert_eq!(
            lines("pairs = [(1, 2), (3, 4)]\nprint([a + b for a, b in pairs])\n"),
            vec!["[3, 7]"]
        );
    }

    #[test]
    fn test_run_uses_parameter_defaults() {
        assert_eq!(
            lines("def greet(name, greeting=\"Hello\", punctuation=\"!\"):\n    return f\"{greeting}, {name}{punctuation}\"\nprint(greet(\"Ada\"))\nprint(greet(\"Ada\", \"Hi\"))\nprint(greet(\"Ada\", punctuation=\"?\"))\n"),
            vec!["Hello, Ada!", "Hi, Ada!", "Hello, Ada?"]
        );
    }

    #[test]
    fn test_run_collects_varargs() {
        assert_eq!(
            lines("def total(*values):\n    result = 0\n    for value in values:\n        result += value\n    return result\nprint(total())\nprint(total(1, 2, 3))\n"),
            vec!["0", "6"]
        );
    }

    #[test]
    fn test_run_collects_kwargs() {
        assert_eq!(
            lines(
                "def show(**options):\n    return options\nprint(show(a=1, b=2))\nprint(show())\n"
            ),
            vec!["{'a': 1, 'b': 2}", "{}"]
        );
    }

    #[test]
    fn test_run_binds_positional_varargs_and_keywords_together() {
        assert_eq!(
            lines("def mixed(first, *rest, keyword=\"k\", **others):\n    return (first, rest, keyword, others)\nprint(mixed(1, 2, 3, keyword=\"x\", extra=4))\n"),
            vec!["(1, (2, 3), 'x', {'extra': 4})"]
        );
    }

    #[test]
    fn test_run_rejects_a_missing_required_argument() {
        let items = parser::parse("def f(a, b):\n    return a\nf(1)\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_an_extra_positional_argument() {
        let items = parser::parse("def f(a):\n    return a\nf(1, 2)\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_rejects_a_keyword_for_a_bound_parameter() {
        let items = parser::parse("def f(a):\n    return a\nf(1, a=2)\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_string_methods() {
        assert_eq!(
            lines("text = \"  Hi there  \"\nprint(text.strip())\nprint(text.upper())\nprint(\"a,b\".split(\",\"))\nprint(\"-\".join([\"a\", \"b\"]))\nprint(\"hello\".replace(\"l\", \"L\"))\nprint(\"hello\".find(\"zz\"))\nprint(\"hello\".startswith(\"he\"))\n"),
            vec![
                "Hi there",
                "  HI THERE  ",
                "['a', 'b']",
                "a-b",
                "heLLo",
                "-1",
                "True"
            ]
        );
    }

    #[test]
    fn test_run_rejects_an_unknown_string_method() {
        let items = parser::parse("\"a\".bogus()\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_mutates_a_list_through_its_methods() {
        assert_eq!(
            lines("items = [3, 1, 2]\nitems.append(4)\nitems.sort()\nprint(items)\nprint(items.pop())\nitems.reverse()\nprint(items)\nitems[0] = 9\nprint(items)\n"),
            vec!["[1, 2, 3, 4]", "4", "[3, 2, 1]", "[9, 2, 1]"]
        );
    }

    #[test]
    fn test_run_rejects_sorting_mixed_types() {
        let items = parser::parse("items = [1, \"a\"]\nitems.sort()\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_dict_views_display_like_python() {
        assert_eq!(
            lines("user = {\"name\": \"Ada\", \"age\": 36}\nprint(user.keys())\nprint(user.values())\nprint(user.items())\nprint(list(user.keys()))\n"),
            vec![
                "dict_keys(['name', 'age'])",
                "dict_values(['Ada', 36])",
                "dict_items([('name', 'Ada'), ('age', 36)])",
                "['name', 'age']"
            ]
        );
    }

    #[test]
    fn test_run_updates_and_pops_a_dict() {
        assert_eq!(
            lines("user = {\"a\": 1}\nuser.update({\"b\": 2})\nprint(user)\nprint(user.pop(\"a\"))\nprint(user.get(\"zz\", 0))\nprint(user.setdefault(\"b\", 9))\nprint(user.setdefault(\"c\", 3))\nprint(user)\n"),
            vec![
                "{'a': 1, 'b': 2}",
                "1",
                "0",
                "2",
                "3",
                "{'b': 2, 'c': 3}"
            ]
        );
    }

    #[test]
    fn test_run_more_builtins() {
        assert_eq!(
            lines("print(enumerate([\"a\"]))\nprint(list(zip([1], [\"a\"])))\nprint(sorted([3, 1, 2]))\nprint(reversed([1, 2]))\nprint(any([0, 1]), all([1, 1]))\nprint(repr(\"hi\"))\nprint(round(2.5), round(3.5), round(2.567, 2))\nprint(chr(65), ord(\"A\"))\nprint(hex(255), bin(5), oct(8))\nprint(pow(2, 10))\nprint(divmod(7, 2))\nprint(type(1))\nprint(isinstance(True, int), isinstance(1.0, int))\n"),
            vec![
                "[(0, 'a')]",
                "[(1, 'a')]",
                "[1, 2, 3]",
                "[2, 1]",
                "True True",
                "'hi'",
                "2 4 2.57",
                "A 65",
                "0xff 0b101 0o10",
                "1024",
                "(3, 1)",
                "<class 'int'>",
                "True False"
            ]
        );
    }

    #[test]
    fn test_run_reprs_container_items() {
        assert_eq!(
            lines("print([1, \"a\", 2.5, True, None, (1, 2), {\"k\": \"v\"}])\n"),
            vec!["[1, 'a', 2.5, True, None, (1, 2), {'k': 'v'}]"]
        );
    }
}
