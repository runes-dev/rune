pub use crate::core::element::Node;
pub use crate::core::syntax::ast::{self, BinaryOp, Expr, Function, Item, Stmt};
pub use crate::core::syntax::lexer::{self, Token};

pub fn parse(source: &str) -> Result<Vec<Item>, String> {
    let extracted = crate::core::template::extract(source);
    let tokens = lexer::tokenize(&extracted.source)?;
    let mut parser = Parser::new(tokens, extracted.templates);
    parser.program()
}

/// Parses one Python expression, the form kept inside an element template.
pub fn parse_expression(source: &str) -> Result<Expr, String> {
    let extracted = crate::core::template::extract(source);
    let tokens = lexer::tokenize(&extracted.source)?;
    let mut parser = Parser::new(tokens, extracted.templates);
    let value = parser.expression()?;
    parser.skip_newlines();
    parser.expect(&Token::Eof)?;
    Ok(value)
}

/// Splits the inside of an f-string field into its expression, its
/// `!r` or `!s` conversion and its format spec.
fn split_format_spec(source: &str) -> (String, Option<char>, Option<String>) {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let characters: Vec<char> = source.chars().collect();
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
            '\'' | '"' => quote = Some(character),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '!' if depth == 0 && characters.get(index + 1) != Some(&'=') => {
                let expression: String = characters[..index].iter().collect();
                let rest: String = characters[index + 1..].iter().collect();
                let (conversion, spec) = match rest.split_once(':') {
                    Some((conversion, spec)) => (conversion, Some(spec.to_string())),
                    None => (rest.as_str(), None),
                };
                return (expression, conversion.chars().next(), spec);
            }
            ':' if depth == 0 => {
                let expression: String = characters[..index].iter().collect();
                let spec: String = characters[index + 1..].iter().collect();
                return (expression, None, Some(spec));
            }
            _ => {}
        }
        index += 1;
    }
    (source.to_string(), None, None)
}

/// Builds the statement for `targets = value`.
fn assign_statement(targets: Vec<Expr>, value: Expr) -> Stmt {
    if let [target] = targets.as_slice() {
        match target {
            Expr::Name(name) => {
                return Stmt::Assign {
                    name: name.clone(),
                    value,
                }
            }
            Expr::Attribute {
                value: object,
                name,
            } => {
                if let Expr::Name(object) = &**object {
                    return Stmt::SetAttribute {
                        object: object.clone(),
                        name: name.clone(),
                        value,
                    };
                }
            }
            Expr::Subscript {
                value: object,
                index,
            } => {
                if let Expr::Name(object) = &**object {
                    return Stmt::SetSubscript {
                        object: object.clone(),
                        index: (**index).clone(),
                        value,
                    };
                }
            }
            _ => {}
        }
    }
    Stmt::AssignTargets { targets, value }
}

#[derive(Clone, PartialEq)]
enum Annotation {
    Plain,
    Str,
    List,
    Class(String),
}

#[derive(Default)]
struct Parameters {
    names: Vec<String>,
    defaults: Vec<Option<Expr>>,
    keyword_only: Vec<String>,
    vararg: Option<String>,
    kwarg: Option<String>,
    string_parameters: Vec<String>,
    list_parameters: Vec<String>,
    instance_parameters: Vec<(String, String)>,
}

