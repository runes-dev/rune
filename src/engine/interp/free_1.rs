use super::*;

/// Places a value in an open addressing table exactly as CPython's set
/// does, and reports whether it was new.
pub fn set_insert_table(
    table: &mut [Option<Value>],
    mask: usize,
    value: &Value,
    hash: i64,
) -> bool {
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
pub fn cpython_set_order(items: &[Value]) -> Option<Vec<Value>> {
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
pub fn set_insert(items: &mut Vec<Value>, value: Value) {
    if !items.iter().any(|item| values_equal(item, &value)) {
        items.push(value);
    }
}

pub fn set_method(items: &mut Vec<Value>, name: &str, args: &[Value]) -> Result<Value, String> {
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
pub fn dict_get(entries: &[(Value, Value)], key: &Value) -> Option<Value> {
    entries
        .iter()
        .find(|(candidate, _)| values_equal(candidate, key))
        .map(|(_, value)| value.clone())
}

/// `value[index]` with Python's negative index and bounds rules.
pub fn subscript(value: &Value, index: &Value) -> Result<Value, String> {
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

pub fn op_symbol(op: BinaryOp) -> &'static str {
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
pub fn builtin_method(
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
pub fn field_attribute(value: &Value, name: &str) -> Result<Value, String> {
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
pub fn str_format(
    template: &str,
    args: &[Value],
    kwargs: &[(String, Value)],
) -> Result<String, String> {
    let mut automatic = 0usize;
    str_format_with(template, args, kwargs, &mut automatic)
}

pub fn str_format_with(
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

pub fn one_argument<'a>(args: &'a [Value], name: &str) -> Result<&'a Value, String> {
    match args {
        [value] => Ok(value),
        [] => Err(format!("{name}() takes exactly one argument (0 given)")),
        _ => Err(format!("{name}() takes exactly one argument")),
    }
}

pub fn string_method(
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

pub fn list_method(items: &mut Vec<Value>, name: &str, args: &[Value]) -> Result<Value, String> {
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

pub fn sequence_method(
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

pub fn dict_method(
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
pub fn set_subscript(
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

pub fn bind(scope: &mut HashMap<String, Value>, target: &str, value: Value) -> Result<(), String> {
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
