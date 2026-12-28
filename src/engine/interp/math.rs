use super::*;

pub(super) fn native_module(name: &str) -> Option<HashMap<String, Value>> {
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

pub(super) fn math_log(value: f64) -> Result<f64, String> {
    if value <= 0.0 {
        return Err("ValueError: expected a positive input".to_string());
    }
    Ok(value.ln())
}

pub(super) fn math_to_int(value: f64) -> Result<i64, String> {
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
pub(super) fn modular_pow(base: i64, exponent: i64, modulus: i64) -> Result<i64, String> {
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

pub(super) fn modular_inverse(base: i64, modulus: i64) -> Option<i64> {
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

pub(super) fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The standard library directory of the resolved Python runtime.
pub(super) fn stdlib_directory() -> Option<std::path::PathBuf> {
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
