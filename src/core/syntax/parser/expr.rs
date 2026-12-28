use super::*;

impl Parser {
    pub fn expression(&mut self) -> Result<Expr, String> {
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

    pub fn or_expr(&mut self) -> Result<Expr, String> {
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

    pub fn and_expr(&mut self) -> Result<Expr, String> {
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

    pub fn not_expr(&mut self) -> Result<Expr, String> {
        if self.peek() == &Token::Not {
            self.advance();
            return Ok(Expr::Not(Box::new(self.not_expr()?)));
        }
        self.comparison()
    }

    /// One or more comparisons. `a < b < c` becomes `a < b and b < c`.
    pub fn comparison(&mut self) -> Result<Expr, String> {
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

    pub fn additive(&mut self) -> Result<Expr, String> {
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

    pub fn multiplicative(&mut self) -> Result<Expr, String> {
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
    pub fn unary(&mut self) -> Result<Expr, String> {
        if self.peek() == &Token::Minus {
            self.advance();
            let value = self.unary()?;
            return Ok(Expr::Neg(Box::new(value)));
        }
        self.power()
    }

    pub fn power(&mut self) -> Result<Expr, String> {
        let left = self.primary()?;
        if self.peek() == &Token::StarStar {
            self.advance();
            let right = self.unary()?;
            return Ok(ast::binary(BinaryOp::Pow, left, right));
        }
        Ok(left)
    }

    pub fn primary(&mut self) -> Result<Expr, String> {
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

    pub fn postfix(&mut self, mut value: Expr) -> Result<Expr, String> {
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
    pub fn brace_items(&mut self) -> Result<Expr, String> {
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
    pub fn comprehension_clauses(&mut self) -> Result<Vec<ast::CompClause>, String> {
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
    pub fn subscript_index(&mut self) -> Result<Expr, String> {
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

    pub fn arguments(&mut self) -> Result<Vec<ast::Argument>, String> {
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

    /// Reads a marker written by [`crate::core::template::extract`] into the
    /// element template it stands for.
    pub fn element(&mut self, name: &str) -> Result<Option<Expr>, String> {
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

    pub fn argument(&mut self) -> Result<ast::Argument, String> {
        if let Token::Name(name) = self.peek().clone() {
            if self.tokens.get(self.position + 1) == Some(&Token::Eq) {
                self.advance();
                self.advance();
                return Ok(ast::Argument::keyword(&name, self.expression()?));
            }
        }
        Ok(ast::Argument::positional(self.expression()?))
    }

    pub fn end_statement(&mut self) -> Result<(), String> {
        self.expect(&Token::Newline)
    }

    pub fn skip_newlines(&mut self) {
        while self.peek() == &Token::Newline {
            self.advance();
        }
    }

    pub fn take_name(&mut self) -> Result<String, String> {
        match self.peek().clone() {
            Token::Name(value) => {
                self.advance();
                Ok(value)
            }
            other => Err(format!("expected name, found {other:?}")),
        }
    }

    pub fn expect(&mut self, token: &Token) -> Result<(), String> {
        if self.peek() != token {
            return Err(format!("expected {token:?}, found {:?}", self.peek()));
        }
        self.advance();
        Ok(())
    }

    pub fn peek(&self) -> &Token {
        self.tokens.get(self.position).unwrap_or(&Token::Eof)
    }

    pub fn advance(&mut self) {
        if self.position < self.tokens.len() {
            self.position += 1;
        }
    }
}
