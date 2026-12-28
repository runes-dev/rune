use super::*;

impl Generator {
    pub fn statements(
        &mut self,
        lines: &mut Vec<String>,
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) -> bool {
        for statement in body {
            match statement {
                Stmt::FunctionDef(function) => {
                    // Lift the nested function to module level and bind its
                    // original name to the synthetic function value so calls
                    // resolve to it.
                    let synth_name = format!("rune_nested_{}", self.next);
                    self.next += 1;
                    self.nested_functions
                        .push((synth_name.clone(), function.clone()));
                    env.insert(
                        function.name.clone(),
                        CgValue::Fn {
                            name: synth_name.clone(),
                            pointer: synth_name,
                        },
                    );
                }
                Stmt::Return(expr) => {
                    let value = self.expression(lines, expr, env);
                    let value = self.as_i64(lines, value);
                    lines.push(format!("store i64 {value}, ptr %retval"));
                    lines.push(format!("br label %{exit}"));
                    return true;
                }
                Stmt::Expr(expr) => {
                    self.expression(lines, expr, env);
                }
                Stmt::Assign { name, value } => {
                    let value = self.expression(lines, value, env);
                    env.insert(name.clone(), value);
                }
                Stmt::SetSubscript {
                    object,
                    index,
                    value,
                } => {
                    let value = self.expression(lines, value, env);
                    self.set_slot(lines, object, index, value, env);
                }
                Stmt::AugAssign { name, op, value } => {
                    let left = env
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| panic!("unknown name in codegen: {name}"));
                    let right = self.expression(lines, value, env);
                    let left_i = self.as_i64(lines, left);
                    let right_i = self.as_i64(lines, right);
                    let temp = self.temp("aug");
                    let result = self.arith(lines, *op, &left_i, &right_i, &temp);
                    env.insert(name.clone(), result);
                }
                Stmt::AssignTargets { targets, value } => {
                    let value = self.expression(lines, value, env);
                    for target in targets {
                        match target {
                            Expr::Name(name) => {
                                env.insert(name.clone(), value.clone());
                            }
                            Expr::Subscript {
                                value: object,
                                index,
                            } => {
                                let Expr::Name(object) = &**object else {
                                    panic!("subscript target needs a name in codegen");
                                };
                                self.set_slot(lines, object, index, value.clone(), env);
                            }
                            _ => panic!("this assignment target is not compiled"),
                        }
                    }
                }
                Stmt::AugAssignTarget { target, op, value } => {
                    let Expr::Subscript {
                        value: object,
                        index,
                    } = target
                    else {
                        panic!("this augmented target is not compiled");
                    };
                    let Expr::Name(object) = &**object else {
                        panic!("augmented subscript target needs a name in codegen");
                    };
                    let read = Expr::Subscript {
                        value: Box::new(Expr::Name(object.clone())),
                        index: index.clone(),
                    };
                    let left = self.expression(lines, &read, env).as_int();
                    let right = self.expression(lines, value, env).as_int();
                    let temp = self.temp("augtarget");
                    let result = self.arith(lines, *op, &left, &right, &temp);
                    self.set_slot(lines, object, index, result, env);
                }
                Stmt::SetAttribute {
                    object,
                    name,
                    value,
                } => {
                    let value = self.expression(lines, value, env);
                    self.set_attribute(lines, object, name, value, env);
                }
                Stmt::Pass => {}
                Stmt::Break => {
                    let target = self.loop_stack.last().map(|(_, b)| b.clone());
                    if let Some(label) = target {
                        lines.push(format!("br label %{label}"));
                    } else {
                        panic!("break outside loop is not compiled");
                    }
                    return true;
                }
                Stmt::Continue => {
                    let target = self.loop_stack.last().map(|(c, _)| c.clone());
                    if let Some(label) = target {
                        lines.push(format!("br label %{label}"));
                    } else {
                        panic!("continue outside loop is not compiled");
                    }
                    return true;
                }
                Stmt::Del(name) => {
                    if env.remove(name).is_none() {
                        panic!("del of an undefined name is not compiled");
                    }
                }
                Stmt::Global(_) | Stmt::Nonlocal(_) => {
                    // Scope declarations only: no codegen needed, the flat env
                    // already treats every name as module-level.
                }
                Stmt::Assert { condition, message } => {
                    let value = self.expression(lines, condition, env);
                    let test = self.truth_test(lines, value);
                    let ok = self.block("assert_ok");
                    let fail = self.block("assert_fail");
                    lines.push(format!("br i1 %{test}, label %{ok}, label %{fail}"));
                    lines.push(format!("{fail}:"));
                    if let Some(msg) = message {
                        let msg_value = self.expression(lines, msg, env);
                        match msg_value {
                            CgValue::Str(global) => {
                                let ptr = self.temp("str");
                                let len = self.string_len(&global);
                                lines.push(format!(
                                    "%{ptr} = getelementptr inbounds [{len} x i8], ptr @{global}, i64 0, i64 0"
                                ));
                                let temp = self.temp("call");
                                lines.push(format!(
                                    "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_str_raw, ptr %{ptr})"
                                ));
                            }
                            CgValue::Int(int_value) => {
                                let temp = self.temp("call");
                                lines.push(format!(
                                    "%{temp} = call i32 (ptr, ...) @printf(ptr @rune_fmt_raw, i64 {int_value})"
                                ));
                            }
                            _ => {
                                let fallback = self.string_global("AssertionError\n");
                                lines.push(format!("call i32 (ptr, ...) @printf(ptr @{fallback})"));
                            }
                        }
                    } else {
                        let default = self.string_global("AssertionError\n");
                        lines.push(format!("call i32 (ptr, ...) @printf(ptr @{default})"));
                    }
                    lines.push("call void @exit(i32 1)".to_string());
                    lines.push("unreachable".to_string());
                    lines.push(format!("{ok}:"));
                }
                Stmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => {
                    // Simplified try: at most one catch-all bare `except:`,
                    // optional `else`, optional `finally`. Exceptions raised by
                    // called functions are not caught (no LLVM landingpads),
                    // only explicit raise statements inside the try body are.
                    let handler = handlers.first();
                    let has_handler = handler.is_some();
                    let has_finally = !finally_body.is_empty();
                    let has_else = !else_body.is_empty();
                    // try/except/finally (handler + finally) is not yet
                    // compiled: exception propagation through finally needs
                    // more infrastructure.
                    if has_handler && has_finally {
                        return true;
                    }
                    let try_label = self.block("try_body");
                    let after_handler = self.block("try_after");
                    if has_handler {
                        // try/except with optional else.
                        let handler_label = self.block("try_handler");
                        let handler = handler.unwrap();
                        let else_label = if has_else {
                            Some(self.block("try_else"))
                        } else {
                            None
                        };
                        let body_target = else_label.as_ref().map_or(&after_handler, |l| l);
                        self.handler_stack.push(handler_label.clone());
                        lines.push(format!("br label %{}", try_label));
                        lines.push(format!("{}:", try_label));
                        let mut body_env = env.clone();
                        let body_terminated =
                            self.statements(lines, body, &mut body_env, body_target);
                        let body_pred = self.close_branch(lines, body_target, body_terminated);
                        self.handler_stack.pop();
                        lines.push(format!("{}:", handler_label));
                        let mut handler_env = body_env.clone();
                        let handler_terminated =
                            self.statements(lines, &handler.body, &mut handler_env, &after_handler);
                        let handler_pred =
                            self.close_branch(lines, &after_handler, handler_terminated);
                        if has_else {
                            let else_label = else_label.unwrap();
                            lines.push(format!("{}:", else_label));
                            let mut else_env = body_env.clone();
                            let else_terminated =
                                self.statements(lines, else_body, &mut else_env, &after_handler);
                            let else_pred =
                                self.close_branch(lines, &after_handler, else_terminated);
                            let (body_side_env, body_side_block): (&Env, Option<String>) =
                                match &else_pred {
                                    Some(ep) => (&else_env, Some(ep.clone())),
                                    None => match &body_pred {
                                        Some(bp) => (&body_env, Some(bp.clone())),
                                        None => (&body_env, None),
                                    },
                                };
                            lines.push(format!("{}:", after_handler));
                            match (body_side_block, handler_pred) {
                                (Some(left_block), Some(right_block)) => {
                                    *env = self.merge_envs(
                                        lines,
                                        body_side_env,
                                        &left_block,
                                        &handler_env,
                                        &right_block,
                                    );
                                }
                                (Some(_), None) => *env = body_side_env.clone(),
                                (None, Some(_)) => *env = handler_env.clone(),
                                (None, None) => {}
                            }
                        } else {
                            lines.push(format!("{}:", after_handler));
                            match (body_pred, handler_pred) {
                                (Some(body_block), Some(handler_block)) => {
                                    *env = self.merge_envs(
                                        lines,
                                        &body_env,
                                        &body_block,
                                        &handler_env,
                                        &handler_block,
                                    );
                                }
                                (Some(_), None) => *env = body_env,
                                (None, Some(_)) => *env = handler_env,
                                (None, None) => {}
                            }
                        }
                    } else if has_finally {
                        // try/finally without except: finally always runs after
                        // the try body. The flow is linear (body -> finally ->
                        // after_handler), so no phi-node merge is needed.
                        // Exception propagation through finally is not yet
                        // supported; a raise inside the try body goes to
                        // unhandled.
                        let finally_label = self.block("try_finally");
                        lines.push(format!("br label %{}", try_label));
                        lines.push(format!("{}:", try_label));
                        let mut body_env = env.clone();
                        let body_terminated =
                            self.statements(lines, body, &mut body_env, &finally_label);
                        if !body_terminated {
                            lines.push(format!("br label %{}", finally_label));
                        }
                        lines.push(format!("{}:", finally_label));
                        let mut finally_env = body_env.clone();
                        let finally_terminated =
                            self.statements(lines, finally_body, &mut finally_env, &after_handler);
                        if !finally_terminated {
                            lines.push(format!("br label %{}", after_handler));
                        }
                        lines.push(format!("{}:", after_handler));
                        if body_terminated {
                            *env = body_env;
                        } else {
                            *env = finally_env;
                        }
                    } else {
                        panic!("try without handler or finally is not compiled");
                    }
                }
                Stmt::Raise(Some(expr)) => {
                    let value = self.expression(lines, expr, env);
                    let value_i = self.as_i64(lines, value);
                    if let Some(slot) = &self.exception_slot {
                        lines.push(format!("store i64 {}, ptr {}", value_i, slot));
                    }
                    match self.handler_stack.last() {
                        Some(handler_label) => {
                            lines.push(format!("br label %{}", handler_label));
                        }
                        None => {
                            let message = self.string_global("Unhandled exception\n");
                            lines.push(format!("call i32 (ptr, ...) @printf(ptr @{message})"));
                            lines.push("call void @exit(i32 1)".to_string());
                            lines.push("unreachable".to_string());
                        }
                    }
                    return true;
                }
                Stmt::Raise(None) => {
                    // Bare `raise`: recharger l'exception courante depuis le slot et
                    // la propager au handler enclosant (ou signaler une exception
                    // non gérée s'il n'y en a pas).
                    if let Some(slot) = self.exception_slot.clone() {
                        let exc_val = self.temp("exc_val");
                        lines.push(format!("%{} = load i64, ptr {}", exc_val, slot));
                        match self.handler_stack.last() {
                            Some(handler_label) => {
                                lines.push(format!("br label %{}", handler_label));
                            }
                            None => {
                                let message = self.string_global("Unhandled exception\n");
                                lines.push(format!("call i32 (ptr, ...) @printf(ptr @{message})"));
                                lines.push("call void @exit(i32 1)".to_string());
                                lines.push("unreachable".to_string());
                            }
                        }
                    } else {
                        panic!("bare raise without exception slot");
                    }
                    return true;
                }
                Stmt::With { items, body } => {
                    // `with expr as name:` evaluates `expr` (an instance), binds
                    // `name` to the result of `__enter__`, runs the body, then
                    // calls `__exit__`. Only a single context manager item is
                    // supported; `__enter__`/`__exit__` are called when they
                    // exist on the instance's class.
                    if items.len() != 1 {
                        panic!("with multiple context managers is not compiled");
                    }
                    let (context_expr, as_name) = &items[0];
                    let context_value = self.expression(lines, context_expr, env);
                    let CgValue::Instance { class, pointer } = context_value else {
                        panic!("with context manager must be an instance");
                    };
                    let exit_label = self.block("with_exit");
                    let after_body = self.block("with_after_body");
                    // Call __enter__ and bind `as` to its result.
                    let enter_method = self
                        .methods
                        .get(&(class.clone(), "__enter__".to_string()))
                        .cloned();
                    if let Some(enter_method) = enter_method {
                        let enter_values = vec![CgValue::Instance {
                            class: class.clone(),
                            pointer: pointer.clone(),
                        }];
                        let enter_arguments =
                            self.call_arguments(lines, &enter_method, enter_values);
                        let enter_call = self.temp("call");
                        lines.push(format!(
                            "%{enter_call} = call i64 @rune_{}({})",
                            sanitize(&enter_method),
                            enter_arguments.join(", ")
                        ));
                        if let Some(name) = as_name {
                            env.insert(name.clone(), CgValue::Int(format!("%{enter_call}")));
                        }
                    } else if let Some(name) = as_name {
                        env.insert(
                            name.clone(),
                            CgValue::Instance {
                                class: class.clone(),
                                pointer: pointer.clone(),
                            },
                        );
                    }
                    // Run the body, jumping to after_body when it falls through.
                    let terminated = self.statements(lines, body, env, &after_body);
                    if !terminated {
                        lines.push(format!("br label %{after_body}"));
                    }
                    // Call __exit__(self, etype, value, traceback), then continue
                    // to the exit label. When no exception is active, etype,
                    // value and traceback are all 0 (None).
                    lines.push(format!("{}:", after_body));
                    let exit_method = self
                        .methods
                        .get(&(class.clone(), "__exit__".to_string()))
                        .cloned();
                    if let Some(exit_method) = exit_method {
                        let exit_values = vec![
                            CgValue::Instance {
                                class: class.clone(),
                                pointer: pointer.clone(),
                            },
                            CgValue::Int("0".to_string()),
                            CgValue::Int("0".to_string()),
                            CgValue::Int("0".to_string()),
                        ];
                        let exit_arguments = self.call_arguments(lines, &exit_method, exit_values);
                        let exit_call = self.temp("call");
                        lines.push(format!(
                            "%{exit_call} = call i64 @rune_{}({})",
                            sanitize(&exit_method),
                            exit_arguments.join(", ")
                        ));
                    }
                    if !terminated {
                        lines.push(format!("br label %{exit_label}"));
                    }
                    lines.push(format!("{}:", exit_label));
                }
                Stmt::Import { module, .. } => {
                    // `import math` is accepted as a no-op (the module is
                    // linked natively when its functions are used).
                    if module != "math" {
                        panic!("import of {module} is not compiled");
                    }
                }
                Stmt::FromImport { module, names, .. } => {
                    // `from math import name` binds each known math function
                    // to a synthetic function that will be defined at module
                    // level. Unknown names or other modules need the
                    // interpreter.
                    if module != "math" {
                        panic!("from import of {module} is not compiled");
                    }
                    for (name, alias) in names {
                        let bind_name = alias.as_ref().unwrap_or(name);
                        let synth_name = format!("math_{name}");
                        env.insert(
                            bind_name.clone(),
                            CgValue::Fn {
                                name: synth_name.clone(),
                                pointer: synth_name,
                            },
                        );
                    }
                }
                Stmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let value = self.expression(lines, condition, env);
                    let test = self.truth_test(lines, value);
                    let then_label = self.block("then");
                    let else_label = self.block("else");
                    let merge_label = self.block("merge");
                    lines.push(format!(
                        "br i1 %{test}, label %{then_label}, label %{else_label}"
                    ));
                    let (then_env, then_pred) =
                        self.branch(lines, then_body, env, &then_label, &merge_label, exit);
                    let (else_env, else_pred) =
                        self.branch(lines, else_body, env, &else_label, &merge_label, exit);
                    lines.push(format!("{merge_label}:"));
                    match (then_pred, else_pred) {
                        (Some(then), Some(else_)) => {
                            *env = self.merge_envs(lines, &then_env, &then, &else_env, &else_);
                        }
                        (Some(_), None) => *env = then_env,
                        (None, Some(_)) => *env = else_env,
                        (None, None) => {}
                    }
                }
                Stmt::For {
                    target,
                    iterable,
                    body,
                    ..
                } => {
                    self.for_loop(lines, target, iterable, body, env, exit);
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    self.while_loop(lines, condition, body, env, exit);
                }
            }
        }
        false
    }

    pub fn for_loop(
        &mut self,
        lines: &mut Vec<String>,
        target: &str,
        iterable: &Expr,
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) {
        let iterable_val = self.expression(lines, iterable, env);
        let (base_ptr, len) = match iterable_val {
            CgValue::IntList { ptr, len, .. } => (format!("%{ptr}"), len),
            CgValue::ListPtr(pointer) => {
                let len_reg = self.temp("len");
                lines.push(format!("%{len_reg} = load i64, ptr {pointer}"));
                (pointer, 0) // len will be loaded dynamically
            }
            _ => panic!("for loop iterable must be a list"),
        };

        let index_reg = self.temp("idx");
        lines.push(format!("%{index_reg} = alloca i64"));
        lines.push(format!("store i64 0, ptr %{index_reg}"));

        let check_label = self.block("for_check");
        let body_label = self.block("for_body");
        let cont_label = self.block("for_cont");
        let done_label = self.block("for_done");

        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{check_label}:"));

        let current_idx = self.temp("cur_idx");
        lines.push(format!("%{current_idx} = load i64, ptr %{index_reg}"));

        let limit = if len > 0 {
            len.to_string()
        } else {
            let limit_reg = self.temp("limit");
            lines.push(format!("%{limit_reg} = load i64, ptr {base_ptr}"));
            format!("%{limit_reg}")
        };

        let cond = self.temp("cond");
        lines.push(format!("%{cond} = icmp slt i64 %{current_idx}, {limit}"));
        lines.push(format!(
            "br i1 %{cond}, label %{body_label}, label %{done_label}"
        ));

        lines.push(format!("{body_label}:"));

        let elem_ptr = self.temp("elem_ptr");
        let offset = self.temp("offset");
        lines.push(format!("%{offset} = add i64 %{current_idx}, 1"));
        lines.push(format!(
            "%{elem_ptr} = getelementptr inbounds i64, ptr {base_ptr}, i64 %{offset}"
        ));
        let elem_val = self.temp("elem_val");
        lines.push(format!("%{elem_val} = load i64, ptr %{elem_ptr}"));

        env.insert(target.to_string(), CgValue::Int(format!("%{elem_val}")));

        self.loop_stack
            .push((cont_label.clone(), done_label.clone()));
        let terminated = self.statements(lines, body, env, exit);
        self.loop_stack.pop();
        if !terminated {
            lines.push(format!("br label %{cont_label}"));
        }

        lines.push(format!("{cont_label}:"));
        let next_idx = self.temp("next_idx");
        let cur2 = self.temp("cur_idx2");
        lines.push(format!("%{cur2} = load i64, ptr %{index_reg}"));
        lines.push(format!("%{next_idx} = add i64 %{cur2}, 1"));
        lines.push(format!("store i64 %{next_idx}, ptr %{index_reg}"));
        lines.push(format!("br label %{check_label}"));

        lines.push(format!("{done_label}:"));
        env.remove(target);
    }

    pub fn while_loop(
        &mut self,
        lines: &mut Vec<String>,
        condition: &Expr,
        body: &[Stmt],
        env: &mut Env,
        exit: &str,
    ) {
        let check_label = self.block("while_check");
        let body_label = self.block("while_body");
        let done_label = self.block("while_done");

        lines.push(format!("br label %{check_label}"));
        lines.push(format!("{check_label}:"));

        let cond_val = self.expression(lines, condition, env);
        let test = self.truth_test(lines, cond_val);
        lines.push(format!(
            "br i1 %{test}, label %{body_label}, label %{done_label}"
        ));

        lines.push(format!("{body_label}:"));
        self.loop_stack
            .push((check_label.clone(), done_label.clone()));
        let terminated = self.statements(lines, body, env, exit);
        self.loop_stack.pop();
        if !terminated {
            lines.push(format!("br label %{check_label}"));
        }

        lines.push(format!("{done_label}:"));
    }

    /// Closes a branch with an explicit end block, returning its label as the
    /// predecessor for phi nodes at the merge point (or None if terminated).
    pub fn close_branch(
        &mut self,
        lines: &mut Vec<String>,
        merge: &str,
        terminated: bool,
    ) -> Option<String> {
        if terminated {
            return None;
        }
        let end = self.block("branch_end");
        lines.push(format!("br label %{end}"));
        lines.push(format!("{end}:"));
        lines.push(format!("br label %{merge}"));
        Some(end)
    }

    /// Builds phi nodes for values that differ across two control-flow paths.
    pub fn merge_envs(
        &mut self,
        lines: &mut Vec<String>,
        left: &Env,
        left_pred: &str,
        right: &Env,
        right_pred: &str,
    ) -> Env {
        let mut merged = Env::new();
        let mut names: Vec<&String> = left.keys().collect();
        names.sort();
        for name in names {
            let left_value = &left[name];
            let Some(right_value) = right.get(name) else {
                continue;
            };
            if left_value == right_value {
                merged.insert(name.clone(), left_value.clone());
                continue;
            }
            assert!(
                left_value.phi_compatible(right_value),
                "merging incompatible values for {name} is not compiled"
            );
            let ty = left_value.llvm_type();
            let register = self.temp("merge");
            lines.push(format!(
                "%{register} = phi {ty} [ {}, %{left_pred} ], [ {}, %{right_pred} ]",
                left_value.operand(),
                right_value.operand()
            ));
            merged.insert(name.clone(), left_value.with_register(register));
        }
        merged
    }

    pub fn branch(
        &mut self,
        lines: &mut Vec<String>,
        body: &[Stmt],
        env: &Env,
        label: &str,
        merge: &str,
        exit: &str,
    ) -> (Env, Option<String>) {
        lines.push(format!("{label}:"));
        let mut path_env = env.clone();
        let terminated = self.statements(lines, body, &mut path_env, exit);
        let pred = self.close_branch(lines, merge, terminated);
        (path_env, pred)
    }

    pub fn expression(&mut self, lines: &mut Vec<String>, expr: &Expr, env: &mut Env) -> CgValue {
        match expr {
            Expr::Int(value) => CgValue::Int(value.to_string()),
            Expr::Float(value) => CgValue::Float(float_literal(*value)),
            Expr::Neg(value) => self.neg(lines, value, env),
            Expr::String(value) => CgValue::Str(self.string_global(value)),
            Expr::Name(name) => match env.get(name).cloned() {
                Some(value) => value,
                None => match name.as_str() {
                    "True" => CgValue::Bool("1".to_string()),
                    "False" => CgValue::Bool("0".to_string()),
                    _ => panic!("unknown name in codegen: {name}"),
                },
            },
            Expr::List(items) => self.list(lines, items, env),
            Expr::Binary { op, left, right } => self.binary(lines, *op, left, right, env),
            Expr::Call { name, args } => self.call(lines, name, args, env),
            Expr::Element(nodes) => {
                if !crate::core::element::is_renderable(nodes) {
                    panic!("dynamic element expressions are not compiled");
                }
                self.element(lines, nodes, env)
            }
            Expr::Conditional {
                condition,
                then_value,
                else_value,
            } => self.conditional(lines, condition, then_value, else_value, env),
            Expr::FString(parts) => self.fstring(lines, parts, env),
            Expr::Attribute { value, name } => self.attribute(lines, value, name, env),
            Expr::MethodCall { object, name, args } => {
                self.method_call(lines, object, name, args, env)
            }
            Expr::And { left, right } => self.short_circuit(lines, true, left, right, env),
            Expr::Or { left, right } => self.short_circuit(lines, false, left, right, env),
            Expr::Not(value) => self.not_expr(lines, value, env),
            Expr::Subscript { value, index } => self.subscript(lines, value, index, env),
            Expr::Tuple(items) => self.list(lines, items, env),
            Expr::Set(items) => {
                let mut value = self.list(lines, items, env);
                if let CgValue::IntList { element, .. } = &mut value {
                    *element = Some("set".to_string());
                }
                value
            }
            Expr::Dict(entries) => self.dict(lines, entries, env),
            Expr::ListComp { element, clauses } => {
                if clauses.len() != 1 {
                    panic!("list comp with multiple clauses is not compiled");
                }
                let clause = &clauses[0];
                self.list_comp(
                    lines,
                    element,
                    &clause.target,
                    &clause.iterable,
                    &clause.condition,
                    false,
                    env,
                )
            }
            Expr::SetComp { element, clauses } => {
                if clauses.len() != 1 {
                    panic!("set comp with multiple clauses is not compiled");
                }
                let clause = &clauses[0];
                self.list_comp(
                    lines,
                    element,
                    &clause.target,
                    &clause.iterable,
                    &clause.condition,
                    true,
                    env,
                )
            }
            Expr::DictComp {
                key,
                value,
                clauses,
            } => {
                if clauses.len() != 1 {
                    panic!("dict comp with multiple clauses is not compiled");
                }
                let clause = &clauses[0];
                self.dict_comp(
                    lines,
                    key,
                    value,
                    &clause.target,
                    &clause.iterable,
                    &clause.condition,
                    env,
                )
            }
            Expr::Named { target, value } => {
                let value = self.expression(lines, value, env);
                env.insert(target.clone(), value.clone());
                value
            }
            Expr::Lambda {
                parameters,
                defaults,
                body,
            } => {
                if defaults.iter().any(Option::is_some) || parameters.len() != 1 {
                    panic!("lambda with defaults or multiple params is not compiled");
                }
                let [param] = parameters.as_slice() else {
                    panic!("lambda with zero or multiple params is not compiled");
                };
                let lambda_name = format!("rune_lambda_{}", self.next);
                self.next += 1;

                // Build the lambda function body: entry -> eval body -> ret.
                let mut lambda_lines = Vec::new();
                lambda_lines.push(format!(
                    "define i64 @{}(i64 %{{}}) {{",
                    symbol(&lambda_name)
                ));
                lambda_lines.push("entry:".to_string());
                lambda_lines.push("%retval = alloca i64".to_string());
                lambda_lines.push("store i64 0, ptr %retval".to_string());

                // Bind the parameter to %0 (first arg).
                let param_slot = self.temp("lambda_param");
                lambda_lines.push(format!("%{} = alloca i64", param_slot));
                lambda_lines.push(format!("store i64 %0, ptr %{}", param_slot));

                // Evaluate the body with the parameter bound.
                let mut lambda_env = Env::new();
                lambda_env.insert(param.clone(), CgValue::Int(format!("%{}", param_slot)));
                let body_value = self.expression(&mut lambda_lines, body, &mut lambda_env);
                let body_i = self.as_i64(&mut lambda_lines, body_value);
                lambda_lines.push(format!("store i64 {}, ptr %retval", body_i));
                lambda_lines.push(format!("br label %exit"));
                lambda_lines.push("exit:".to_string());
                lambda_lines.push("%result = load i64, ptr %retval".to_string());
                lambda_lines.push("ret i64 %result".to_string());
                lambda_lines.push("}".to_string());

                self.lambdas.push((lambda_name.clone(), lambda_lines));

                CgValue::Fn {
                    name: lambda_name.clone(),
                    pointer: lambda_name.clone(),
                }
            }
            Expr::GenExpr { element, clauses } => {
                if clauses.len() != 1 {
                    panic!("gen expr with multiple clauses is not compiled");
                }
                let clause = &clauses[0];
                // Generator expression is materialized eagerly into a list.
                self.list_comp(
                    lines,
                    element,
                    &clause.target,
                    &clause.iterable,
                    &clause.condition,
                    false,
                    env,
                )
            }
            Expr::Slice { .. } | Expr::Named { .. } | Expr::Set(_) => {
                panic!("this expression is not compiled")
            }
        }
    }

    /// Python's unary minus on ints and bools, with overflow checking.
    pub fn neg(&mut self, lines: &mut Vec<String>, value: &Expr, env: &mut Env) -> CgValue {
        let value = self.expression(lines, value, env).as_int();
        let temp = self.temp("neg");
        self.checked_int(lines, "sub", "0", &value, &temp);
        CgValue::Int(format!("%{temp}"))
    }

    /// Python `not`: always yields a bool, for any truth-testable value.
    pub fn not_expr(&mut self, lines: &mut Vec<String>, value: &Expr, env: &mut Env) -> CgValue {
        let value = self.expression(lines, value, env);
        let test = self.truth_test(lines, value);
        let negated = self.temp("not");
        lines.push(format!("%{negated} = xor i1 %{test}, true"));
        self.bool_value(lines, &negated)
    }
}
