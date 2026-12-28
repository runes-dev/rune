use super::*;

pub(super) fn cpython_int_hash(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(if *number == -1 { -2 } else { *number }),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

/// Places a value in an open addressing table exactly as CPython's set
/// does, and reports whether it was new.
pub(super) fn set_insert_table(table: &mut [Option<Value>], mask: usize, value: &Value, hash: i64) -> bool {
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
pub(super) fn cpython_set_order(items: &[Value]) -> Option<Vec<Value>> {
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
pub(super) fn set_insert(items: &mut Vec<Value>, value: Value) {
    if !items.iter().any(|item| values_equal(item, &value)) {
        items.push(value);
    }
}

pub(super) fn set_method(items: &mut Vec<Value>, name: &str, args: &[Value]) -> Result<Value, String> {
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
