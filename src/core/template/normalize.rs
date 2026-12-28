use super::*;

/// Normalizes spacing inside tags, never inside text or expressions.
pub fn normalize_tags(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut characters = source.chars().peekable();
    let mut quote: Option<char> = None;
    let mut braces = 0usize;
    let mut in_tag = false;
    let mut pending_space = false;
    while let Some(character) = characters.next() {
        if let Some(open) = quote {
            output.push(character);
            if character == open {
                quote = None;
            }
            continue;
        }
        if braces > 0 {
            output.push(character);
            match character {
                '"' | '\'' => quote = Some(character),
                '{' => braces += 1,
                '}' => braces -= 1,
                _ => {}
            }
            continue;
        }
        if !in_tag {
            if character == '<'
                && matches!(characters.peek(), Some(next) if next.is_alphabetic() || *next == '>' || *next == '/')
            {
                in_tag = true;
            }
            output.push(character);
            continue;
        }
        match character {
            ' ' | '\t' | '\r' | '\n' => pending_space = true,
            '>' => {
                pending_space = false;
                output.push('>');
                in_tag = false;
            }
            '/' if characters.peek() == Some(&'>') => {
                pending_space = false;
                if !matches!(output.chars().last(), None | Some('<' | ' ')) {
                    output.push(' ');
                }
                output.push('/');
            }
            '"' | '\'' => {
                flush_space(&mut output, &mut pending_space);
                quote = Some(character);
                output.push(character);
            }
            '{' => {
                flush_space(&mut output, &mut pending_space);
                braces = 1;
                output.push('{');
            }
            other => {
                flush_space(&mut output, &mut pending_space);
                output.push(other);
            }
        }
    }
    output
}

pub fn flush_space(output: &mut String, pending: &mut bool) {
    if *pending && !matches!(output.chars().last(), None | Some('<' | '/')) {
        output.push(' ');
    }
    *pending = false;
}

pub fn normalize_text(raw: &str) -> String {
    if !raw.contains('\n') {
        return raw.to_string();
    }
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn split_for(header: &str) -> Option<(String, String)> {
    let characters: Vec<char> = header.chars().collect();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if let Some(open) = quote {
            if character == '\\' {
                index += 2;
                continue;
            }
            if character == open {
                quote = None;
            }
        } else {
            match character {
                '\'' | '"' => quote = Some(character),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                ' ' if depth == 0
                    && characters.get(index + 1) == Some(&'i')
                    && characters.get(index + 2) == Some(&'n')
                    && characters.get(index + 3) == Some(&' ') =>
                {
                    let target = characters[..index].iter().collect::<String>();
                    let iterable = characters[index + 4..].iter().collect::<String>();
                    let target = target.trim().to_string();
                    let iterable = iterable.trim().to_string();
                    if target.is_empty() || iterable.is_empty() {
                        return None;
                    }
                    return Some((target, iterable));
                }
                _ => {}
            }
        }
        index += 1;
    }
    None
}
