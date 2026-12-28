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

/// ANSI style codes shared by the command line output.
pub mod ansi {
    pub const RESET: &str = "\x1b[0m";
    pub const BOLD: &str = "\x1b[1m";
    pub const DIM: &str = "\x1b[2m";
    pub const GREEN: &str = "\x1b[32m";
    pub const CYAN: &str = "\x1b[36m";
}

/// Wraps `text` in one ANSI code when colors are enabled.
pub fn paint(text: &str, code: &str, enabled: bool) -> String {
    if enabled {
        format!("{code}{text}{}", ansi::RESET)
    } else {
        text.to_string()
    }
}

pub fn style_number(value: &str, theme: &Theme) -> String {
    style(value, theme.number)
}

pub fn style_bool(value: bool, theme: &Theme) -> String {
    let text = if value { "true" } else { "false" };
    style(text, theme.boolean)
}

pub fn highlight(line: &str, theme: &Theme) -> String {
    if !colors_enabled() {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_ascii_digit()
            || (ch == '-' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit())
        {
            let start = i;
            if ch == '-' {
                i += 1;
            }
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let token: String = chars[start..i].iter().collect();
            out.push_str(&style_number(&token, theme));
        } else if is_bool_token(&chars, i) {
            let token: String = chars[i..i + 4].iter().collect();
            out.push_str(&style(&token, theme.boolean));
            i += 4;
        } else if is_false_token(&chars, i) {
            let token: String = chars[i..i + 5].iter().collect();
            out.push_str(&style(&token, theme.boolean));
            i += 5;
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

fn is_bool_token(chars: &[char], i: usize) -> bool {
    i + 4 <= chars.len()
        && chars[i] == 't'
        && chars[i + 1] == 'r'
        && chars[i + 2] == 'u'
        && chars[i + 3] == 'e'
        && !boundary_before(chars, i)
        && !boundary_after(chars, i + 4)
}

fn is_false_token(chars: &[char], i: usize) -> bool {
    i + 5 <= chars.len()
        && chars[i] == 'f'
        && chars[i + 1] == 'a'
        && chars[i + 2] == 'l'
        && chars[i + 3] == 's'
        && chars[i + 4] == 'e'
        && !boundary_before(chars, i)
        && !boundary_after(chars, i + 5)
}

fn boundary_before(chars: &[char], i: usize) -> bool {
    i > 0 && (chars[i - 1].is_ascii_alphanumeric() || chars[i - 1] == '_')
}

fn boundary_after(chars: &[char], i: usize) -> bool {
    i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_')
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

    #[test]
    fn test_highlight_colors_numbers() {
        let _guard = EnvGuard::remove("NO_COLOR");
        let styled = highlight("value: 42", &Theme::DARK);
        assert!(styled.contains("\x1b[38;2;"));
        assert!(styled.contains("42"));
    }

    #[test]
    fn test_highlight_colors_bools() {
        let _guard = EnvGuard::remove("NO_COLOR");
        let styled = highlight("ok: true false", &Theme::DARK);
        assert!(styled.contains("true"));
        assert!(styled.contains("false"));
        assert!(styled.contains("\x1b[38;2;"));
    }

    #[test]
    fn test_highlight_no_color_plain() {
        let _guard = EnvGuard::set("NO_COLOR", "1");
        assert_eq!(highlight("42 true false", &Theme::DARK), "42 true false");
    }
}
