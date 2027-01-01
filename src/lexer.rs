#[derive(Clone, Debug, PartialEq)]
pub enum FStringPart {
    Text(String),
    Expression(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Int(i64),
    Float(f64),
    String(String),
    FString(Vec<FStringPart>),
    Name(String),
    Def,
    Class,
    If,
    Else,
    Elif,
    For,
    In,
    While,
    Break,
    Continue,
    Pass,
    And,
    Or,
    Not,
    Try,
    Except,
    Finally,
    Raise,
    Lambda,
    Assert,
    Del,
    With,
    Global,
    Nonlocal,
    Import,
    From,
    Return,
    Plus,
    PlusEq,
    Minus,
    MinusEq,
    Star,
    StarStar,
    StarStarEq,
    StarEq,
    Slash,
    SlashSlash,
    SlashSlashEq,
    SlashEq,
    Percent,
    PercentEq,
    Lt,
    Gt,
    Le,
    Ge,
    EqEq,
    Ne,
    Eq,
    ColonEq,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Dot,
    Arrow,
    Indent,
    Dedent,
    /// The end of a source line, carrying the number of the line that ended.
    ///
    /// A traceback needs the line a statement sits on, and the lexer is the
    /// only place that still counts them.
    Newline(usize),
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
            // A blank line carries no statement, but it still ends a line, and
            // the parser counts lines from these tokens. Skipping it would
            // leave every later statement one line short.
            self.tokens.push(Token::Newline(number));
            return Ok(());
        }
        let indent = content.len() - content.trim_start_matches(' ').len();
        self.adjust_indent(indent, number)?;
        self.push_words(content[indent..].trim(), number)?;
        self.tokens.push(Token::Newline(number));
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
                '+' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::PlusEq);
                    } else {
                        self.tokens.push(Token::Plus);
                    }
                }
                '-' => self.push_minus(&mut chars),
                '*' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '*') {
                        chars.next();
                        if chars.peek().is_some_and(|(_, c)| *c == '=') {
                            chars.next();
                            self.tokens.push(Token::StarStarEq);
                        } else {
                            self.tokens.push(Token::StarStar);
                        }
                    } else if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::StarEq);
                    } else {
                        self.tokens.push(Token::Star);
                    }
                }
                '/' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '/') {
                        chars.next();
                        if chars.peek().is_some_and(|(_, c)| *c == '=') {
                            chars.next();
                            self.tokens.push(Token::SlashSlashEq);
                        } else {
                            self.tokens.push(Token::SlashSlash);
                        }
                    } else if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::SlashEq);
                    } else {
                        self.tokens.push(Token::Slash);
                    }
                }
                '%' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::PercentEq);
                    } else {
                        self.tokens.push(Token::Percent);
                    }
                }
                '<' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::Le);
                    } else if chars.peek().is_some_and(|(_, c)| *c == '>') {
                        chars.next();
                        self.tokens.push(Token::Ne);
                    } else {
                        self.tokens.push(Token::Lt);
                    }
                }
                '>' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::Ge);
                    } else {
                        self.tokens.push(Token::Gt);
                    }
                }
                '=' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::EqEq);
                    } else {
                        self.tokens.push(Token::Eq);
                    }
                }
                '!' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::Ne);
                    } else {
                        return Err(format!("line {number}, byte {index}: unexpected '{ch}'"));
                    }
                }
                '(' => self.tokens.push(Token::LParen),
                ')' => self.tokens.push(Token::RParen),
                '[' => self.tokens.push(Token::LBracket),
                ']' => self.tokens.push(Token::RBracket),
                '{' => self.tokens.push(Token::LBrace),
                '}' => self.tokens.push(Token::RBrace),
                ',' => self.tokens.push(Token::Comma),
                ':' => {
                    if chars.peek().is_some_and(|(_, c)| *c == '=') {
                        chars.next();
                        self.tokens.push(Token::ColonEq);
                    } else {
                        self.tokens.push(Token::Colon);
                    }
                }
                '.' => self.tokens.push(Token::Dot),
                '"' | '\'' => self.push_string(ch, &mut chars, number, index)?,
                c if c.is_ascii_digit() => self.push_int(c, &mut chars),
                c if c.is_ascii_alphabetic() || c == '_' => {
                    if c == 'f' && matches!(chars.peek(), Some((_, '"' | '\''))) {
                        let (_, quote) = chars.next().expect("the quote was peeked");
                        self.push_fstring(quote, &mut chars, number, index)?;
                    } else {
                        self.push_word(c, &mut chars);
                    }
                }
                c => return Err(format!("line {number}, byte {index}: unexpected '{c}'")),
            }
        }
        Ok(())
    }

    fn push_fstring(
        &mut self,
        quote: char,
        chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
        number: usize,
        index: usize,
    ) -> Result<(), String> {
        let mut parts = Vec::new();
        let mut text = String::new();
        loop {
            let Some((_, ch)) = chars.next() else {
                return Err(format!(
                    "line {number}, byte {index}: unterminated f-string"
                ));
            };
            if ch == quote {
                if !text.is_empty() {
                    parts.push(FStringPart::Text(text));
                }
                self.tokens.push(Token::FString(parts));
                return Ok(());
            }
            match ch {
                '\\' => {
                    push_escape(chars, &mut text, number, index)?;
                }
                '{' if chars.peek().is_some_and(|(_, next)| *next == '{') => {
                    chars.next();
                    text.push('{');
                }
                '}' if chars.peek().is_some_and(|(_, next)| *next == '}') => {
                    chars.next();
                    text.push('}');
                }
                '{' => {
                    if !text.is_empty() {
                        parts.push(FStringPart::Text(std::mem::take(&mut text)));
                    }
                    parts.push(FStringPart::Expression(
                        self.fstring_expression(chars, number)?,
                    ));
                }
                other => text.push(other),
            }
        }
    }

    fn fstring_expression(
        &mut self,
        chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
        number: usize,
    ) -> Result<String, String> {
        let mut source = String::new();
        let mut depth = 1usize;
        let mut quote: Option<char> = None;
        loop {
            let Some((_, ch)) = chars.next() else {
                return Err(format!("line {number}: unterminated f-string expression"));
            };
            if let Some(open) = quote {
                source.push(ch);
                if ch == '\\' {
                    if let Some((_, escaped)) = chars.next() {
                        source.push(escaped);
                    }
                    continue;
                }
                if ch == open {
                    quote = None;
                }
                continue;
            }
            match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    source.push(ch);
                }
                '{' => {
                    depth += 1;
                    source.push(ch);
                }
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        // Keep the source text as written: `f"{x = }"` reuses it.
                        return Ok(source);
                    }
                    source.push(ch);
                }
                other => source.push(other),
            }
        }
    }

    fn push_minus(&mut self, chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>) {
        match chars.peek() {
            Some((_, '>')) => {
                chars.next();
                self.tokens.push(Token::Arrow);
            }
            Some((_, '=')) => {
                chars.next();
                self.tokens.push(Token::MinusEq);
            }
            _ => self.tokens.push(Token::Minus),
        }
    }

    fn push_string(
        &mut self,
        quote: char,
        chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
        number: usize,
        index: usize,
    ) -> Result<(), String> {
        let mut value = String::new();
        while let Some((_, ch)) = chars.next() {
            if ch == quote {
                self.tokens.push(Token::String(value));
                return Ok(());
            }
            if ch == '\\' {
                push_escape(chars, &mut value, number, index)?;
            } else {
                value.push(ch);
            }
        }
        Err(format!("line {number}, byte {index}: unterminated string"))
    }

    fn push_int(
        &mut self,
        first: char,
        chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    ) {
        let mut text = String::from(first);
        let mut is_float = false;
        while let Some((_, ch)) = chars.peek() {
            if ch.is_ascii_digit() {
                text.push(*ch);
                chars.next();
            } else {
                break;
            }
        }
        if chars.peek().is_some_and(|(_, ch)| *ch == '.')
            && chars
                .clone()
                .nth(1)
                .is_some_and(|(_, ch)| ch.is_ascii_digit())
        {
            is_float = true;
            text.push('.');
            chars.next();
            while let Some((_, ch)) = chars.peek() {
                if ch.is_ascii_digit() {
                    text.push(*ch);
                    chars.next();
                } else {
                    break;
                }
            }
        }
        if chars.peek().is_some_and(|(_, ch)| *ch == 'e' || *ch == 'E') {
            let mut lookahead = chars.clone();
            lookahead.next();
            let mut exponent = String::from("e");
            if let Some((_, sign @ ('+' | '-'))) = lookahead.peek().copied() {
                exponent.push(sign);
                lookahead.next();
            }
            if lookahead.peek().is_some_and(|(_, ch)| ch.is_ascii_digit()) {
                is_float = true;
                chars.next();
                if chars.peek().is_some_and(|(_, ch)| *ch == '+' || *ch == '-') {
                    chars.next();
                }
                while let Some((_, ch)) = chars.peek() {
                    if ch.is_ascii_digit() {
                        exponent.push(*ch);
                        chars.next();
                    } else {
                        break;
                    }
                }
                text.push_str(&exponent);
            }
        }
        if is_float {
            let value: f64 = text.parse().expect("the text is a float literal");
            self.tokens.push(Token::Float(value));
        } else {
            let value: i64 = text.parse().expect("the text is an int literal");
            self.tokens.push(Token::Int(value));
        }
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

/// Drops a trailing comment, ignoring `#` inside a string literal.
/// Consumes one escape and appends the character it stands for.
///
/// A numeric escape reads the digits it needs before the single character
/// table applies, so `\x41` becomes `A` instead of the three characters
/// `x41`.
fn push_escape(
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    value: &mut String,
    number: usize,
    index: usize,
) -> Result<(), String> {
    let Some((_, escaped)) = chars.next() else {
        return Err(format!("line {number}, byte {index}: unterminated string"));
    };
    if let Some(character) = numeric_escape(escaped, chars, number, index)? {
        value.push(character);
        return Ok(());
    }
    value.push(escape_character(escaped));
    Ok(())
}

/// Reads the digits a numeric escape names and returns the character they
/// stand for, or `None` when the escape is not numeric.
///
/// `\x` and `\u` take a fixed number of hexadecimal digits, `\U` takes eight
/// and an octal escape takes up to three, stopping at the first character
/// that is not a digit. A malformed escape is an error rather than a silent
/// wrong character.
fn numeric_escape(
    escaped: char,
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    number: usize,
    index: usize,
) -> Result<Option<char>, String> {
    let (width, radix) = match escaped {
        'x' => (2, 16),
        'u' => (4, 16),
        'U' => (8, 16),
        '0'..='7' => (3, 8),
        _ => return Ok(None),
    };
    let mut value: u32 = 0;
    let mut read = 0;
    // An octal escape starts with the digit that follows the backslash, which
    // the caller already consumed.
    if escaped.is_ascii_digit() {
        value = escaped.to_digit(radix).unwrap_or(0);
        read = 1;
    }
    while read < width {
        let Some((_, candidate)) = chars.peek() else {
            break;
        };
        let Some(digit) = candidate.to_digit(radix) else {
            break;
        };
        value = value * radix + digit;
        read += 1;
        chars.next();
    }
    // An octal escape takes whatever digits follow, up to three; the fixed
    // width escapes require all of theirs.
    let fixed = !escaped.is_ascii_digit();
    if read == 0 || (fixed && read != width) {
        return Err(format!(
            "line {number}, byte {index}: malformed \\{} escape",
            if fixed {
                escaped.to_string()
            } else {
                String::new()
            }
        ));
    }
    let Some(character) = char::from_u32(value) else {
        return Err(format!(
            "line {number}, byte {index}: escape is not a character"
        ));
    };
    Ok(Some(character))
}

/// Maps the character after a backslash to the character the escape stands
/// for. Numeric escapes are read by `numeric_escape` before this table.
fn escape_character(escaped: char) -> char {
    match escaped {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'a' => '\u{7}',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'v' => '\u{b}',
        '\\' => '\\',
        '"' => '"',
        '\'' => '\'',
        '{' => '{',
        '}' => '}',
        other => other,
    }
}

fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut characters = line.char_indices();
    while let Some((index, ch)) = characters.next() {
        match quote {
            Some(open) => {
                if ch == '\\' {
                    characters.next();
                } else if ch == open {
                    quote = None;
                }
            }
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                '#' => return &line[..index],
                _ => {}
            },
        }
    }
    line
}

