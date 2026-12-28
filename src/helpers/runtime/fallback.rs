use super::{Origin, Runtime};
use std::sync::Once;

pub fn fallback_warning(runtime: &Runtime) -> Option<String> {
    if runtime.origin != Origin::Host {
        return None;
    }
    Some(format!(
        "rune: using the host Python {} at {}; set RUNE_PYTHON to pin a runtime",
        runtime.version,
        runtime.path.display()
    ))
}

pub fn warn_fallback(runtime: &Runtime) {
    let Some(message) = fallback_warning(runtime) else {
        return;
    };
    static WARNING: Once = Once::new();
    WARNING.call_once(|| eprintln!("{message}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_fallback_warning_names_the_host_runtime() {
        let runtime = Runtime {
            path: PathBuf::from("python3"),
            origin: Origin::Host,
            version: "3.13.0".to_string(),
        };
        let message = fallback_warning(&runtime).unwrap();
        assert!(message.contains("using the host Python 3.13.0"));
    }

    #[test]
    fn test_fallback_warning_is_silent_for_the_embedded_runtime() {
        let runtime = Runtime {
            path: PathBuf::from("runtime/bin/python3"),
            origin: Origin::Embedded,
            version: "3.12.7".to_string(),
        };
        assert_eq!(fallback_warning(&runtime), None);
    }

    #[test]
    fn test_fallback_warning_is_silent_for_the_override() {
        let runtime = Runtime {
            path: PathBuf::from("python3"),
            origin: Origin::Override,
            version: "3.12.7".to_string(),
        };
        assert_eq!(fallback_warning(&runtime), None);
    }
}
