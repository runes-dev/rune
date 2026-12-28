use super::*;

impl Parser {
    pub fn statement(&mut self) -> Result<Stmt, String> {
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
                let body = self.body()?;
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
                self.advance();
                let value = if matches!(self.peek(), Token::Newline) {
                    None
                } else {
                    Some(self.expression()?)
                };
                self.end_statement()?;
                Ok(Stmt::Raise(value))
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
    pub fn expression_statement(&mut self) -> Result<Stmt, String> {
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

    pub fn augmented_operator(&self) -> Option<BinaryOp> {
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
    pub fn loose_expression(&mut self) -> Result<Expr, String> {
        let first = self.expression()?;
        if self.peek() != &Token::Comma {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.peek() == &Token::Comma {
            self.advance();
            if matches!(
                self.peek(),
                Token::Newline | Token::Eq | Token::Eof | Token::RParen
            ) {
                break;
            }
            items.push(self.expression()?);
        }
        Ok(Expr::Tuple(items))
    }

    pub fn try_statement(&mut self) -> Result<Stmt, String> {
        self.expect(&Token::Try)?;
        self.header()?;
        let body = self.body()?;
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
            let handler_body = self.body()?;
            handlers.push(ast::Handler {
                exception,
                name,
                body: handler_body,
            });
        }
        let else_body = if self.peek() == &Token::Else {
            self.advance();
            self.header()?;
            self.body()?
        } else {
            Vec::new()
        };
        let finally_body = if self.peek() == &Token::Finally {
            self.advance();
            self.header()?;
            self.body()?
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
    pub fn dotted_name(&mut self) -> Result<String, String> {
        let mut name = self.take_name()?;
        while self.peek() == &Token::Dot {
            self.advance();
            name.push('.');
            name.push_str(&self.take_name()?);
        }
        Ok(name)
    }

    pub fn for_loop(&mut self) -> Result<Stmt, String> {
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
        let body = self.body()?;
        let else_body = self.loop_else()?;
        Ok(Stmt::For {
            target,
            iterable,
            body,
            else_body,
        })
    }

    /// The optional `else` clause after a loop body.
    pub fn loop_else(&mut self) -> Result<Vec<Stmt>, String> {
        if self.peek() != &Token::Else {
            return Ok(Vec::new());
        }
        self.advance();
        self.header()?;
        self.body()
    }

    pub fn while_loop(&mut self) -> Result<Stmt, String> {
        self.expect(&Token::While)?;
        let condition = self.expression()?;
        self.header()?;
        let body = self.body()?;
        let else_body = self.loop_else()?;
        Ok(Stmt::While {
            condition,
            body,
            else_body,
        })
    }

    pub fn conditional(&mut self) -> Result<Stmt, String> {
        self.expect(&Token::If)?;
        let condition = self.expression()?;
        self.header()?;
        let then_body = self.body()?;
        let else_body = self.conditional_tail()?;
        Ok(Stmt::If {
            condition,
            then_body,
            else_body,
        })
    }

    /// The `elif` and `else` clauses after an `if` body.
    pub fn conditional_tail(&mut self) -> Result<Vec<Stmt>, String> {
        if self.peek() == &Token::Elif {
            self.advance();
            let condition = self.expression()?;
            self.header()?;
            let then_body = self.body()?;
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
            return self.body();
        }
        Ok(Vec::new())
    }

    pub fn header(&mut self) -> Result<(), String> {
        self.expect(&Token::Colon)?;
        self.expect(&Token::Newline)?;
        self.expect(&Token::Indent)
    }

    pub fn body(&mut self) -> Result<Vec<Stmt>, String> {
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
}
