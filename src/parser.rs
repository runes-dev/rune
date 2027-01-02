use crate::ast::{self, BinaryOp, Expr, Function, Item, Stmt};
use crate::element::Node;
use crate::lexer::{self, Token};

pub fn parse(source: &str) -> Result<Vec<Item>, String> {
    let extracted = crate::template::extract(source);
    let tokens = lexer::tokenize(&extracted.source)?;
    let mut parser = Parser::new(tokens, extracted.templates);
    parser.program()
}

/// Parses one Python expression, the form kept inside an element template.
pub fn parse_expression(source: &str) -> Result<Expr, String> {
    let extracted = crate::template::extract(source);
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
    /// The line the token at `position` sits on, counted from the `Newline`
    /// tokens the lexer emits.
    line: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>, templates: Vec<Vec<Node>>) -> Self {
        Self {
            tokens,
            templates,
            position: 0,
            line: 1,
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
        let body = self.suite()?;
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
        let (methods, attributes) = self.class_suite()?;
        Ok(ast::Class {
            name,
            bases,
            attributes,
            methods,
        })
    }

    fn statement(&mut self) -> Result<Stmt, String> {
        match self.peek() {
            Token::If => self.conditional(),
            Token::For => self.for_loop(),
            Token::While => self.while_loop(),
            Token::Break => {
                self.advance();
                self.end_statement()?;
                Ok(Stmt::Break)
            }
            Token::Continue => {
                self.advance();
                self.end_statement()?;
                Ok(Stmt::Continue)
            }
            Token::Pass => {
                self.advance();
                self.end_statement()?;
                Ok(Stmt::Pass)
            }
            Token::Try => self.try_statement(),
            Token::Def => Ok(Stmt::FunctionDef(self.function()?)),
            Token::Import => {
                self.advance();
                let module = self.dotted_name()?;
                let alias = if matches!(self.peek(), Token::Name(word) if word == "as") {
                    self.advance();
                    Some(self.take_name()?)
                } else {
                    None
                };
                self.end_statement()?;
                Ok(Stmt::Import { module, alias })
            }
            Token::From => {
                self.advance();
                let mut level = 0;
                while self.peek() == &Token::Dot {
                    self.advance();
                    level += 1;
                }
                let module = if level > 0 && self.peek() == &Token::Import {
                    String::new()
                } else {
                    self.dotted_name()?
                };
                self.expect(&Token::Import)?;
                if self.peek() == &Token::Star {
                    self.advance();
                    self.end_statement()?;
                    return Ok(Stmt::FromImport {
                        module,
                        level,
                        names: Vec::new(),
                        star: true,
                    });
                }
                let mut names = Vec::new();
                loop {
                    let name = self.take_name()?;
                    let alias = if matches!(self.peek(), Token::Name(word) if word == "as") {
                        self.advance();
                        Some(self.take_name()?)
                    } else {
                        None
                    };
                    names.push((name, alias));
                    if self.peek() == &Token::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.end_statement()?;
                Ok(Stmt::FromImport {
                    module,
                    level,
                    names,
                    star: false,
                })
            }
            Token::Global | Token::Nonlocal => {
                let global = self.peek() == &Token::Global;
                self.advance();
                let mut names = vec![self.take_name()?];
                while self.peek() == &Token::Comma {
                    self.advance();
                    names.push(self.take_name()?);
                }
                self.end_statement()?;
                Ok(if global {
                    Stmt::Global(names)
                } else {
                    Stmt::Nonlocal(names)
                })
            }
            Token::With => {
                self.advance();
                let mut items = Vec::new();
                loop {
                    let value = self.expression()?;
                    let name = if matches!(self.peek(), Token::Name(word) if word == "as") {
                        self.advance();
                        Some(self.take_name()?)
                    } else {
                        None
                    };
                    items.push((value, name));
                    if self.peek() == &Token::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.header()?;
                let body = self.suite()?;
                Ok(Stmt::With { items, body })
            }
            Token::Del => {
                self.advance();
                let name = self.take_name()?;
                self.end_statement()?;
                Ok(Stmt::Del(name))
            }
            Token::Assert => {
                self.advance();
                let condition = self.expression()?;
                let message = if self.peek() == &Token::Comma {
                    self.advance();
                    Some(self.expression()?)
                } else {
                    None
                };
                self.end_statement()?;
                Ok(Stmt::Assert { condition, message })
            }
            Token::Raise => {
                // The line is read before the keyword is consumed, because a
                // traceback names the line the raise sits on.
                let line = self.line;
                self.advance();
                let value = if matches!(self.peek(), Token::Newline(_)) {
                    None
                } else {
                    Some(self.expression()?)
                };
                self.end_statement()?;
                Ok(Stmt::Raise(value, line))
            }
            Token::Return => {
                self.advance();
                // `return a, b` returns a tuple.
                let value = self.loose_expression()?;
                self.end_statement()?;
                Ok(Stmt::Return(value))
            }
            _ => self.expression_statement(),
        }
    }

    /// An expression, an assignment, a chained assignment or an
    /// augmented assignment.
    fn expression_statement(&mut self) -> Result<Stmt, String> {
        let first = self.loose_expression()?;
        if let Some(op) = self.augmented_operator() {
            self.advance();
            let value = self.expression()?;
            self.end_statement()?;
            return Ok(match first {
                Expr::Name(name) => Stmt::AugAssign { name, op, value },
                target @ (Expr::Subscript { .. } | Expr::Attribute { .. }) => {
                    Stmt::AugAssignTarget { target, op, value }
                }
                _ => return Err("invalid augmented assignment target".to_string()),
            });
        }
        if self.peek() != &Token::Eq {
            self.end_statement()?;
            return Ok(Stmt::Expr(first));
        }
        let mut targets = Vec::new();
        let mut current = first;
        while self.peek() == &Token::Eq {
            self.advance();
            targets.push(current);
            current = self.loose_expression()?;
        }
        self.end_statement()?;
        Ok(assign_statement(targets, current))
    }

    fn augmented_operator(&self) -> Option<BinaryOp> {
        match self.peek() {
            Token::PlusEq => Some(BinaryOp::Add),
            Token::MinusEq => Some(BinaryOp::Sub),
            Token::StarEq => Some(BinaryOp::Mul),
            Token::SlashEq => Some(BinaryOp::Div),
            Token::SlashSlashEq => Some(BinaryOp::FloorDiv),
            Token::PercentEq => Some(BinaryOp::Mod),
            Token::StarStarEq => Some(BinaryOp::Pow),
            _ => None,
        }
    }

    /// A bare comma-separated expression, as on both sides of an assignment.
    fn loose_expression(&mut self) -> Result<Expr, String> {
        let first = self.expression()?;
        if self.peek() != &Token::Comma {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.peek() == &Token::Comma {
            self.advance();
            if matches!(
                self.peek(),
                Token::Newline(_) | Token::Eq | Token::Eof | Token::RParen
            ) {
                break;
            }
            items.push(self.expression()?);
        }
        Ok(Expr::Tuple(items))
    }

    fn try_statement(&mut self) -> Result<Stmt, String> {
        self.expect(&Token::Try)?;
        self.header()?;
        let body = self.suite()?;
        let mut handlers = Vec::new();
        while self.peek() == &Token::Except {
            self.advance();
            let exception = if self.peek() == &Token::Colon {
                None
            } else {
                Some(self.expression()?)
            };
            let name = if matches!(self.peek(), Token::Name(word) if word == "as") {
                self.advance();
                Some(self.take_name()?)
            } else {
                None
            };
            self.header()?;
            let handler_body = self.suite()?;
            handlers.push(ast::Handler {
                exception,
                name,
                body: handler_body,
            });
        }
        let else_body = if self.peek() == &Token::Else {
            self.advance();
            self.header()?;
            self.suite()?
        } else {
            Vec::new()
        };
        let finally_body = if self.peek() == &Token::Finally {
            self.advance();
            self.header()?;
            self.suite()?
        } else {
            Vec::new()
        };
        if handlers.is_empty() && finally_body.is_empty() {
            return Err("try needs an except or a finally clause".to_string());
        }
        Ok(Stmt::Try {
            body,
            handlers,
            else_body,
            finally_body,
        })
    }

    /// A dotted module name such as `a.b.c`.
    fn dotted_name(&mut self) -> Result<String, String> {
        let mut name = self.take_name()?;
        while self.peek() == &Token::Dot {
            self.advance();
            name.push('.');
            name.push_str(&self.take_name()?);
        }
        Ok(name)
    }

    fn for_loop(&mut self) -> Result<Stmt, String> {
        self.expect(&Token::For)?;
        let mut target = self.take_name()?;
        while self.peek() == &Token::Comma {
            self.advance();
            target.push_str(", ");
            target.push_str(&self.take_name()?);
        }
        self.expect(&Token::In)?;
        let iterable = self.expression()?;
        self.header()?;
        let body = self.suite()?;
        let else_body = self.loop_else()?;
        Ok(Stmt::For {
            target,
            iterable,
            body,
            else_body,
        })
    }

    /// The optional `else` clause after a loop body.
    fn loop_else(&mut self) -> Result<Vec<Stmt>, String> {
        if self.peek() != &Token::Else {
            return Ok(Vec::new());
        }
        self.advance();
        self.header()?;
        self.suite()
    }

    fn while_loop(&mut self) -> Result<Stmt, String> {
        self.expect(&Token::While)?;
        let condition = self.expression()?;
        self.header()?;
        let body = self.suite()?;
        let else_body = self.loop_else()?;
        Ok(Stmt::While {
            condition,
            body,
            else_body,
        })
    }

    fn conditional(&mut self) -> Result<Stmt, String> {
        self.expect(&Token::If)?;
        let condition = self.expression()?;
        self.header()?;
        let then_body = self.suite()?;
        let else_body = self.conditional_tail()?;
        Ok(Stmt::If {
            condition,
            then_body,
            else_body,
        })
    }

    /// The `elif` and `else` clauses after an `if` body.
    fn conditional_tail(&mut self) -> Result<Vec<Stmt>, String> {
        if self.peek() == &Token::Elif {
            self.advance();
            let condition = self.expression()?;
            self.header()?;
            let then_body = self.suite()?;
            let else_body = self.conditional_tail()?;
            return Ok(vec![Stmt::If {
                condition,
                then_body,
                else_body,
            }]);
        }
        if self.peek() == &Token::Else {
            self.advance();
            self.header()?;
            return self.suite();
        }
        Ok(Vec::new())
    }

    /// Consumes the colon that opens a suite. What follows is either a
    /// statement on the same line or an indented block, which `suite` tells
    /// apart; `header` itself only owns the colon.
    fn header(&mut self) -> Result<(), String> {
        self.expect(&Token::Colon)
    }

    /// The statements after a colon, either on the same line or indented.
    ///
    /// CPython accepts both `if x: return 1` and an indented block; the
    /// lexer only emits indentation tokens across lines, so a colon followed
    /// by a statement on the same line ends at the next newline instead.
    fn suite(&mut self) -> Result<Vec<Stmt>, String> {
        if matches!(self.peek(), Token::Newline(_)) {
            self.expect_newline()?;
            self.expect(&Token::Indent)?;
            return self.body();
        }
        if matches!(self.peek(), Token::Newline(_) | Token::Eof) {
            return Ok(Vec::new());
        }
        // The statement consumes its own newline, so the inline suite holds
        // one statement: the next token opens the following line, which
        // belongs to the clause tail or the next statement.
        let statements = vec![self.statement()?];
        // The lexer closes every open indent level at the end of the file,
        // and an inline suite never opened one, so those closers belong to
        // nothing and are dropped here.
        while self.peek() == &Token::Dedent {
            self.advance();
        }
        Ok(statements)
    }

    /// The class body: methods and class attributes, either on the same line
    /// as the colon or indented below it.
    fn class_suite(&mut self) -> Result<(Vec<Function>, Vec<(String, Expr)>), String> {
        let mut methods = Vec::new();
        let mut attributes = Vec::new();
        if !matches!(self.peek(), Token::Newline(_)) {
            // An inline body holds one item and ends at the newline its
            // statement already consumed; CPython allows only simple
            // statements there, so `class A: x = 1` is the whole form.
            self.class_member(&mut methods, &mut attributes)?;
            if matches!(self.peek(), Token::Newline(_)) {
                self.advance();
            }
            return Ok((methods, attributes));
        }
        self.expect_newline()?;
        self.expect(&Token::Indent)?;
        loop {
            self.skip_newlines();
            if self.peek() == &Token::Dedent || self.peek() == &Token::Eof {
                break;
            }
            self.class_member(&mut methods, &mut attributes)?;
        }
        if self.peek() == &Token::Dedent {
            self.advance();
        }
        Ok((methods, attributes))
    }

    /// One class member: a method definition, a class attribute, or `pass`.
    fn class_member(
        &mut self,
        methods: &mut Vec<Function>,
        attributes: &mut Vec<(String, Expr)>,
    ) -> Result<(), String> {
        if self.peek() == &Token::Pass {
            self.advance();
            return self.end_statement();
        }
        if self.peek() != &Token::Def {
            let name = self.take_name()?;
            self.expect(&Token::Eq)?;
            let value = self.expression()?;
            self.end_statement()?;
            attributes.push((name, value));
            return Ok(());
        }
        methods.push(self.function()?);
        Ok(())
    }

    fn body(&mut self) -> Result<Vec<Stmt>, String> {
        let mut statements = Vec::new();
        loop {
            self.skip_newlines();
            if self.peek() == &Token::Dedent || self.peek() == &Token::Eof {
                break;
            }
            statements.push(self.statement()?);
        }
        if self.peek() == &Token::Dedent {
            self.advance();
        }
        Ok(statements)
    }

    fn expression(&mut self) -> Result<Expr, String> {
        let value = self.or_expr()?;
        if self.peek() == &Token::ColonEq {
            self.advance();
            let Expr::Name(target) = value else {
                return Err("cannot use assignment expression here".to_string());
            };
            return Ok(Expr::Named {
                target,
                value: Box::new(self.expression()?),
            });
        }
        if self.peek() == &Token::If {
            self.advance();
            let condition = self.or_expr()?;
            self.expect(&Token::Else)?;
            let else_value = self.expression()?;
            return Ok(Expr::Conditional {
                condition: Box::new(condition),
                then_value: Box::new(value),
                else_value: Box::new(else_value),
            });
        }
        Ok(value)
    }

    fn or_expr(&mut self) -> Result<Expr, String> {
        let mut left = self.and_expr()?;
        while self.peek() == &Token::Or {
            self.advance();
            left = Expr::Or {
                left: Box::new(left),
                right: Box::new(self.and_expr()?),
            };
        }
        Ok(left)
    }

    fn and_expr(&mut self) -> Result<Expr, String> {
        let mut left = self.not_expr()?;
        while self.peek() == &Token::And {
            self.advance();
            left = Expr::And {
                left: Box::new(left),
                right: Box::new(self.not_expr()?),
            };
        }
        Ok(left)
    }

    fn not_expr(&mut self) -> Result<Expr, String> {
        if self.peek() == &Token::Not {
            self.advance();
            return Ok(Expr::Not(Box::new(self.not_expr()?)));
        }
        self.comparison()
    }

    /// One or more comparisons. `a < b < c` becomes `a < b and b < c`.
    fn comparison(&mut self) -> Result<Expr, String> {
        let mut left = self.additive()?;
        let mut chained: Option<Expr> = None;
        loop {
            let op = match self.peek() {
                Token::Lt => BinaryOp::Lt,
                Token::Gt => BinaryOp::Gt,
                Token::Le => BinaryOp::Le,
                Token::Ge => BinaryOp::Ge,
                Token::EqEq => BinaryOp::Eq,
                Token::Ne => BinaryOp::Ne,
                Token::In => BinaryOp::In,
                Token::Not if self.tokens.get(self.position + 1) == Some(&Token::In) => {
                    self.advance();
                    BinaryOp::NotIn
                }
                _ => break,
            };
            self.advance();
            let right = self.additive()?;
            let comparison = ast::binary(op, left.clone(), right.clone());
            chained = Some(match chained {
                None => comparison,
                Some(previous) => Expr::And {
                    left: Box::new(previous),
                    right: Box::new(comparison),
                },
            });
            left = right;
        }
        Ok(chained.unwrap_or(left))
    }

    fn additive(&mut self) -> Result<Expr, String> {
        let mut left = self.multiplicative()?;
        while matches!(self.peek(), Token::Plus | Token::Minus) {
            let op = if self.peek() == &Token::Plus {
                BinaryOp::Add
            } else {
                BinaryOp::Sub
            };
            self.advance();
            left = ast::binary(op, left, self.multiplicative()?);
        }
        Ok(left)
    }

    fn multiplicative(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        while matches!(
            self.peek(),
            Token::Star | Token::Slash | Token::SlashSlash | Token::Percent
        ) {
            let op = match self.peek() {
                Token::Star => BinaryOp::Mul,
                Token::Slash => BinaryOp::Div,
                Token::SlashSlash => BinaryOp::FloorDiv,
                Token::Percent => BinaryOp::Mod,
                _ => unreachable!(),
            };
            self.advance();
            left = ast::binary(op, left, self.unary()?);
        }
        Ok(left)
    }

    /// Unary minus binds looser than `**`, as in Python: `-2 ** 2` is -4.
    fn unary(&mut self) -> Result<Expr, String> {
        if self.peek() == &Token::Minus {
            self.advance();
            let value = self.unary()?;
            return Ok(Expr::Neg(Box::new(value)));
        }
        self.power()
    }

    fn power(&mut self) -> Result<Expr, String> {
        let left = self.primary()?;
        if self.peek() == &Token::StarStar {
            self.advance();
            let right = self.unary()?;
            return Ok(ast::binary(BinaryOp::Pow, left, right));
        }
        Ok(left)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let value = match self.peek().clone() {
            Token::Int(value) => {
                self.advance();
                ast::int(value)
            }
            Token::Float(value) => {
                self.advance();
                Expr::Float(value)
            }
            Token::String(value) => {
                self.advance();
                Expr::String(value)
            }
            Token::FString(parts) => {
                self.advance();
                let mut converted = Vec::with_capacity(parts.len());
                for part in parts {
                    converted.push(match part {
                        lexer::FStringPart::Text(text) => ast::FStringPart::Text(text),
                        lexer::FStringPart::Expression(source) => {
                            let (expression, conversion, spec) = split_format_spec(&source);
                            // `f"{x=}"` keeps the source text and formats with
                            // repr unless a spec selects str formatting.
                            let trimmed = expression.trim_end();
                            let debug = trimmed.ends_with('=')
                                && !trimmed.ends_with("==")
                                && !trimmed.ends_with("!=")
                                && !trimmed.ends_with("<=")
                                && !trimmed.ends_with(">=");
                            if debug {
                                converted.push(ast::FStringPart::Text(expression.clone()));
                                let source = trimmed.trim_end_matches('=').trim();
                                let conversion =
                                    conversion.or(if spec.is_none() { Some('r') } else { None });
                                converted.push(ast::FStringPart::Value {
                                    expression: parse_expression(source)?,
                                    conversion,
                                    spec,
                                });
                                continue;
                            }
                            ast::FStringPart::Value {
                                expression: parse_expression(&expression)?,
                                conversion,
                                spec,
                            }
                        }
                    });
                }
                Expr::FString(converted)
            }
            Token::Name(value) => {
                self.advance();
                if let Some(element) = self.element(&value)? {
                    element
                } else if self.peek() == &Token::LParen {
                    let args = self.arguments()?;
                    ast::call(&value, args)
                } else {
                    ast::name(&value)
                }
            }
            Token::LParen => {
                self.advance();
                if self.peek() == &Token::RParen {
                    self.advance();
                    Expr::Tuple(Vec::new())
                } else {
                    let value = self.expression()?;
                    if self.peek() == &Token::For {
                        let clauses = self.comprehension_clauses()?;
                        self.expect(&Token::RParen)?;
                        Expr::GenExpr {
                            element: Box::new(value),
                            clauses,
                        }
                    } else if self.peek() == &Token::Comma {
                        let mut items = vec![value];
                        while self.peek() == &Token::Comma {
                            self.advance();
                            if self.peek() == &Token::RParen {
                                break;
                            }
                            items.push(self.expression()?);
                        }
                        self.expect(&Token::RParen)?;
                        Expr::Tuple(items)
                    } else {
                        self.expect(&Token::RParen)?;
                        value
                    }
                }
            }
            Token::LBracket => {
                self.advance();
                let mut items = Vec::new();
                let mut comprehension = None;
                if self.peek() != &Token::RBracket {
                    loop {
                        let item = self.expression()?;
                        if items.is_empty() && self.peek() == &Token::For {
                            let clauses = self.comprehension_clauses()?;
                            comprehension = Some(Expr::ListComp {
                                element: Box::new(item),
                                clauses,
                            });
                            break;
                        }
                        items.push(item);
                        if self.peek() == &Token::Comma {
                            self.advance();
                            if self.peek() == &Token::RBracket {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                self.expect(&Token::RBracket)?;
                comprehension.unwrap_or(Expr::List(items))
            }
            Token::Lambda => {
                self.advance();
                let mut parameters = Vec::new();
                let mut defaults = Vec::new();
                while self.peek() != &Token::Colon {
                    parameters.push(self.take_name()?);
                    let default = if self.peek() == &Token::Eq {
                        self.advance();
                        Some(self.expression()?)
                    } else {
                        None
                    };
                    defaults.push(default);
                    if self.peek() == &Token::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(&Token::Colon)?;
                Expr::Lambda {
                    parameters,
                    defaults,
                    body: Box::new(self.expression()?),
                }
            }
            Token::LBrace => {
                self.advance();
                if self.peek() == &Token::RBrace {
                    self.advance();
                    Expr::Dict(Vec::new())
                } else {
                    self.brace_items()?
                }
            }
            other => return Err(format!("expected expression, found {other:?}")),
        };
        self.postfix(value)
    }

    fn postfix(&mut self, mut value: Expr) -> Result<Expr, String> {
        loop {
            if self.peek() == &Token::Dot {
                self.advance();
                let name = self.take_name()?;
                value = Expr::Attribute {
                    value: Box::new(value),
                    name,
                };
                continue;
            }
            if self.peek() == &Token::LBracket {
                self.advance();
                let index = self.subscript_index()?;
                self.expect(&Token::RBracket)?;
                value = Expr::Subscript {
                    value: Box::new(value),
                    index: Box::new(index),
                };
                continue;
            }
            if self.peek() == &Token::LParen {
                let Expr::Attribute {
                    value: object,
                    name,
                } = value
                else {
                    break;
                };
                let args = self.arguments()?;
                value = Expr::MethodCall { object, name, args };
                continue;
            }
            break;
        }
        Ok(value)
    }

    /// The inside of `{...}`: a dict, a set or one of their comprehensions.
    fn brace_items(&mut self) -> Result<Expr, String> {
        let first = self.expression()?;
        match self.peek() {
            Token::Colon => {
                self.advance();
                let value = self.expression()?;
                if self.peek() == &Token::For {
                    let clauses = self.comprehension_clauses()?;
                    self.expect(&Token::RBrace)?;
                    return Ok(Expr::DictComp {
                        key: Box::new(first),
                        value: Box::new(value),
                        clauses,
                    });
                }
                let mut entries = vec![(first, value)];
                while self.peek() == &Token::Comma {
                    self.advance();
                    if self.peek() == &Token::RBrace {
                        break;
                    }
                    let key = self.expression()?;
                    self.expect(&Token::Colon)?;
                    entries.push((key, self.expression()?));
                }
                self.expect(&Token::RBrace)?;
                Ok(Expr::Dict(entries))
            }
            Token::For => {
                let clauses = self.comprehension_clauses()?;
                self.expect(&Token::RBrace)?;
                Ok(Expr::SetComp {
                    element: Box::new(first),
                    clauses,
                })
            }
            _ => {
                let mut items = vec![first];
                while self.peek() == &Token::Comma {
                    self.advance();
                    if self.peek() == &Token::RBrace {
                        break;
                    }
                    items.push(self.expression()?);
                }
                self.expect(&Token::RBrace)?;
                Ok(Expr::Set(items))
            }
        }
    }

    /// Every `for target in iterable [if condition]` of a comprehension.
    fn comprehension_clauses(&mut self) -> Result<Vec<ast::CompClause>, String> {
        let mut clauses = Vec::new();
        while self.peek() == &Token::For {
            self.advance();
            let mut target = self.take_name()?;
            while self.peek() == &Token::Comma {
                self.advance();
                target.push_str(", ");
                target.push_str(&self.take_name()?);
            }
            self.expect(&Token::In)?;
            let iterable = self.or_expr()?;
            let mut condition = None;
            while self.peek() == &Token::If {
                self.advance();
                let filter = self.or_expr()?;
                condition = Some(match condition {
                    None => filter,
                    Some(previous) => Expr::And {
                        left: Box::new(previous),
                        right: Box::new(filter),
                    },
                });
            }
            clauses.push(ast::CompClause {
                target,
                iterable,
                condition,
            });
        }
        Ok(clauses)
    }

    /// What sits between `[...]`: an expression or a slice.
    fn subscript_index(&mut self) -> Result<Expr, String> {
        let start = if self.peek() == &Token::Colon {
            None
        } else {
            Some(Box::new(self.expression()?))
        };
        if self.peek() != &Token::Colon {
            return start
                .map(|value| *value)
                .ok_or_else(|| "expected a subscript".to_string());
        }
        self.advance();
        let stop = if matches!(self.peek(), Token::RBracket | Token::Colon) {
            None
        } else {
            Some(Box::new(self.expression()?))
        };
        let step = if self.peek() == &Token::Colon {
            self.advance();
            if self.peek() == &Token::RBracket {
                None
            } else {
                Some(Box::new(self.expression()?))
            }
        } else {
            None
        };
        Ok(Expr::Slice { start, stop, step })
    }

    fn arguments(&mut self) -> Result<Vec<ast::Argument>, String> {
        self.expect(&Token::LParen)?;
        let mut args = Vec::new();
        if self.peek() != &Token::RParen {
            loop {
                let argument = self.argument()?;
                // A generator expression may be the sole argument
                // without its own parentheses: f(x for x in items).
                let argument = if self.peek() == &Token::For {
                    let clauses = self.comprehension_clauses()?;
                    ast::Argument::positional(Expr::GenExpr {
                        element: Box::new(argument.value),
                        clauses,
                    })
                } else {
                    argument
                };
                args.push(argument);
                if self.peek() == &Token::Comma {
                    self.advance();
                    if self.peek() == &Token::RParen {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(&Token::RParen)?;
        Ok(args)
    }

    /// Reads a marker written by [`crate::template::extract`] into the
    /// element template it stands for.
    fn element(&mut self, name: &str) -> Result<Option<Expr>, String> {
        let Some(index) = name
            .strip_prefix("__rune_element_")
            .and_then(|rest| rest.strip_suffix("__"))
        else {
            return Ok(None);
        };
        let index: usize = index
            .parse()
            .map_err(|_| format!("line: invalid element marker {name}"))?;
        self.expect(&Token::LParen)?;
        let _ = self.expression()?;
        self.expect(&Token::RParen)?;
        let nodes = self
            .templates
            .get(index)
            .cloned()
            .ok_or_else(|| format!("invalid element marker {name}"))?;
        Ok(Some(Expr::Element(nodes)))
    }

    fn argument(&mut self) -> Result<ast::Argument, String> {
        if let Token::Name(name) = self.peek().clone() {
            if self.tokens.get(self.position + 1) == Some(&Token::Eq) {
                self.advance();
                self.advance();
                return Ok(ast::Argument::keyword(&name, self.expression()?));
            }
        }
        Ok(ast::Argument::positional(self.expression()?))
    }

    fn end_statement(&mut self) -> Result<(), String> {
        self.expect_newline()
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek(), Token::Newline(_)) {
            self.advance();
        }
    }

    fn take_name(&mut self) -> Result<String, String> {
        match self.peek().clone() {
            Token::Name(value) => {
                self.advance();
                Ok(value)
            }
            other => Err(format!("expected name, found {other:?}")),
        }
    }

    fn expect(&mut self, token: &Token) -> Result<(), String> {
        if self.peek() != token {
            return Err(format!("expected {token:?}, found {:?}", self.peek()));
        }
        self.advance();
        Ok(())
    }

    /// Consumes the end of a statement. The line number the token carries is
    /// not part of the match: any line ends a statement.
    fn expect_newline(&mut self) -> Result<(), String> {
        if !matches!(self.peek(), Token::Newline(_)) {
            return Err(format!("expected a newline, found {:?}", self.peek()));
        }
        self.advance();
        Ok(())
    }

    fn peek(&self) -> &Token {
        let token = self.tokens.get(self.position).unwrap_or(&Token::Eof);
        token
    }

    fn advance(&mut self) {
        if self.position < self.tokens.len() {
            // Leaving a line puts the next token on the line after it.
            if let Token::Newline(ended) = &self.tokens[self.position] {
                self.line = *ended + 1;
            }
            self.position += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIB: &str = "def fib(n: int) -> int:\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n\nprint(fib(35))\n";

    #[test]
    fn test_parse_reads_an_inline_suite() {
        // CPython accepts a statement on the same line as the colon; the
        // lexer only emits indentation tokens across lines.
        let items = parse("if 1: print(1)\n").unwrap();
        assert!(matches!(&items[0], Item::Stmt(Stmt::If { .. })));
        let items = parse("for i in [1, 2]: print(i)\n").unwrap();
        assert!(matches!(&items[0], Item::Stmt(Stmt::For { .. })));
        let items = parse("def f(): return 1\n").unwrap();
        assert!(matches!(&items[0], Item::Function(_)));
        let items = parse("class A: x = 1\n").unwrap();
        assert!(matches!(&items[0], Item::Class(_)));
    }

    #[test]
    fn test_parse_reads_an_inline_suite_with_a_tail() {
        let source = "if 1: pass\nelse: pass\n";
        let items = parse(source).unwrap();
        let Item::Stmt(Stmt::If { else_body, .. }) = &items[0] else {
            panic!("expected an if");
        };
        assert_eq!(else_body.len(), 1);
    }

    #[test]
    fn test_parse_reads_a_function_and_a_call() {
        let items = parse(FIB).unwrap();
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0], Item::Function(_)));
        assert!(matches!(items[1], Item::Stmt(Stmt::Expr(_))));
    }

    #[test]
    fn test_parse_fills_else_body_when_present() {
        let source = "def f(n):\n    if n:\n        return 1\n    else:\n        return 2\n";
        let items = parse(source).unwrap();
        let Item::Function(function) = &items[0] else {
            panic!("expected a function");
        };
        let Stmt::If { else_body, .. } = &function.body[0] else {
            panic!("expected a condition");
        };
        assert_eq!(else_body.len(), 1);
    }

    #[test]
    fn test_parse_reads_a_class() {
        let items = parse("class User:\n    def __init__(self, name):\n        self.name = name\n")
            .unwrap();
        let Item::Class(class) = &items[0] else {
            panic!("expected a class");
        };
        assert_eq!(class.name, "User");
        assert_eq!(class.methods.len(), 1);
        assert_eq!(
            class.methods[0].parameters,
            vec!["self".to_string(), "name".to_string()]
        );
    }

    #[test]
    fn test_parse_reads_an_attribute_assignment() {
        let items = parse("user.name = value\n").unwrap();
        let Item::Stmt(Stmt::SetAttribute {
            object,
            name,
            value,
            ..
        }) = &items[0]
        else {
            panic!("expected an attribute assignment");
        };
        assert_eq!(object, "user");
        assert_eq!(name, "name");
        assert_eq!(value, &ast::name("value"));
    }

    #[test]
    fn test_parse_reads_a_method_call() {
        let items = parse("u.label(1)\n").unwrap();
        let Item::Stmt(Stmt::Expr(Expr::MethodCall { name, args, .. })) = &items[0] else {
            panic!("expected a method call");
        };
        assert_eq!(name, "label");
        assert_eq!(args.len(), 1);
    }

    #[test]
    fn test_parse_reads_an_attribute_expression() {
        let items = parse("print(user.name)\n").unwrap();
        let Item::Stmt(Stmt::Expr(Expr::Call { args, .. })) = &items[0] else {
            panic!("expected a call");
        };
        assert!(matches!(&args[0].value, Expr::Attribute { name, .. } if name == "name"));
    }

    #[test]
    fn test_parse_reads_keyword_arguments() {
        let items = parse("f(1, b=2)\n").unwrap();
        let Item::Stmt(Stmt::Expr(Expr::Call { args, .. })) = &items[0] else {
            panic!("expected a call");
        };
        assert_eq!(args[0], ast::Argument::positional(ast::int(1)));
        assert_eq!(args[1], ast::Argument::keyword("b", ast::int(2)));
    }

    #[test]
    fn test_parse_reads_an_fstring() {
        let items = parse("x = f\"a {1 + 2} b\"\n").unwrap();
        let Item::Stmt(Stmt::Assign { value, .. }) = &items[0] else {
            panic!("expected an assignment");
        };
        assert_eq!(
            value,
            &Expr::FString(vec![
                ast::FStringPart::Text("a ".to_string()),
                ast::FStringPart::Value {
                    expression: ast::binary(BinaryOp::Add, ast::int(1), ast::int(2)),
                    conversion: None,
                    spec: None,
                },
                ast::FStringPart::Text(" b".to_string()),
            ])
        );
    }

    #[test]
    fn test_parse_reads_a_conditional_expression() {
        let items = parse("return 1 if n else 2\n").unwrap();
        let Item::Stmt(Stmt::Return(Expr::Conditional {
            condition,
            then_value,
            else_value,
        })) = &items[0]
        else {
            panic!("expected a conditional return");
        };
        assert_eq!(**condition, ast::name("n"));
        assert_eq!(**then_value, ast::int(1));
        assert_eq!(**else_value, ast::int(2));
    }

    #[test]
    fn test_parse_rejects_missing_colon() {
        assert!(parse("def f()\n    return 1\n").is_err());
    }

    #[test]
    fn test_parse_reads_an_element() {
        let items = parse("x = <p>hi</p>\n").unwrap();
        let Item::Stmt(Stmt::Assign { value, .. }) = &items[0] else {
            panic!("expected an assignment");
        };
        assert!(matches!(value, Expr::Element(_)));
    }

    #[test]
    fn test_parse_expression_reads_one_expression() {
        assert_eq!(
            parse_expression("1 + 2").unwrap(),
            ast::binary(BinaryOp::Add, ast::int(1), ast::int(2))
        );
    }

    #[test]
    fn test_parse_expression_rejects_trailing_tokens() {
        assert!(parse_expression("1 2").is_err());
    }

    #[test]
    fn test_parse_rejects_an_element_marker_with_a_bad_index() {
        assert!(parse("x = __rune_element_x__(0)\n").is_err());
    }

    #[test]
    fn test_parse_rejects_an_unknown_element_marker() {
        assert!(parse("x = __rune_element_9__(0)\n").is_err());
    }

    #[test]
    fn test_parse_reads_multiple_parameters() {
        let items = parse("def f(a, b: int) -> int:\n    return a + b\n").unwrap();
        let Item::Function(function) = &items[0] else {
            panic!("expected a function");
        };
        assert_eq!(function.parameters, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn test_parse_records_string_parameters() {
        let items = parse("def f(a: str, b: int):\n    return a\n").unwrap();
        let Item::Function(function) = &items[0] else {
            panic!("expected a function");
        };
        assert_eq!(function.parameters, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(function.string_parameters, vec!["a".to_string()]);
    }

    #[test]
    fn test_parse_reads_no_parameters() {
        let items = parse("def f():\n    return 1\n").unwrap();
        let Item::Function(function) = &items[0] else {
            panic!("expected a function");
        };
        assert!(function.parameters.is_empty());
    }

    #[test]
    fn test_parse_skips_subscript_annotations() {
        let source =
            "def Button(label: str, items: list[str]) -> Borrowed[list[str]]:\n    return label\n";
        let items = parse(source).unwrap();
        let Item::Function(function) = &items[0] else {
            panic!("expected a function");
        };
        assert_eq!(function.parameters.len(), 2);
    }

    #[test]
    fn test_parse_reads_a_call_with_several_arguments() {
        let items = parse("print(add(1, 2))\n").unwrap();
        let Item::Stmt(Stmt::Expr(Expr::Call { args, .. })) = &items[0] else {
            panic!("expected a call");
        };
        let Expr::Call { name, args: inner } = &args[0].value else {
            panic!("expected an inner call");
        };
        assert_eq!(name, "add");
        assert_eq!(inner.len(), 2);
    }

    #[test]
    fn test_parse_reads_a_call_without_arguments() {
        let items = parse("print(f())\n").unwrap();
        let Item::Stmt(Stmt::Expr(Expr::Call { args, .. })) = &items[0] else {
            panic!("expected a call");
        };
        assert!(
            matches!(&args[0].value, Expr::Call { name, args } if name == "f" && args.is_empty())
        );
    }

    #[test]
    fn test_parse_reads_a_for_loop() {
        let items = parse("for i in [1, 2]:\n    print(i)\n").unwrap();
        let Item::Stmt(Stmt::For {
            target,
            iterable,
            body,
            ..
        }) = &items[0]
        else {
            panic!("expected a for loop");
        };
        assert_eq!(target, "i");
        assert!(matches!(iterable, Expr::List(_)));
        assert_eq!(body.len(), 1);
    }

    #[test]
    fn test_parse_reads_a_while_loop() {
        let items = parse("while n:\n    n = n - 1\n").unwrap();
        let Item::Stmt(Stmt::While {
            condition, body, ..
        }) = &items[0]
        else {
            panic!("expected a while loop");
        };
        assert_eq!(condition, &ast::name("n"));
        assert_eq!(body.len(), 1);
    }

    #[test]
    fn test_parse_power_is_right_associative() {
        assert_eq!(
            parse_expression("2 ** 3 ** 2").unwrap(),
            ast::binary(
                BinaryOp::Pow,
                ast::int(2),
                ast::binary(BinaryOp::Pow, ast::int(3), ast::int(2))
            )
        );
    }

    #[test]
    fn test_parse_unary_minus_binds_looser_than_power() {
        assert_eq!(
            parse_expression("-2 ** 2").unwrap(),
            Expr::Neg(Box::new(ast::binary(
                BinaryOp::Pow,
                ast::int(2),
                ast::int(2)
            )))
        );
    }

    #[test]
    fn test_parse_multiplication_binds_tighter_than_addition() {
        assert_eq!(
            parse_expression("1 + 2 * 3").unwrap(),
            ast::binary(
                BinaryOp::Add,
                ast::int(1),
                ast::binary(BinaryOp::Mul, ast::int(2), ast::int(3))
            )
        );
    }

    #[test]
    fn parse_reads_a_float_literal() {
        assert_eq!(parse_expression("1.5").unwrap(), Expr::Float(1.5));
    }

    #[test]
    fn test_parse_desugars_elif_into_a_nested_if() {
        let items =
            parse("if a:\n    print(1)\nelif b:\n    print(2)\nelse:\n    print(3)\n").unwrap();
        let Item::Stmt(Stmt::If { else_body, .. }) = &items[0] else {
            panic!("expected an if");
        };
        assert_eq!(else_body.len(), 1);
        assert!(matches!(&else_body[0], Stmt::If { .. }));
    }

    #[test]
    fn test_parse_reads_break_continue_and_pass() {
        let items = parse("for x in [1]:\n    pass\n    break\n    continue\n").unwrap();
        let Item::Stmt(Stmt::For { body, .. }) = &items[0] else {
            panic!("expected a for loop");
        };
        assert_eq!(body, &vec![Stmt::Pass, Stmt::Break, Stmt::Continue]);
    }

    #[test]
    fn test_parse_reads_every_augmented_assignment() {
        for (source, op) in [
            ("x += 1\n", BinaryOp::Add),
            ("x -= 1\n", BinaryOp::Sub),
            ("x *= 1\n", BinaryOp::Mul),
            ("x /= 1\n", BinaryOp::Div),
            ("x //= 1\n", BinaryOp::FloorDiv),
            ("x %= 1\n", BinaryOp::Mod),
            ("x **= 1\n", BinaryOp::Pow),
        ] {
            let items = parse(source).unwrap();
            assert!(
                matches!(&items[0], Item::Stmt(Stmt::AugAssign { op: found, .. }) if *found == op),
                "{source}"
            );
        }
    }

    #[test]
    fn test_parse_and_binds_tighter_than_or() {
        assert_eq!(
            parse_expression("a or b and c").unwrap(),
            Expr::Or {
                left: Box::new(ast::name("a")),
                right: Box::new(Expr::And {
                    left: Box::new(ast::name("b")),
                    right: Box::new(ast::name("c")),
                }),
            }
        );
    }

    #[test]
    fn test_parse_not_binds_tighter_than_and() {
        assert_eq!(
            parse_expression("not a and b").unwrap(),
            Expr::And {
                left: Box::new(Expr::Not(Box::new(ast::name("a")))),
                right: Box::new(ast::name("b")),
            }
        );
    }

    #[test]
    fn test_parse_reads_a_subscript() {
        assert_eq!(
            parse_expression("items[0]").unwrap(),
            Expr::Subscript {
                value: Box::new(ast::name("items")),
                index: Box::new(ast::int(0)),
            }
        );
    }

    #[test]
    fn test_parse_reads_a_chained_subscript_and_attribute() {
        let Expr::Attribute { value, name } = parse_expression("rows[1].name").unwrap() else {
            panic!("expected an attribute");
        };
        assert_eq!(name, "name");
        assert!(matches!(*value, Expr::Subscript { .. }));
    }

    #[test]
    fn test_parse_reads_every_slice_form() {
        for (source, start, stop, step) in [
            ("items[1:3]", true, true, false),
            ("items[:2]", false, true, false),
            ("items[3:]", true, false, false),
            ("items[:]", false, false, false),
            ("items[::2]", false, false, true),
            ("items[::-1]", false, false, true),
        ] {
            let Expr::Subscript { index, .. } = parse_expression(source).unwrap() else {
                panic!("expected a subscript");
            };
            let Expr::Slice {
                start: read_start,
                stop: read_stop,
                step: read_step,
            } = *index
            else {
                panic!("expected a slice");
            };
            assert_eq!(read_start.is_some(), start, "{source}");
            assert_eq!(read_stop.is_some(), stop, "{source}");
            assert_eq!(read_step.is_some(), step, "{source}");
        }
    }

    #[test]
    fn test_parse_reads_a_list_comprehension() {
        let Expr::ListComp { element, clauses } =
            parse_expression("[x * 2 for x in items if x]").unwrap()
        else {
            panic!("expected a list comprehension");
        };
        assert_eq!(
            *element,
            ast::binary(BinaryOp::Mul, ast::name("x"), ast::int(2))
        );
        assert_eq!(clauses.len(), 1);
        assert_eq!(clauses[0].target, "x");
        assert_eq!(clauses[0].iterable, ast::name("items"));
        assert!(clauses[0].condition.is_some());
    }

    #[test]
    fn test_parse_reads_nested_comprehension_clauses() {
        let Expr::ListComp { clauses, .. } =
            parse_expression("[item for row in rows for item in row]").unwrap()
        else {
            panic!("expected a list comprehension");
        };
        assert_eq!(clauses.len(), 2);
        assert_eq!(clauses[1].target, "item");
        assert_eq!(clauses[1].iterable, ast::name("row"));
    }

    #[test]
    fn test_parse_reads_a_dict_comprehension() {
        let Expr::DictComp { clauses, .. } = parse_expression("{k: 1 for k in items}").unwrap()
        else {
            panic!("expected a dict comprehension");
        };
        assert_eq!(clauses[0].target, "k");
    }

    #[test]
    fn test_parse_splits_a_debug_fstring_field() {
        let items = parse("x = 5\nprint(f\"{x=}\")\n").unwrap();
        let Item::Stmt(Stmt::Expr(Expr::Call { args, .. })) = &items[1] else {
            panic!("expected a call");
        };
        let Expr::FString(parts) = &args[0].value else {
            panic!("expected an f-string");
        };
        assert_eq!(parts[0], ast::FStringPart::Text("x=".to_string()));
        assert!(matches!(
            &parts[1],
            ast::FStringPart::Value {
                conversion: Some('r'),
                spec: None,
                ..
            }
        ));
    }

    #[test]
    fn test_parse_reads_a_walrus() {
        assert_eq!(
            parse_expression("(n := 10)").unwrap(),
            Expr::Named {
                target: "n".to_string(),
                value: Box::new(ast::int(10)),
            }
        );
    }

    #[test]
    fn test_parse_reads_a_walrus_in_a_condition() {
        let items = parse("if (n := 3) > 1:\n    print(n)\n").unwrap();
        let Item::Stmt(Stmt::If { condition, .. }) = &items[0] else {
            panic!("expected an if");
        };
        assert!(matches!(
            condition,
            Expr::Binary {
                op: BinaryOp::Gt,
                ..
            }
        ));
    }

    #[test]
    fn test_parse_rejects_a_walrus_of_a_non_name() {
        assert!(parse_expression("(1 + 1 := 3)").is_err());
    }

    #[test]
    fn test_parse_reads_a_dict_literal() {
        let Expr::Dict(entries) = parse_expression("{\"a\": 1, \"b\": 2}").unwrap() else {
            panic!("expected a dict");
        };
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, Expr::String("a".to_string()));
        assert_eq!(entries[0].1, ast::int(1));
    }

    #[test]
    fn test_parse_reads_a_tuple_literal_and_a_singleton() {
        assert_eq!(
            parse_expression("(1, 2)").unwrap(),
            Expr::Tuple(vec![ast::int(1), ast::int(2)])
        );
        assert_eq!(
            parse_expression("(1,)").unwrap(),
            Expr::Tuple(vec![ast::int(1)])
        );
        assert_eq!(parse_expression("()").unwrap(), Expr::Tuple(Vec::new()));
    }

    #[test]
    fn test_parse_keeps_parentheses_as_grouping() {
        assert_eq!(
            parse_expression("(1 + 2) * 3").unwrap(),
            ast::binary(
                BinaryOp::Mul,
                ast::binary(BinaryOp::Add, ast::int(1), ast::int(2)),
                ast::int(3)
            )
        );
    }

    #[test]
    fn test_parse_chains_comparisons() {
        let Expr::And { left, right } = parse_expression("1 < 2 < 3").unwrap() else {
            panic!("expected an and chain");
        };
        assert!(matches!(
            *left,
            Expr::Binary {
                op: BinaryOp::Lt,
                ..
            }
        ));
        assert!(matches!(
            *right,
            Expr::Binary {
                op: BinaryOp::Lt,
                ..
            }
        ));
    }

    #[test]
    fn test_parse_reads_membership() {
        assert_eq!(
            parse_expression("x in items").unwrap(),
            ast::binary(BinaryOp::In, ast::name("x"), ast::name("items"))
        );
        assert_eq!(
            parse_expression("x not in items").unwrap(),
            ast::binary(BinaryOp::NotIn, ast::name("x"), ast::name("items"))
        );
    }

    #[test]
    fn test_parse_reads_multiple_assignment_targets() {
        let items = parse("a, b = 1, 2\n").unwrap();
        let Item::Stmt(Stmt::AssignTargets { targets, value }) = &items[0] else {
            panic!("expected a multi-target assignment");
        };
        assert_eq!(targets.len(), 1);
        assert!(matches!(&targets[0], Expr::Tuple(_)));
        assert!(matches!(value, Expr::Tuple(_)));
    }

    #[test]
    fn test_parse_reads_a_chained_assignment() {
        let items = parse("x = y = 10\n").unwrap();
        let Item::Stmt(Stmt::AssignTargets { targets, value }) = &items[0] else {
            panic!("expected a multi-target assignment");
        };
        assert_eq!(targets, &vec![ast::name("x"), ast::name("y")]);
        assert_eq!(value, &ast::int(10));
    }

    #[test]
    fn test_parse_reads_a_subscript_assignment() {
        let items = parse("d[\"k\"] = 1\n").unwrap();
        let Item::Stmt(Stmt::SetSubscript { object, index, .. }) = &items[0] else {
            panic!("expected a subscript assignment");
        };
        assert_eq!(object, "d");
        assert_eq!(index, &Expr::String("k".to_string()));
    }

    #[test]
    fn test_a_raise_carries_the_line_it_sits_on() {
        // Blank lines and comments still end a line, so the count must not
        // drift over them.
        let source = "x = 1\n\n# a comment\nraise ValueError(\"boom\")\n";
        let items = parse(source).unwrap();
        let Item::Stmt(Stmt::Raise(_, line)) = &items[1] else {
            panic!("expected a raise as the second item, got {items:?}");
        };
        assert_eq!(*line, 4, "{source}");
    }

    #[test]
    fn test_a_bare_raise_carries_its_line() {
        let source = "try:\n    pass\nexcept:\n    raise\n";
        let items = parse(source).unwrap();
        let Item::Stmt(Stmt::Try { handlers, .. }) = &items[0] else {
            panic!("expected a try, got {items:?}");
        };
        let handler = &handlers[0];
        let Some(Stmt::Raise(_, line)) = handler.body.first() else {
            panic!("expected a raise in the handler");
        };
        assert_eq!(*line, 4, "{source}");
    }

    #[test]
    fn test_parse_reads_every_comparison() {
        for (source, op) in [
            ("a < b", BinaryOp::Lt),
            ("a > b", BinaryOp::Gt),
            ("a <= b", BinaryOp::Le),
            ("a >= b", BinaryOp::Ge),
            ("a == b", BinaryOp::Eq),
            ("a != b", BinaryOp::Ne),
        ] {
            assert_eq!(
                parse_expression(source).unwrap(),
                ast::binary(op, ast::name("a"), ast::name("b")),
                "{source}"
            );
        }
    }
}
