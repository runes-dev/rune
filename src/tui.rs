use std::env;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    fn ansi(self) -> String {
        format!("\x1b[38;2;{};{};{}m", self.r, self.g, self.b)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub number: Rgb,
    pub boolean: Rgb,
}

impl Theme {
    pub const DARK: Self = Self {
        number: Rgb::new(86, 182, 194),
        boolean: Rgb::new(198, 120, 221),
    };

    pub const LIGHT: Self = Self {
        number: Rgb::new(1, 132, 188),
        boolean: Rgb::new(166, 38, 164),
    };
}

pub fn colors_enabled() -> bool {
    env::var_os("NO_COLOR").is_none()
}

pub fn style_number(value: &str, theme: &Theme) -> String {
    style(value, theme.number)
}

pub fn style_bool(value: bool, theme: &Theme) -> String {
    let text = if value { "true" } else { "false" };
    style(text, theme.boolean)
}

fn style(text: &str, color: Rgb) -> String {
    if !colors_enabled() {
        return text.to_string();
    }
    format!("{}{}\x1b[0m", color.ansi(), text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        _lock: std::sync::MutexGuard<'static, ()>,
        key: &'static str,
        old: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let lock = ENV.lock().unwrap();
            let old = env::var_os(key);
            env::set_var(key, value);
            Self {
                _lock: lock,
                key,
                old,
            }
        }

        fn remove(key: &'static str) -> Self {
            let lock = ENV.lock().unwrap();
            let old = env::var_os(key);
            env::remove_var(key);
            Self {
                _lock: lock,
                key,
                old,
            }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            if let Some(value) = &self.old {
                env::set_var(self.key, value);
            } else {
                env::remove_var(self.key);
            }
        }
    }

    #[test]
    fn test_style_number_adds_color() {
        let _guard = EnvGuard::remove("NO_COLOR");
        let styled = style_number("42", &Theme::DARK);
        assert!(styled.contains("42"));
        assert!(styled.contains("\x1b[38;2;"));
        assert!(styled.ends_with("\x1b[0m"));
    }

    #[test]
    fn test_style_bool_adds_color() {
        let _guard = EnvGuard::remove("NO_COLOR");
        let styled = style_bool(true, &Theme::DARK);
        assert!(styled.contains("true"));
        assert!(styled.contains("\x1b[38;2;"));
    }

    #[test]
    fn test_no_color_disables_number_style() {
        let _guard = EnvGuard::set("NO_COLOR", "1");
        assert_eq!(style_number("42", &Theme::DARK), "42");
    }

    #[test]
    fn test_no_color_disables_bool_style() {
        let _guard = EnvGuard::set("NO_COLOR", "1");
        assert_eq!(style_bool(false, &Theme::DARK), "false");
    }
}
