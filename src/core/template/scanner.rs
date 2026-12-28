use super::*;

/// A reader over rune source with a byte index.
pub struct Scanner<'a> {
    pub source: &'a str,
    pub index: usize,
}

#[derive(Clone, Copy)]
pub enum Closing<'a> {
    Tag(&'a str),
    Fragment,
}

impl<'a> Scanner<'a> {
    pub fn new(source: &'a str) -> Self {
        Self { source, index: 0 }
    }

    pub fn rest(&self) -> &'a str {
        &self.source[self.index..]
    }

    pub fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    pub fn bump(&mut self) -> Option<char> {
        let character = self.peek()?;
        self.index += character.len_utf8();
        Some(character)
    }

    pub fn starts_with(&self, prefix: &str) -> bool {
        self.rest().starts_with(prefix)
    }

    pub fn eat(&mut self, prefix: &str) -> bool {
        if self.starts_with(prefix) {
            self.index += prefix.len();
            true
        } else {
            false
        }
    }

    pub fn skip_inline(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\r')) {
            self.bump();
        }
    }

    pub fn skip_space(&mut self) {
        while matches!(self.peek(), Some(character) if character.is_whitespace()) {
            self.bump();
        }
    }

    pub fn position(&self, index: usize) -> Position {
        let before = &self.source[..index];
        let line = before.matches('\n').count() + 1;
        let column = before
            .rsplit('\n')
            .next()
            .map(|line| line.chars().count())
            .unwrap_or(0)
            + 1;
        Position::new(line, column)
    }

    pub fn line_indent(&self, index: usize) -> usize {
        let start = self.source[..index]
            .rfind('\n')
            .map(|position| position + 1)
            .unwrap_or(0);
        self.source[start..]
            .chars()
            .take_while(|character| *character == ' ')
            .count()
    }

    /// Copies a Python comment, from `#` to the end of the line.
    pub fn copy_comment(&mut self, output: &mut String) {
        while let Some(character) = self.peek() {
            if character == '\n' {
                return;
            }
            output.push(character);
            self.index += character.len_utf8();
        }
    }

    /// Copies a Python string literal, including its quotes.
    pub fn copy_string(&mut self, output: &mut String) {
        let Some(quote) = self.peek() else {
            return;
        };
        let triple = self.rest().starts_with(&format!("{quote}{quote}{quote}"));
        let delimiter = if triple { 3 } else { 1 };
        for _ in 0..delimiter {
            output.push(self.bump().expect("the delimiter was peeked"));
        }
        while let Some(character) = self.peek() {
            if character == '\\' {
                output.push(self.bump().expect("the escape was peeked"));
                if let Some(escaped) = self.bump() {
                    output.push(escaped);
                }
                continue;
            }
            if triple {
                if self.rest().starts_with(&format!("{quote}{quote}{quote}")) {
                    for _ in 0..3 {
                        output.push(self.bump().expect("the delimiter was peeked"));
                    }
                    return;
                }
            } else if character == quote {
                output.push(self.bump().expect("the quote was peeked"));
                return;
            }
            output.push(self.bump().expect("the character was peeked"));
        }
    }

    /// Reads one element or fragment. Returns `None` and leaves the index
    /// unchanged when the text is not a complete element.
    pub fn tag(&mut self) -> Option<Vec<Node>> {
        let start = self.index;
        let position = self.position(start);
        if !self.eat("<") {
            self.index = start;
            return None;
        }
        if self.eat(">") {
            return self.children(Closing::Fragment);
        }
        let name = self.name()?;
        let attributes = self.attributes()?;
        if self.eat("/>") {
            return Some(vec![node(name, attributes, Vec::new(), position)]);
        }
        if !self.eat(">") {
            self.index = start;
            return None;
        }
        let children = self.children(Closing::Tag(&name))?;
        Some(vec![node(name, attributes, children, position)])
    }

    pub fn children(&mut self, closing: Closing) -> Option<Vec<Node>> {
        let mut nodes = Vec::new();
        loop {
            if self.closed(closing)? {
                return Some(nodes);
            }
            match self.peek()? {
                '<' => nodes.extend(self.tag()?),
                '{' => nodes.push(self.block()?),
                _ => {
                    if let Some(node) = self.text() {
                        nodes.push(node);
                    }
                }
            }
        }
    }

    pub fn closed(&mut self, closing: Closing) -> Option<bool> {
        match closing {
            Closing::Fragment => {
                if self.eat("</>") {
                    Some(true)
                } else {
                    Some(false)
                }
            }
            Closing::Tag(name) => {
                if !self.starts_with("</") {
                    return Some(false);
                }
                let start = self.index;
                self.index += 2;
                self.skip_inline();
                let found = self.name();
                self.skip_inline();
                if found.as_deref() == Some(name) && self.eat(">") {
                    Some(true)
                } else {
                    self.index = start;
                    None
                }
            }
        }
    }

    pub fn text(&mut self) -> Option<Node> {
        let start = self.index;
        let position = self.position(start);
        while let Some(character) = self.peek() {
            if character == '<' || character == '{' {
                break;
            }
            self.bump();
        }
        let value = normalize_text(&self.source[start..self.index]);
        if value.is_empty() {
            return None;
        }
        Some(Node::Text { value, position })
    }

    pub fn name(&mut self) -> Option<String> {
        let first = self.peek()?;
        if !(first.is_alphabetic() || first == '_') {
            return None;
        }
        let mut name = String::new();
        while let Some(character) = self.peek() {
            if character.is_alphanumeric() || character == '_' {
                name.push(character);
                self.bump();
            } else {
                break;
            }
        }
        Some(name)
    }

    pub fn attributes(&mut self) -> Option<Vec<Attribute>> {
        let mut attributes = Vec::new();
        loop {
            self.skip_space();
            if self.starts_with("/>") || self.starts_with(">") {
                return Some(attributes);
            }
            let name = self.name()?;
            self.skip_inline();
            let value = if self.eat("=") {
                self.skip_inline();
                match self.peek()? {
                    '{' => {
                        self.bump();
                        let start = self.index;
                        let end = self.matching_brace()?;
                        let source = self.source[start..end].trim().to_string();
                        self.index = end + 1;
                        Some(AttributeValue::Expression(source))
                    }
                    '"' | '\'' => Some(AttributeValue::Text(self.string_literal()?)),
                    _ => return None,
                }
            } else {
                None
            };
            attributes.push(Attribute { name, value });
        }
    }

    pub fn string_literal(&mut self) -> Option<String> {
        let quote = self.bump()?;
        let mut value = String::new();
        loop {
            let character = self.bump()?;
            if character == quote {
                return Some(value);
            }
            if character == '\\' {
                let escaped = self.bump()?;
                value.push(match escaped {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
            } else {
                value.push(character);
            }
        }
    }

    pub fn block(&mut self) -> Option<Node> {
        let start = self.index;
        let position = self.position(start);
        if !self.eat("{") {
            return None;
        }
        self.skip_space();
        if self.word("if") {
            return self.condition(position);
        }
        if self.word("for") {
            return self.loop_node(position);
        }
        let content = self.index;
        let end = self.matching_brace()?;
        let source = self.source[content..end].trim().to_string();
        self.index = end + 1;
        Some(Node::Expression { source, position })
    }

    pub fn word(&self, keyword: &str) -> bool {
        self.starts_with(keyword)
            && !self.rest()[keyword.len()..]
                .chars()
                .next()
                .is_some_and(|character| character.is_alphanumeric() || character == '_')
    }

    /// Reads `if <condition>:` and its bodies.
    pub fn condition(&mut self, position: Position) -> Option<Node> {
        self.eat("if");
        let indent = self.line_indent(self.index);
        let condition = self.header()?;
        let then_body = self.statement_body(indent)?;
        self.skip_space();
        let else_body = if self.eat("else:") {
            self.statement_body(indent)?
        } else {
            Vec::new()
        };
        self.skip_space();
        if !self.eat("}") {
            return None;
        }
        Some(Node::Condition {
            condition,
            then_body,
            else_body,
            position,
        })
    }

    /// Reads `for <target> in <iterable>:` and its body.
    pub fn loop_node(&mut self, position: Position) -> Option<Node> {
        self.eat("for");
        let indent = self.line_indent(self.index);
        let header = self.header()?;
        let (target, iterable) = split_for(&header)?;
        let body = self.statement_body(indent)?;
        self.skip_space();
        if !self.eat("}") {
            return None;
        }
        Some(Node::Loop {
            target,
            iterable,
            body,
            position,
        })
    }

    /// Reads a statement header up to its top-level colon and consumes it.
    pub fn header(&mut self) -> Option<String> {
        let start = self.index;
        let mut depth = 0usize;
        while let Some(character) = self.peek() {
            match character {
                '"' | '\'' => self.skip_string()?,
                '(' | '[' | '{' => {
                    depth += 1;
                    self.bump();
                }
                ')' | ']' | '}' => {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1;
                    self.bump();
                }
                ':' if depth == 0 => {
                    let header = self.source[start..self.index].trim().to_string();
                    self.bump();
                    return Some(header);
                }
                '\n' if depth == 0 => return None,
                _ => {
                    self.bump();
                }
            }
        }
        None
    }

    /// Parses the children of an `if`/`else`/`for` header.
    pub fn statement_body(&mut self, header_indent: usize) -> Option<Vec<Node>> {
        self.skip_inline();
        let multiline = if self.peek() == Some('\n') {
            self.skip_space();
            true
        } else {
            false
        };
        let body_indent = if multiline {
            self.line_indent(self.index)
        } else {
            usize::MAX
        };
        let mut nodes = Vec::new();
        loop {
            if multiline {
                self.skip_space();
                match self.peek()? {
                    '}' => return Some(nodes),
                    _ => {}
                }
                let indent = self.line_indent(self.index);
                if indent < body_indent || (indent <= header_indent && self.starts_with("else:")) {
                    return Some(nodes);
                }
            } else {
                self.skip_inline();
                if self.peek()? == '}' || self.starts_with("else:") {
                    return Some(nodes);
                }
            }
            match self.peek()? {
                '<' => nodes.extend(self.tag()?),
                '{' => nodes.push(self.block()?),
                _ => {
                    if let Some(node) = self.block_text(multiline, body_indent) {
                        nodes.push(node);
                    }
                }
            }
        }
    }

    pub fn block_text(&mut self, multiline: bool, body_indent: usize) -> Option<Node> {
        let start = self.index;
        let position = self.position(start);
        while let Some(character) = self.peek() {
            if matches!(character, '<' | '{' | '}') {
                break;
            }
            if multiline
                && character == '\n'
                && self.next_content_indent(self.index + 1) < body_indent
            {
                break;
            }
            self.bump();
        }
        if self.index == start {
            return None;
        }
        let raw = &self.source[start..self.index];
        if raw.trim().is_empty() {
            return None;
        }
        Some(Node::Text {
            value: normalize_text(raw),
            position,
        })
    }

    pub fn next_content_indent(&self, mut index: usize) -> usize {
        let bytes = self.source.as_bytes();
        loop {
            let mut indent = 0;
            while index < bytes.len() && bytes[index] == b' ' {
                indent += 1;
                index += 1;
            }
            if index < bytes.len() && bytes[index] == b'\n' {
                index += 1;
                continue;
            }
            return indent;
        }
    }

    /// Index of the `}` that closes the current brace, skipping strings.
    pub fn matching_brace(&mut self) -> Option<usize> {
        let mut depth = 1usize;
        while let Some(character) = self.peek() {
            match character {
                '"' | '\'' => self.skip_string()?,
                '{' => {
                    depth += 1;
                    self.bump();
                }
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(self.index);
                    }
                    self.bump();
                }
                _ => {
                    self.bump();
                }
            }
        }
        None
    }

    pub fn skip_string(&mut self) -> Option<()> {
        let quote = self.bump()?;
        let triple = self.starts_with(&format!("{quote}{quote}"));
        if triple {
            self.index += 2;
        }
        loop {
            let character = self.bump()?;
            if character == '\\' {
                self.bump()?;
                continue;
            }
            if triple {
                if character == quote && self.starts_with(&format!("{quote}{quote}")) {
                    self.index += 2;
                    return Some(());
                }
            } else if character == quote {
                return Some(());
            }
        }
    }
}

pub fn node(
    name: String,
    attributes: Vec<Attribute>,
    children: Vec<Node>,
    position: Position,
) -> Node {
    if name
        .chars()
        .next()
        .is_some_and(|character| character.is_uppercase())
    {
        Node::Component {
            name,
            props: attributes,
            children,
            position,
        }
    } else {
        Node::Element {
            tag: name,
            attributes,
            children,
            position,
        }
    }
}