fn keyword(word: &str) -> Token {
    match word {
        "def" => Token::Def,
        "class" => Token::Class,
        "if" => Token::If,
        "elif" => Token::Elif,
        "else" => Token::Else,
        "for" => Token::For,
        "in" => Token::In,
        "while" => Token::While,
        "break" => Token::Break,
        "continue" => Token::Continue,
        "pass" => Token::Pass,
        "and" => Token::And,
        "or" => Token::Or,
        "not" => Token::Not,
        "try" => Token::Try,
        "except" => Token::Except,
        "finally" => Token::Finally,
        "raise" => Token::Raise,
        "lambda" => Token::Lambda,
        "assert" => Token::Assert,
        "del" => Token::Del,
        "with" => Token::With,
        "global" => Token::Global,
        "import" => Token::Import,
        "from" => Token::From,
        "nonlocal" => Token::Nonlocal,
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
                Token::Newline(1),
                Token::Indent,
                Token::Return,
                Token::Int(1),
                Token::Newline(2),
                Token::Dedent,
                Token::Name("print".into()),
                Token::LParen,
                Token::Int(2),
                Token::RParen,
                Token::Newline(3),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn test_tokenize_rejects_inconsistent_indent() {
        assert!(tokenize("if x:\n    return 1\n  return 2\n").is_err());
    }

    #[test]
    fn test_tokenize_reads_an_fstring() {
        let tokens = tokenize("f\"hi {name}!\"\n").unwrap();
        assert_eq!(
            tokens[0],
            Token::FString(vec![
                FStringPart::Text("hi ".to_string()),
                FStringPart::Expression("name".to_string()),
                FStringPart::Text("!".to_string()),
            ])
        );
    }

    #[test]
    fn test_tokenize_reads_escaped_braces_in_an_fstring() {
        let tokens = tokenize("f\"{{x}}\"\n").unwrap();
        assert_eq!(
            tokens[0],
            Token::FString(vec![FStringPart::Text("{x}".to_string())])
        );
    }

    #[test]
    fn test_tokenize_reads_a_brace_inside_an_fstring_expression() {
        let tokens = tokenize("f\"{items[0]}\"\n").unwrap();
        assert_eq!(
            tokens[0],
            Token::FString(vec![FStringPart::Expression("items[0]".to_string())])
        );
    }

    #[test]
    fn test_tokenize_rejects_an_unterminated_fstring() {
        assert!(tokenize("f\"abc\n").is_err());
    }

    #[test]
    fn test_tokenize_ignores_comments() {
        let tokens = tokenize("print(1) # note\n").unwrap();
        assert_eq!(tokens[0], Token::Name("print".into()));
        assert_eq!(tokens.last(), Some(&Token::Eof));
    }

    #[test]
    fn test_tokenize_keeps_a_hash_inside_a_string() {
        let tokens = tokenize("print(\"# not a comment\") # real\n").unwrap();
        assert_eq!(tokens[2], Token::String("# not a comment".to_string()));
        assert_eq!(tokens.last(), Some(&Token::Eof));
    }

    #[test]
    fn test_tokenize_reads_the_walrus_operator() {
        let tokens = tokenize("if (n := 10):\n    pass\n").unwrap();
        assert!(tokens.contains(&Token::ColonEq));
        assert!(!tokens.contains(&Token::Eq));
    }

    #[test]
    fn test_tokenize_reads_a_float_literal() {
        assert_eq!(tokenize("3.14\n").unwrap()[0], Token::Float(3.14));
    }

    #[test]
    fn test_tokenize_reads_an_exponent_float_literal() {
        assert_eq!(tokenize("1e3\n").unwrap()[0], Token::Float(1000.0));
        assert_eq!(tokenize("2.5e-1\n").unwrap()[0], Token::Float(0.25));
    }

    #[test]
    #[test]
    fn test_string_escapes_cover_the_control_characters() {
        // CPython maps every single character escape; `\r` used to fall
        // through to the literal letter, so `'\r'` held an `r`.
        assert_eq!(escape_character('r'), '\r');
        assert_eq!(escape_character('a'), '\u{7}');
        assert_eq!(escape_character('b'), '\u{8}');
        assert_eq!(escape_character('f'), '\u{c}');
        assert_eq!(escape_character('v'), '\u{b}');
        assert_eq!(escape_character('n'), '\n');
        assert_eq!(escape_character('t'), '\t');
    }

    #[test]
    fn test_numeric_escapes_name_the_character_they_write() {
        // `\x41` used to become the three characters `x41`, because only the
        // single character escapes were mapped.
        let tokens = tokenize("'\\x41'\n").unwrap();
        assert!(matches!(&tokens[0], Token::String(value) if value == "A"));
        let tokens = tokenize("'\\101'\n").unwrap();
        assert!(matches!(&tokens[0], Token::String(value) if value == "A"));
        let tokens = tokenize("'\\u0041'\n").unwrap();
        assert!(matches!(&tokens[0], Token::String(value) if value == "A"));
        let tokens = tokenize("'\\U00000041'\n").unwrap();
        assert!(matches!(&tokens[0], Token::String(value) if value == "A"));
    }

    #[test]
    fn test_an_octal_escape_takes_up_to_three_digits() {
        // `\777` names U+01FF, one character over two bytes, like CPython.
        let tokens = tokenize("'\\777'\n").unwrap();
        assert!(matches!(
            &tokens[0],
            Token::String(value) if value.chars().count() == 1
        ));
        let tokens = tokenize("'\\1\\2'\n").unwrap();
        assert!(matches!(
            &tokens[0],
            Token::String(value) if value.chars().count() == 2
        ));
    }

    #[test]
    fn test_a_truncated_numeric_escape_is_an_error() {
        // CPython rejects a truncated `\x` escape rather than guessing.
        assert!(tokenize("'\\x4'\n").is_err());
        assert!(tokenize("'\\u00'\n").is_err());
    }

    #[test]
    fn test_an_unknown_escape_keeps_its_literal_character() {
        assert_eq!(escape_character('q'), 'q');
    }

    fn test_tokenize_keeps_a_dot_after_an_int_when_no_digit_follows() {
        let tokens = tokenize("1 .name\n").unwrap();
        assert_eq!(tokens[0], Token::Int(1));
        assert_eq!(tokens[1], Token::Dot);
    }

    #[test]
    fn test_tokenize_reads_the_arithmetic_operators() {
        let tokens = tokenize("a * b / c // d % e ** f\n").unwrap();
        let kinds: Vec<Token> = tokens
            .into_iter()
            .filter(|token| {
                matches!(
                    token,
                    Token::Star
                        | Token::Slash
                        | Token::SlashSlash
                        | Token::Percent
                        | Token::StarStar
                )
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                Token::Star,
                Token::Slash,
                Token::SlashSlash,
                Token::Percent,
                Token::StarStar,
            ]
        );
    }

    #[test]
    fn test_tokenize_reads_the_comparison_operators() {
        let tokens = tokenize("a < b > c <= d >= e == f != g\n").unwrap();
        let kinds: Vec<Token> = tokens
            .into_iter()
            .filter(|token| {
                matches!(
                    token,
                    Token::Lt | Token::Gt | Token::Le | Token::Ge | Token::EqEq | Token::Ne
                )
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                Token::Lt,
                Token::Gt,
                Token::Le,
                Token::Ge,
                Token::EqEq,
                Token::Ne,
            ]
        );
    }

    #[test]
    fn test_tokenize_rejects_a_bare_bang() {
        assert!(tokenize("!x\n").is_err());
    }

    #[test]
    fn test_tokenize_reads_loop_keywords() {
        let tokens = tokenize("for x in xs:\n    while x:\n        x = x - 1\n").unwrap();
        assert_eq!(tokens[0], Token::For);
        assert_eq!(tokens[2], Token::In);
        assert!(tokens.contains(&Token::While));
    }
}
