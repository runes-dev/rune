#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Int(i64),
    Name(String),
    Def,
    If,
    Else,
    Return,
    Plus,
    Minus,
    Lt,
    LParen,
    RParen,
    Colon,
    Arrow,
    Indent,
    Dedent,
    Newline,
    Eof,
}

pub fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let mut lexer = Lexer::new();
    for (number, line) in source.lines().enumerate() {
        lexer.push_line(line, number + 1)?;
    }
    lexer.finish()
}

#[derive(Default)]
struct Lexer {
    tokens: Vec<Token>,
    indents: Vec<usize>,
}

impl Lexer {
    fn new() -> Self {
        Self {
            indents: vec![0],
            ..Self::default()
        }
    }

    fn push_line(&mut self, line: &str, number: usize) -> Result<(), String> {
        let content = strip_comment(line).trim_end();
        if content.trim().is_empty() {
            return Ok(());
        }
        let indent = content.len() - content.trim_start_matches(' ').len();
        self.adjust_indent(indent, number)?;
        self.push_words(content[indent..].trim(), number)?;
        self.tokens.push(Token::Newline);
        Ok(())
    }

    fn adjust_indent(&mut self, indent: usize, number: usize) -> Result<(), String> {
        let current = *self.indents.last().expect("indent stack is never empty");
        if indent > current {
            self.indents.push(indent);
            self.tokens.push(Token::Indent);
        } else if indent < current {
            while self.indents.len() > 1 && indent < *self.indents.last().expect("stack") {
                self.indents.pop();
                self.tokens.push(Token::Dedent);
            }
            if indent != *self.indents.last().expect("stack") {
                return Err(format!("line {number}: inconsistent indent"));
            }
        }
        Ok(())
    }

    fn push_words(&mut self, text: &str, number: usize) -> Result<(), String> {
        let chars = text.char_indices().peekable();
        let mut chars = chars;
        while let Some((index, ch)) = chars.next() {
            match ch {
                ' ' | '\t' | '\r' => {}
                '+' => self.tokens.push(Token::Plus),
                '-' => self.push_minus(&mut chars),
                '<' => self.tokens.push(Token::Lt),
                '(' => self.tokens.push(Token::LParen),
                ')' => self.tokens.push(Token::RParen),
                ':' => self.tokens.push(Token::Colon),
                c if c.is_ascii_digit() => self.push_int(c, &mut chars),
                c if c.is_ascii_alphabetic() || c == '_' => self.push_word(c, &mut chars),
                c => return Err(format!("line {number}, byte {index}: unexpected '{c}'")),
            }
        }
        Ok(())
    }

    fn push_minus(&mut self, chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>) {
        if chars.peek().is_some_and(|(_, ch)| *ch == '>') {
            chars.next();
            self.tokens.push(Token::Arrow);
        } else {
            self.tokens.push(Token::Minus);
        }
    }

    fn push_int(
        &mut self,
        first: char,
        chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    ) {
        let mut value = i64::from(first as u8 - b'0');
        while let Some((_, ch)) = chars.peek() {
            if ch.is_ascii_digit() {
                value = value * 10 + i64::from(*ch as u8 - b'0');
                chars.next();
            } else {
                break;
            }
        }
        self.tokens.push(Token::Int(value));
    }

    fn push_word(
        &mut self,
        first: char,
        chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    ) {
        let mut word = String::from(first);
        while let Some((_, ch)) = chars.peek() {
            if ch.is_ascii_alphanumeric() || *ch == '_' {
                word.push(*ch);
                chars.next();
            } else {
                break;
            }
        }
        self.tokens.push(keyword(&word));
    }

    fn finish(mut self) -> Result<Vec<Token>, String> {
        while self.indents.len() > 1 {
            self.indents.pop();
            self.tokens.push(Token::Dedent);
        }
        self.tokens.push(Token::Eof);
        Ok(self.tokens)
    }
}

fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(index) => &line[..index],
        None => line,
    }
}

fn keyword(word: &str) -> Token {
    match word {
        "def" => Token::Def,
        "if" => Token::If,
        "else" => Token::Else,
        "return" => Token::Return,
        _ => Token::Name(word.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tokenize_emits_indent_and_dedent() {
        let tokens = tokenize("def f():\n    return 1\nprint(2)\n").unwrap();
        assert_eq!(
            tokens,
            vec![
                Token::Def,
                Token::Name("f".into()),
                Token::LParen,
                Token::RParen,
                Token::Colon,
                Token::Newline,
                Token::Indent,
                Token::Return,
                Token::Int(1),
                Token::Newline,
                Token::Dedent,
                Token::Name("print".into()),
                Token::LParen,
                Token::Int(2),
                Token::RParen,
                Token::Newline,
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_tokenize_rejects_inconsistent_indent() {
        assert!(tokenize("if x:\n    return 1\n  return 2\n").is_err());
    }

    #[test]
    fn test_tokenize_ignores_comments() {
        let tokens = tokenize("print(1) # note\n").unwrap();
        assert_eq!(tokens[0], Token::Name("print".into()));
        assert_eq!(tokens.last(), Some(&Token::Eof));
    }
}
