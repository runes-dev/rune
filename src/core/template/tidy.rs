use super::*;

/// Trims trailing whitespace from every line of a template.
///
/// The element parser keeps the source as written, so this is the only
/// normalization `rune format` applies to a template.
pub fn tidy(source: &str) -> String {
    tidy_at(source, 0)
}

/// Tidies a template and aligns its least indented line on `base` spaces.
pub fn tidy_at(source: &str, base: usize) -> String {
    let trimmed = source
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    reindent(&normalize_tags(&trimmed), base)
}

pub fn reindent(source: &str, base: usize) -> String {
    let mut lines = source.lines();
    let Some(first) = lines.next() else {
        return String::new();
    };
    let mut output = String::from(first);
    let mut brackets = depth_after(first, 0);
    let mut statements: Vec<usize> = Vec::new();
    for line in lines {
        let content = line.trim_start_matches(' ');
        if content.is_empty() {
            continue;
        }
        let original = line.len() - content.len();
        while statements.last().is_some_and(|indent| *indent >= original) {
            statements.pop();
        }
        let closing = content.starts_with("</") || content.starts_with('}');
        let level = brackets.saturating_sub(usize::from(closing));
        output.push('\n');
        output.push_str(&" ".repeat(base + 4 * (level + statements.len())));
        output.push_str(content);
        if content.ends_with(':') && !content.starts_with('<') && !content.starts_with('{') {
            statements.push(original);
        }
        brackets = depth_after(content, brackets);
    }
    output
}

/// Nested tag and brace depth after one line.
pub fn depth_after(line: &str, mut depth: usize) -> usize {
    let characters: Vec<char> = line.chars().collect();
    let mut quote: Option<char> = None;
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if let Some(open) = quote {
            if character == open {
                quote = None;
            }
            index += 1;
            continue;
        }
        match character {
            '"' | '\'' => quote = Some(character),
            '<' => {
                if characters.get(index + 1) == Some(&'/') {
                    depth = depth.saturating_sub(1);
                    while index < characters.len() && characters[index] != '>' {
                        index += 1;
                    }
                } else if matches!(characters.get(index + 1), Some(next) if next.is_alphabetic() || *next == '>')
                {
                    let mut end = index + 1;
                    while end < characters.len() && characters[end] != '>' {
                        end += 1;
                    }
                    if characters.get(end.wrapping_sub(1)) != Some(&'/') {
                        depth += 1;
                    }
                    index = end;
                }
            }
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        index += 1;
    }
    depth
}
