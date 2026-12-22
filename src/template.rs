//! Parses element templates in rune source.
//!
//! An element expression is scanned from the raw source, lowered to the
//! neutral IR of [`crate::element`], and replaced by a marker expression.
//! The Python parser then reads ordinary Python, and the marker becomes an
//! [`crate::ast::Expr::Element`].
//!
//! A `<` that does not start a complete element is left alone, so a
//! comparison such as `n < 2` keeps its Python meaning.

use crate::element::{Attribute, AttributeValue, Node, Position};

/// The source with every element replaced by a marker, and the lowered
/// templates in marker order.
#[derive(Debug, Default)]
pub struct Extracted {
    pub source: String,
    pub templates: Vec<Vec<Node>>,
    pub raw: Vec<String>,
}

/// Replaces every element expression with `__rune_element_<n>__(0)`.
pub fn extract(source: &str) -> Extracted {
    let mut scanner = Scanner::new(source);
    let mut templates = Vec::new();
    let mut raw = Vec::new();
    let mut output = String::new();
    while let Some(character) = scanner.peek() {
        match character {
            '#' => scanner.copy_comment(&mut output),
            '"' | '\'' => scanner.copy_string(&mut output),
            '<' => {
                let saved = scanner.index;
                match scanner.tag() {
                    Some(nodes) => {
                        output.push_str(&marker(templates.len()));
                        templates.push(nodes);
                        raw.push(source[saved..scanner.index].to_string());
                    }
                    None => {
                        scanner.index = saved + 1;
                        output.push('<');
                    }
                }
            }
            _ => {
                output.push(character);
                scanner.index += character.len_utf8();
            }
        }
    }
    Extracted {
        source: output,
        templates,
        raw,
    }
}

pub fn marker(index: usize) -> String {
    format!("__rune_element_{index}__(0)")
}

/// A reader over rune source with a byte index.
struct Scanner<'a> {
    source: &'a str,
    index: usize,
}

#[derive(Clone, Copy)]
enum Closing<'a> {
    Tag(&'a str),
    Fragment,
}

impl<'a> Scanner<'a> {
    fn new(source: &'a str) -> Self {
        Self { source, index: 0 }
    }

    fn rest(&self) -> &'a str {
        &self.source[self.index..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let character = self.peek()?;
        self.index += character.len_utf8();
        Some(character)
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.rest().starts_with(prefix)
    }

    fn eat(&mut self, prefix: &str) -> bool {
        if self.starts_with(prefix) {
            self.index += prefix.len();
            true
        } else {
            false
        }
    }

