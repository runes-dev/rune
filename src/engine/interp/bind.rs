use super::*;

pub(super) fn bind(scope: &mut HashMap<String, Value>, target: &str, value: Value) -> Result<(), String> {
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