struct Parser {
    tokens: Vec<Token>,
    templates: Vec<Vec<Node>>,
    position: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>, templates: Vec<Vec<Node>>) -> Self {
        Self {
            tokens,
            templates,
            position: 0,
        }
    }

    fn program(&mut self) -> Result<Vec<Item>, String> {
        let mut items = Vec::new();
        loop {
            self.skip_newlines();
            match self.peek() {
                Token::Eof => return Ok(items),
                Token::Def => items.push(Item::Function(self.function()?)),
                Token::Class => items.push(Item::Class(self.class()?)),
                _ => items.push(Item::Stmt(self.statement()?)),
            }
        }
    }

    fn function(&mut self) -> Result<Function, String> {
        self.expect(&Token::Def)?;
        let name = self.take_name()?;
        self.expect(&Token::LParen)?;
        let parameters = self.parameters()?;
        self.expect(&Token::RParen)?;
        if self.peek() == &Token::Arrow {
            self.advance();
            self.skip_annotation()?;
        }
        self.header()?;
        let body = self.body()?;
        Ok(Function {
            name,
            parameters: parameters.names,
            defaults: parameters.defaults,
            keyword_only: parameters.keyword_only,
            vararg: parameters.vararg,
            kwarg: parameters.kwarg,
            string_parameters: parameters.string_parameters,
            list_parameters: parameters.list_parameters,
            instance_parameters: parameters.instance_parameters,
            body,
        })
    }

    fn parameters(&mut self) -> Result<Parameters, String> {
        let mut parameters = Parameters::default();
        let mut keyword_only = false;
        while self.peek() != &Token::RParen {
            if self.peek() == &Token::Star {
                self.advance();
                keyword_only = true;
                if matches!(self.peek(), Token::Name(_)) {
                    parameters.vararg = Some(self.take_name()?);
                }
            } else if self.peek() == &Token::StarStar {
                self.advance();
                parameters.kwarg = Some(self.take_name()?);
            } else {
                let name = self.take_name()?;
                let mut annotation = Annotation::Plain;
                if self.peek() == &Token::Colon {
                    self.advance();
                    annotation = self.skip_annotation()?;
                }
                let default = if self.peek() == &Token::Eq {
                    self.advance();
                    Some(self.expression()?)
                } else {
                    None
                };
                if keyword_only {
                    parameters.keyword_only.push(name.clone());
                }
                parameters.names.push(name.clone());
                parameters.defaults.push(default);
                match annotation {
                    Annotation::Str => parameters.string_parameters.push(name),
                    Annotation::List => parameters.list_parameters.push(name),
                    Annotation::Class(class) => parameters.instance_parameters.push((name, class)),
                    Annotation::Plain => {}
                }
            }
            if self.peek() == &Token::Comma {
                self.advance();
            } else {
                break;
            }
        }
        Ok(parameters)
    }

    /// Skips one annotation, including subscripts such as `list[str]`.
    /// Skips one annotation and reports the type the ABI carries.
    fn skip_annotation(&mut self) -> Result<Annotation, String> {
        let mut annotation = match self.peek() {
            Token::Name(name) if name == "str" => Annotation::Str,
            Token::Name(name) if name == "list" => Annotation::List,
            Token::Name(name) => Annotation::Class(name.clone()),
            _ => Annotation::Plain,
        };
        self.take_name()?;
        while self.peek() == &Token::LBracket {
            self.advance();
            self.skip_annotation()?;
            while self.peek() == &Token::Comma {
                self.advance();
                self.skip_annotation()?;
            }
            self.expect(&Token::RBracket)?;
        }
        if matches!(annotation, Annotation::List)
            && !matches!(
                self.tokens.get(self.position.wrapping_sub(1)),
                Some(Token::RBracket)
            )
        {
            annotation = Annotation::Plain;
        }
        Ok(annotation)
    }

    fn class(&mut self) -> Result<ast::Class, String> {
        self.expect(&Token::Class)?;
        let name = self.take_name()?;
        let mut bases = Vec::new();
        if self.peek() == &Token::LParen {
            self.advance();
            while self.peek() != &Token::RParen {
                bases.push(self.take_name()?);
                if self.peek() == &Token::Comma {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(&Token::RParen)?;
        }
        self.header()?;
        let mut methods = Vec::new();
        let mut attributes = Vec::new();
        loop {
            self.skip_newlines();
            if self.peek() == &Token::Dedent || self.peek() == &Token::Eof {
                break;
            }
            if self.peek() == &Token::Pass {
                self.advance();
                self.end_statement()?;
                continue;
            }
            if self.peek() != &Token::Def {
                let name = self.take_name()?;
                self.expect(&Token::Eq)?;
                let value = self.expression()?;
                self.end_statement()?;
                attributes.push((name, value));
                continue;
            }
            methods.push(self.function()?);
        }
        if self.peek() == &Token::Dedent {
            self.advance();
        }
        Ok(ast::Class {
            name,
            bases,
            attributes,
            methods,
        })
    }
}
pub mod expr;
pub mod stmt;
#[cfg(test)]
mod tests;
