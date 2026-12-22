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
            parameters,
            body,
        })
    }

    fn parameters(&mut self) -> Result<Vec<String>, String> {
        let mut parameters = Vec::new();
        while self.peek() != &Token::RParen {
            parameters.push(self.take_name()?);
            if self.peek() == &Token::Colon {
                self.advance();
                self.skip_annotation()?;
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
    fn skip_annotation(&mut self) -> Result<(), String> {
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
        Ok(())
    }

    fn statement(&mut self) -> Result<Stmt, String> {
        match self.peek() {
            Token::If => self.conditional(),
            Token::Return => {
                self.advance();
                let value = self.expression()?;
                self.end_statement()?;
                Ok(Stmt::Return(value))
            }
            Token::Name(_) if self.tokens.get(self.position + 1) == Some(&Token::Eq) => {
                let Token::Name(name) = self.peek().clone() else {
                    unreachable!();
                };
                self.advance();
                self.advance();
                let value = self.expression()?;
                self.end_statement()?;
                Ok(Stmt::Assign { name, value })
            }
            Token::Name(_) => {
                let value = self.expression()?;
                self.end_statement()?;
                Ok(Stmt::Expr(value))
            }
            _ => {
                let value = self.expression()?;
                self.end_statement()?;
                Ok(Stmt::Expr(value))
            }
        }
    }

    fn conditional(&mut self) -> Result<Stmt, String> {
        self.expect(&Token::If)?;
        let condition = self.expression()?;
        self.header()?;
        let then_body = self.body()?;
        let else_body = if self.peek() == &Token::Else {
            self.advance();
            self.header()?;
            self.body()?
        } else {
            Vec::new()
        };
        Ok(Stmt::If {
            condition,
            then_body,
            else_body,
        })
    }

    fn header(&mut self) -> Result<(), String> {
        self.expect(&Token::Colon)?;
        self.expect(&Token::Newline)?;
        self.expect(&Token::Indent)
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
        self.comparison()
    }

    fn comparison(&mut self) -> Result<Expr, String> {
        let left = self.additive()?;
        if self.peek() == &Token::Lt {
            self.advance();
            let right = self.additive()?;
            return Ok(ast::binary(BinaryOp::Lt, left, right));
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Expr, String> {
        let mut left = self.primary()?;
        while matches!(self.peek(), Token::Plus | Token::Minus) {
            let op = if self.peek() == &Token::Plus {
                BinaryOp::Add
            } else {
                BinaryOp::Sub
            };
            self.advance();
            left = ast::binary(op, left, self.primary()?);
        }
        Ok(left)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        match self.peek().clone() {
            Token::Int(value) => {
                self.advance();
                Ok(ast::int(value))
            }
            Token::String(value) => {
                self.advance();
                Ok(Expr::String(value))
            }
            Token::Name(value) => {
                self.advance();
                if let Some(element) = self.element(&value)? {
                    return Ok(element);
                }
                if self.peek() == &Token::LParen {
                    self.advance();
                    let mut args = Vec::new();
                    if self.peek() != &Token::RParen {
                        loop {
                            args.push(self.expression()?);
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
                    return Ok(ast::call(&value, args));
                }
                Ok(ast::name(&value))
            }
            Token::LParen => {
                self.advance();
                let value = self.expression()?;
                self.expect(&Token::RParen)?;
                Ok(value)
            }
            Token::LBracket => {
                self.advance();
                let mut items = Vec::new();
                if self.peek() != &Token::RBracket {
                    loop {
                        items.push(self.expression()?);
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
                Ok(Expr::List(items))
            }
            other => Err(format!("expected expression, found {other:?}")),
        }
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

    fn end_statement(&mut self) -> Result<(), String> {
        self.expect(&Token::Newline)
    }

    fn skip_newlines(&mut self) {
        while self.peek() == &Token::Newline {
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

    fn peek(&self) -> &Token {
        self.tokens.get(self.position).unwrap_or(&Token::Eof)
    }

    fn advance(&mut self) {
        if self.position < self.tokens.len() {
            self.position += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIB: &str = "def fib(n: int) -> int:\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n\nprint(fib(35))\n";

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
        let Expr::Call { name, args: inner } = &args[0] else {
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
        assert!(matches!(&args[0], Expr::Call { name, args } if name == "f" && args.is_empty()));
    }
}