    fn skip_inline(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\r')) {
            self.bump();
        }
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(character) if character.is_whitespace()) {
            self.bump();
        }
    }

    fn position(&self, index: usize) -> Position {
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

    fn line_indent(&self, index: usize) -> usize {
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
    fn copy_comment(&mut self, output: &mut String) {
        while let Some(character) = self.peek() {
            if character == '\n' {
                return;
            }
            output.push(character);
            self.index += character.len_utf8();
        }
    }

    /// Copies a Python string literal, including its quotes.
    fn copy_string(&mut self, output: &mut String) {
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
    fn tag(&mut self) -> Option<Vec<Node>> {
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

    fn children(&mut self, closing: Closing) -> Option<Vec<Node>> {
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

    fn closed(&mut self, closing: Closing) -> Option<bool> {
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

    fn text(&mut self) -> Option<Node> {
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

    fn name(&mut self) -> Option<String> {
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

    fn attributes(&mut self) -> Option<Vec<Attribute>> {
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

    fn string_literal(&mut self) -> Option<String> {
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

    fn block(&mut self) -> Option<Node> {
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

    fn word(&self, keyword: &str) -> bool {
        self.starts_with(keyword)
            && !self.rest()[keyword.len()..]
                .chars()
                .next()
                .is_some_and(|character| character.is_alphanumeric() || character == '_')
    }

    /// Reads `if <condition>:` and its bodies.
    fn condition(&mut self, position: Position) -> Option<Node> {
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
    fn loop_node(&mut self, position: Position) -> Option<Node> {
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
    fn header(&mut self) -> Option<String> {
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
    fn statement_body(&mut self, header_indent: usize) -> Option<Vec<Node>> {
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

    fn block_text(&mut self, multiline: bool, body_indent: usize) -> Option<Node> {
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

    fn next_content_indent(&self, mut index: usize) -> usize {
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
    fn matching_brace(&mut self) -> Option<usize> {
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

    fn skip_string(&mut self) -> Option<()> {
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

fn node(name: String, attributes: Vec<Attribute>, children: Vec<Node>, position: Position) -> Node {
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

fn reindent(source: &str, base: usize) -> String {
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
fn depth_after(line: &str, mut depth: usize) -> usize {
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

/// Normalizes spacing inside tags, never inside text or expressions.
fn normalize_tags(source: &str) -> String {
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

fn flush_space(output: &mut String, pending: &mut bool) {
    if *pending && !matches!(output.chars().last(), None | Some('<' | '/')) {
        output.push(' ');
    }
    *pending = false;
}

fn normalize_text(raw: &str) -> String {
    if !raw.contains('\n') {
        return raw.to_string();
    }
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn split_for(header: &str) -> Option<(String, String)> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn zero() -> Position {
        Position::new(0, 0)
    }

    fn tag(name: &str, children: Vec<Node>) -> Node {
        tag_with(name, Vec::new(), children)
    }

    fn tag_with(name: &str, attributes: Vec<Attribute>, children: Vec<Node>) -> Node {
        Node::Element {
            tag: name.to_string(),
            attributes,
            children,
            position: zero(),
        }
    }

    fn component(name: &str, props: Vec<Attribute>, children: Vec<Node>) -> Node {
        Node::Component {
            name: name.to_string(),
            props,
            children,
            position: zero(),
        }
    }

    fn text(value: &str) -> Node {
        Node::Text {
            value: value.to_string(),
            position: zero(),
        }
    }

    fn expression(source: &str) -> Node {
        Node::Expression {
            source: source.to_string(),
            position: zero(),
        }
    }

    fn condition(condition: &str, then_body: Vec<Node>, else_body: Vec<Node>) -> Node {
        Node::Condition {
            condition: condition.to_string(),
            then_body,
            else_body,
            position: zero(),
        }
    }

    fn loop_node(target: &str, iterable: &str, body: Vec<Node>) -> Node {
        Node::Loop {
            target: target.to_string(),
            iterable: iterable.to_string(),
            body,
            position: zero(),
        }
    }

    fn attribute(name: &str, value: Option<AttributeValue>) -> Attribute {
        Attribute {
            name: name.to_string(),
            value,
        }
    }

    fn shape(nodes: &[Node]) -> Vec<Node> {
        nodes.iter().map(shape_node).collect()
    }

    fn shape_node(node: &Node) -> Node {
        match node {
            Node::Element {
                tag,
                attributes,
                children,
                ..
            } => Node::Element {
                tag: tag.clone(),
                attributes: attributes.clone(),
                children: shape(children),
                position: zero(),
            },
            Node::Component {
                name,
                props,
                children,
                ..
            } => Node::Component {
                name: name.clone(),
                props: props.clone(),
                children: shape(children),
                position: zero(),
            },
            Node::Text { value, .. } => text(value),
            Node::Expression { source, .. } => expression(source),
            Node::Condition {
                condition: value,
                then_body,
                else_body,
                ..
            } => condition(value, shape(then_body), shape(else_body)),
            Node::Loop {
                target,
                iterable,
                body,
                ..
            } => loop_node(target, iterable, shape(body)),
        }
    }

    fn one(source: &str) -> Vec<Node> {
        let extracted = extract(source);
        assert_eq!(
            extracted.templates.len(),
            1,
            "expected one template, source: {:?}",
            extracted.source
        );
        extracted.templates.into_iter().next().unwrap()
    }

    #[test]
    fn test_tidy_trims_trailing_whitespace() {
        assert_eq!(tidy("<p>hi</p>  \n  <b>x</b>\t"), "<p>hi</p>\n<b>x</b>");
    }

    #[test]
    fn test_tidy_keeps_an_aligned_template() {
        assert_eq!(tidy("<p>\n  Hello\n</p>"), "<p>\n    Hello\n</p>");
    }

    #[test]
    fn test_tidy_indents_statement_bodies() {
        let source = "<header>\n  {\n      if user.is_admin:\n          <AdminBadge />\n      else:\n          <UserBadge />\n  }\n</header>";
        let expected = "<header>\n    {\n        if user.is_admin:\n            <AdminBadge />\n        else:\n            <UserBadge />\n    }\n</header>";
        assert_eq!(tidy(source), expected);
    }

    #[test]
    fn test_tidy_at_aligns_on_a_base_indent() {
        assert_eq!(
            tidy_at("<p>\n            <b>x</b>\n        </p>", 4),
            "<p>\n        <b>x</b>\n    </p>"
        );
    }

    #[test]
    fn test_tidy_at_keeps_relative_indentation() {
        assert_eq!(
            tidy_at("<header>\n      <p>hi</p>\n  </header>", 0),
            "<header>\n    <p>hi</p>\n</header>"
        );
    }

    #[test]
    fn test_tidy_collapses_spaces_between_attributes() {
        assert_eq!(
            tidy("<p   class=\"a\"   disabled  >hi</p>"),
            "<p class=\"a\" disabled>hi</p>"
        );
        assert_eq!(tidy("<br   />"), "<br />");
    }

    #[test]
    fn test_tidy_keeps_expression_spaces() {
        assert_eq!(tidy("<p class={a + b} >"), "<p class={a + b}>");
    }

    #[test]
    fn test_tidy_keeps_text_spacing() {
        assert_eq!(tidy("<p>a   b</p>"), "<p>a   b</p>");
    }

    #[test]
    fn test_tidy_drops_blank_lines() {
        assert_eq!(tidy("<p>\n\n  Hello\n\n</p>"), "<p>\n    Hello\n</p>");
    }

    #[test]
    fn test_tidy_keeps_one_line_per_tag() {
        assert_eq!(
            tidy("<header>\n  <p>hi</p>\n  <b>x</b>\n</header>"),
            "<header>\n    <p>hi</p>\n    <b>x</b>\n</header>"
        );
    }

    #[test]
    fn test_tidy_squeezes_spaces_before_a_tag_end() {
        assert_eq!(tidy("<p >hi</p >"), "<p>hi</p>");
        assert_eq!(tidy("<input value={x} >"), "<input value={x}>");
    }

    #[test]
    fn test_tidy_keeps_a_greater_than_in_text() {
        assert_eq!(tidy("<p>a > b and 1 < 2</p>"), "<p>a > b and 1 < 2</p>");
    }

    #[test]
    fn test_tidy_keeps_a_greater_than_in_an_attribute_string() {
        assert_eq!(tidy("<p class=\"a>b\" ></p>"), "<p class=\"a>b\"></p>");
    }

    #[test]
    fn test_extract_reads_an_element_with_text() {
        let nodes = one("def Message():\n    return <p>No users</p>\n");
        assert_eq!(shape(&nodes), vec![tag("p", vec![text("No users")])]);
    }

    #[test]
    fn test_extract_replaces_the_template_with_a_marker() {
        let extracted = extract("x = <p>hi</p>\ny = 1\n");
        assert_eq!(extracted.source, "x = __rune_element_0__(0)\ny = 1\n");
        assert_eq!(extracted.templates.len(), 1);
    }

    #[test]
    fn test_extract_reads_every_attribute_form() {
        let nodes = one("x = <input class=\"field\" value={value} disabled />\n");
        assert_eq!(
            shape(&nodes),
            vec![tag_with(
                "input",
                vec![
                    attribute("class", Some(AttributeValue::Text("field".to_string()))),
                    attribute(
                        "value",
                        Some(AttributeValue::Expression("value".to_string()))
                    ),
                    attribute("disabled", None),
                ],
                Vec::new()
            )]
        );
    }

    #[test]
    fn test_extract_reads_a_component() {
        let nodes = one("x = <AdminBadge size={large} />\n");
        assert_eq!(
            shape(&nodes),
            vec![component(
                "AdminBadge",
                vec![attribute(
                    "size",
                    Some(AttributeValue::Expression("large".to_string()))
                )],
                Vec::new()
            )]
        );
    }

    #[test]
    fn test_extract_reads_a_fragment() {
        let nodes = one("x = <><dt>{name}</dt><dd>{value}</dd></>\n");
        assert_eq!(
            shape(&nodes),
            vec![
                tag("dt", vec![expression("name")]),
                tag("dd", vec![expression("value")]),
            ]
        );
    }

    #[test]
    fn test_extract_reads_an_empty_fragment() {
        let nodes = one("x = <></>\n");
        assert!(nodes.is_empty());
    }

    #[test]
    fn test_extract_reads_a_self_closing_element() {
        let nodes = one("x = <br />\n");
        assert_eq!(shape(&nodes), vec![tag("br", Vec::new())]);
    }

    #[test]
    fn test_extract_normalizes_multiline_text() {
        let nodes = one("x = <p>\n  Hello\n  world\n</p>\n");
        assert_eq!(shape(&nodes), vec![tag("p", vec![text("Hello world")])]);
    }

    #[test]
    fn test_extract_keeps_inline_text_between_elements() {
        let nodes = one("x = <div><p>a</p> <p>b</p></div>\n");
        assert_eq!(
            shape(&nodes),
            vec![tag(
                "div",
                vec![
                    tag("p", vec![text("a")]),
                    text(" "),
                    tag("p", vec![text("b")])
                ]
            )]
        );
    }

    #[test]
    fn test_extract_reads_a_condition() {
        let source = "def Header(user):\n    return <header>\n        {\n            if user.is_admin:\n                <AdminBadge />\n            else:\n                <UserBadge />\n        }\n    </header>\n";
        let nodes = one(source);
        assert_eq!(
            shape(&nodes),
            vec![tag(
                "header",
                vec![condition(
                    "user.is_admin",
                    vec![component("AdminBadge", Vec::new(), Vec::new())],
                    vec![component("UserBadge", Vec::new(), Vec::new())],
                )]
            )]
        );
    }

    #[test]
    fn test_extract_reads_a_loop() {
        let source = "def UserList(users):\n    return <ul>\n        {\n            for user in users:\n                <li>{user.name}</li>\n        }\n    </ul>\n";
        let nodes = one(source);
        assert_eq!(
            shape(&nodes),
            vec![tag(
                "ul",
                vec![loop_node(
                    "user",
                    "users",
                    vec![tag("li", vec![expression("user.name")])]
                )]
            )]
        );
    }

    #[test]
    fn test_extract_reads_nested_control_flow() {
        let source = "def Dashboard(user, users):\n    return <main>\n        <h1>{user.name}</h1>\n        {\n            if not users:\n                <p>No users</p>\n            else:\n                <ul>\n                    {\n                        for index, member in enumerate(users):\n                            <li>{index + 1}: {member.name}</li>\n                    }\n                </ul>\n        }\n    </main>\n";
        let nodes = one(source);
        let Node::Element {
            tag: main_tag,
            children,
            ..
        } = &nodes[0]
        else {
            panic!("expected a main element");
        };
        assert_eq!(main_tag, "main");
        assert_eq!(
            shape(std::slice::from_ref(&children[0])),
            vec![tag("h1", vec![expression("user.name")])]
        );
        let Node::Condition {
            condition: tested,
            then_body,
            else_body,
            ..
        } = &children[1]
        else {
            panic!("expected a condition");
        };
        assert_eq!(tested, "not users");
        assert_eq!(shape(then_body), vec![tag("p", vec![text("No users")])]);
        let Node::Element {
            tag: ul_tag,
            children: ul_children,
            ..
        } = &else_body[0]
        else {
            panic!("expected an ul element");
        };
        assert_eq!(ul_tag, "ul");
        assert_eq!(
            shape(std::slice::from_ref(&ul_children[0])),
            vec![loop_node(
                "index, member",
                "enumerate(users)",
                vec![tag(
                    "li",
                    vec![
                        expression("index + 1"),
                        text(": "),
                        expression("member.name"),
                    ]
                )]
            )]
        );
    }

    #[test]
    fn test_extract_keeps_python_comparisons() {
        for source in ["if n < 2:\n    return n\n", "x = a<b\n"] {
            let extracted = extract(source);
            assert!(extracted.templates.is_empty(), "source: {source:?}");
            assert_eq!(extracted.source, source);
        }
    }

    #[test]
    fn test_extract_ignores_templates_in_strings_and_comments() {
        let source = "x = \"<p>hi</p>\"\n# <p>hi</p>\n";
        let extracted = extract(source);
        assert!(extracted.templates.is_empty());
        assert_eq!(extracted.source, source);
    }

    #[test]
    fn test_extract_keeps_an_incomplete_element() {
        let source = "x = <p>unclosed\n";
        let extracted = extract(source);
        assert!(extracted.templates.is_empty());
        assert_eq!(extracted.source, source);
    }

    #[test]
    fn test_extract_rejects_a_mismatched_closing_tag() {
        let source = "x = <p>hi</q>\n";
        let extracted = extract(source);
        assert!(extracted.templates.is_empty());
    }

    #[test]
    fn test_extract_reads_several_templates() {
        let extracted = extract("a = <p>1</p>\nb = <q>2</q>\n");
        assert_eq!(extracted.templates.len(), 2);
        assert_eq!(
            extracted.source,
            "a = __rune_element_0__(0)\nb = __rune_element_1__(0)\n"
        );
    }

    #[test]
    fn test_extract_positions_are_one_based() {
        let nodes = one("def f():\n    return <p>Hello {x}</p>\n");
        let Node::Element {
            position, children, ..
        } = &nodes[0]
        else {
            panic!("expected an element");
        };
        assert_eq!(*position, Position::new(2, 12));
        assert_eq!(
            children[0],
            Node::Text {
                value: "Hello ".to_string(),
                position: Position::new(2, 15)
            }
        );
        assert_eq!(
            children[1],
            Node::Expression {
                source: "x".to_string(),
                position: Position::new(2, 21)
            }
        );
    }

    #[test]
    fn test_extract_positions_of_a_condition() {
        let source = "def Header(user):\n    return <header>\n        {\n            if user.is_admin:\n                <AdminBadge />\n        }\n    </header>\n";
        let nodes = one(source);
        let Node::Element { children, .. } = &nodes[0] else {
            panic!("expected an element");
        };
        let Node::Condition { position, .. } = &children[0] else {
            panic!("expected a condition");
        };
        assert_eq!(*position, Position::new(3, 9));
    }
}
