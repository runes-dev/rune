use super::*;

impl Interpreter {
    pub(super) fn construct(&mut self, class: &Class, values: Vec<Value>) -> Result<Value, String> {
        let instance = Instance {
            class: class.name.clone(),
            fields: HashMap::new(),
        };
        let Some((_, init)) = self.class_method(&class.name, "__init__") else {
            if !values.is_empty() {
                return Err(format!("{} takes no arguments", class.name));
            }
            return Ok(Value::Instance(instance));
        };
        let Some(self_name) = init.parameters.first().cloned() else {
            return Err(format!("__init__ of {} needs self", class.name));
        };
        if init.parameters.len() != values.len() + 1 {
            return Err(format!(
                "{} expects {} arguments, got {}",
                class.name,
                init.parameters.len() - 1,
                values.len()
            ));
        }
        let mut scope: HashMap<String, Value> = init
            .parameters
            .iter()
            .skip(1)
            .cloned()
            .zip(values)
            .collect();
        self.method_context
            .push((class.name.clone(), instance.clone()));
        scope.insert(self_name.clone(), Value::Instance(instance));
        let flow = self.exec_block(&init.body, &mut scope);
        self.method_context.pop();
        match flow? {
            Flow::Return(_) => return Err(format!("'return' in __init__ of {}", class.name)),
            Flow::Break | Flow::Continue => {
                return Err("'break' outside loop".to_string());
            }
            Flow::Normal => {}
        }
        match scope.remove(&self_name) {
            Some(Value::Instance(instance)) => Ok(Value::Instance(instance)),
            _ => Err(format!("__init__ of {} lost self", class.name)),
        }
    }

    pub(super) fn binary(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let left = self.eval(left, local)?;
        let right = self.eval(right, local)?;
        binary_values(op, &left, &right)
    }

    pub(super) fn call(
        &mut self,
        name: &str,
        args: &[crate::core::syntax::ast::Argument],
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let mut positional = Vec::with_capacity(args.len());
        let mut keywords = Vec::new();
        for arg in args {
            let value = self.eval(&arg.value, local)?;
            match &arg.name {
                Some(name) => keywords.push((name.clone(), value)),
                None => positional.push(value),
            }
        }
        if let Some(callable) = local.get(name).cloned() {
            self.global_source.push(local.clone());
            let result = self.call_value(callable, positional, keywords);
            let updated = self.global_source.pop().expect("pushed above");
            for (name, value) in updated {
                local.insert(name, value);
            }
            return result;
        }
        if name == "super" && positional.is_empty() && keywords.is_empty() {
            let Some((class, instance)) = self.method_context.last().cloned() else {
                return Err("RuntimeError: super(): no arguments".to_string());
            };
            return Ok(Value::Super {
                class,
                instance: Box::new(instance),
            });
        }
        if is_exception_name(name) {
            let message = positional
                .iter()
                .map(Value::display)
                .collect::<Vec<_>>()
                .join(", ");
            return Ok(Value::Exception {
                kind: name.to_string(),
                message,
            });
        }
        if let Some(value) = self.builtin(name, &positional, &keywords)? {
            return Ok(value);
        }
        if let Some(class) = self.classes.get(name).cloned() {
            return self.construct(&class, positional);
        }
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("NameError: name '{name}' is not defined"))?;
        let defaults = self.defaults.get(name).cloned().unwrap_or_default();
        let mut scope = bind_arguments(
            name,
            &function.parameters,
            &function.keyword_only,
            &defaults,
            function.vararg.as_deref(),
            function.kwarg.as_deref(),
            positional,
            keywords,
        )?;
        self.global_source.push(local.clone());
        self.control_names.push((Vec::new(), Vec::new()));
        let flow = self.exec_block(&function.body, &mut scope);
        let (globals, _) = self.control_names.pop().expect("pushed above");
        for name in globals {
            if let Some(value) = scope.get(&name).cloned() {
                if let Some(source) = self.global_source.last_mut() {
                    source.insert(name, value);
                }
            }
        }
        let updated = self.global_source.pop().expect("pushed above");
        for (name, value) in updated {
            local.insert(name, value);
        }
        match flow? {
            Flow::Return(result) => Ok(result),
            Flow::Normal => Ok(Value::None),
            Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
        }
    }

    /// Calls a callable value with already evaluated arguments.
    pub(super) fn call_value(
        &mut self,
        callable: Value,
        positional: Vec<Value>,
        keywords: Vec<(String, Value)>,
    ) -> Result<Value, String> {
        match callable {
            Value::Callable {
                function,
                defaults,
                closure,
            } => {
                let mut scope = bind_arguments(
                    &function.name,
                    &function.parameters,
                    &function.keyword_only,
                    &defaults,
                    function.vararg.as_deref(),
                    function.kwarg.as_deref(),
                    positional,
                    keywords,
                )?;
                if let Some(closure) = &closure {
                    for (name, value) in closure.borrow().iter() {
                        scope.entry(name.clone()).or_insert_with(|| value.clone());
                    }
                }
                scope
                    .entry(function.name.clone())
                    .or_insert(Value::Callable {
                        function: function.clone(),
                        defaults: defaults.clone(),
                        closure: closure.clone(),
                    });
                self.control_names.push((Vec::new(), Vec::new()));
                let flow = self.exec_block(&function.body, &mut scope);
                let (globals, nonlocals) = self.control_names.pop().expect("pushed above");
                for name in globals {
                    if let Some(value) = scope.get(&name).cloned() {
                        if let Some(source) = self.global_source.last_mut() {
                            source.insert(name, value);
                        }
                    }
                }
                for name in nonlocals {
                    if let Some(value) = scope.get(&name).cloned() {
                        if let Some(closure) = &closure {
                            closure.borrow_mut().insert(name.clone(), value.clone());
                        }
                        if let Some(source) = self.global_source.last_mut() {
                            source.insert(name, value);
                        }
                    }
                }
                match flow? {
                    Flow::Return(result) => Ok(result),
                    Flow::Normal => Ok(Value::None),
                    Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
                }
            }
            Value::Builtin(name) | Value::Type(name) => self
                .builtin(name, &positional, &keywords)?
                .ok_or_else(|| format!("'{name}' is not callable")),
            Value::Class(name) => {
                let class = self
                    .classes
                    .get(&name)
                    .cloned()
                    .ok_or_else(|| format!("NameError: name '{name}' is not defined"))?;
                self.construct(&class, positional)
            }
            other => Err(format!("'{}' object is not callable", other.type_name())),
        }
    }

    /// One builtin function, or `None` when the name is not a builtin.
    pub(super) fn builtin(
        &mut self,
        name: &str,
        positional: &[Value],
        keywords: &[(String, Value)],
    ) -> Result<Option<Value>, String> {
        let value = match name {
            "print" => {
                let mut separator = " ".to_string();
                let mut end = "\n".to_string();
                for (keyword, value) in keywords {
                    match keyword.as_str() {
                        "sep" => separator = value.as_str()?.to_string(),
                        "end" => end = value.as_str()?.to_string(),
                        other => {
                            return Err(format!(
                                "'{other}' is an invalid keyword argument for print()"
                            ))
                        }
                    }
                }
                let text = positional
                    .iter()
                    .map(Value::display)
                    .collect::<Vec<_>>()
                    .join(&separator);
                self.write(&text);
                self.write(&end);
                Value::None
            }
            "sum" => {
                let [iterable, rest @ ..] = positional else {
                    return Err("sum() takes at least 1 argument".to_string());
                };
                let mut total = match rest {
                    [] => Value::Int(0),
                    [start] => start.clone(),
                    _ => return Err("sum() takes at most 2 arguments".to_string()),
                };
                for item in iterable.items()? {
                    total = binary_values(BinaryOp::Add, &total, &item)?;
                }
                total
            }
            "range" => {
                let numbers: Vec<i64> = positional
                    .iter()
                    .map(Value::as_int)
                    .collect::<Result<_, _>>()
                    .map_err(|_| "range() arguments must be integers".to_string())?;
                let (start, stop, step) = match numbers.as_slice() {
                    [stop] => (0, *stop, 1),
                    [start, stop] => (*start, *stop, 1),
                    [start, stop, step] => (*start, *stop, *step),
                    _ => return Err("range() takes 1 to 3 arguments".to_string()),
                };
                if step == 0 {
                    return Err("range() arg 3 must not be zero".to_string());
                }
                Value::Range { start, stop, step }
            }
            "len" => {
                let [value] = positional else {
                    return Err("len() takes exactly one argument".to_string());
                };
                Value::Int(value.len()? as i64)
            }
            "str" => match positional {
                [] => Value::Str(String::new()),
                [value] => Value::Str(value.display()),
                _ => return Err("str() takes at most 1 argument".to_string()),
            },
            "int" => match positional {
                [] => Value::Int(0),
                [Value::Bool(value)] => Value::Int(i64::from(*value)),
                [Value::Int(value)] => Value::Int(*value),
                [Value::Float(value)] => Value::Int(math_to_int(*value)?),
                [Value::Str(text)] => Value::Int(
                    text.trim()
                        .parse()
                        .map_err(|_| format!("invalid literal for int(): '{text}'"))?,
                ),
                [value] => return Err(format!("int() cannot convert {}", value.type_name())),
                _ => return Err("int() takes at most 1 argument".to_string()),
            },
            "float" => match positional {
                [] => Value::Float(0.0),
                [Value::Bool(value)] => Value::Float(if *value { 1.0 } else { 0.0 }),
                [Value::Int(value)] => Value::Float(*value as f64),
                [Value::Float(value)] => Value::Float(*value),
                [Value::Str(text)] => Value::Float(
                    text.trim()
                        .parse()
                        .map_err(|_| format!("could not convert string to float: '{text}'"))?,
                ),
                [value] => return Err(format!("float() cannot convert {}", value.type_name())),
                _ => return Err("float() takes at most 1 argument".to_string()),
            },
            "bool" => match positional {
                [] => Value::Bool(false),
                [value] => Value::Bool(value.truthy()),
                _ => return Err("bool() takes at most 1 argument".to_string()),
            },
            "abs" => {
                let [value] = positional else {
                    return Err("abs() takes exactly one argument".to_string());
                };
                match value {
                    Value::Int(value) => checked_int(value.checked_abs())?,
                    Value::Float(value) => Value::Float(value.abs()),
                    other => {
                        return Err(format!("bad operand type for abs(): {}", other.type_name()))
                    }
                }
            }
            "min" | "max" => {
                let items = match positional {
                    [one] => one.items()?,
                    many => many.to_vec(),
                };
                let mut items = items.into_iter();
                let Some(first) = items.next() else {
                    return Err(format!("{name}() arg is an empty sequence"));
                };
                let mut best = first;
                for item in items {
                    let ordering = values_compare(&item, &best)
                        .ok_or_else(|| format!("'{name}' arguments are not comparable"))?;
                    let better = if name == "min" {
                        ordering.is_lt()
                    } else {
                        ordering.is_gt()
                    };
                    if better {
                        best = item;
                    }
                }
                best
            }
            "list" => match positional {
                [] => Value::List(Vec::new()),
                [value] => Value::List(value.items()?),
                _ => return Err("list() takes at most 1 argument".to_string()),
            },
            "math.sqrt" => {
                let value = one_argument(positional, "sqrt")?.as_float()?;
                if value < 0.0 {
                    return Err(format!(
                        "ValueError: expected a nonnegative input, got {}",
                        format_float(value)
                    ));
                }
                Value::Float(value.sqrt())
            }
            "math.floor" => Value::Int(math_to_int(
                one_argument(positional, "floor")?.as_float()?.floor(),
            )?),
            "math.ceil" => Value::Int(math_to_int(
                one_argument(positional, "ceil")?.as_float()?.ceil(),
            )?),
            "math.trunc" => Value::Int(math_to_int(
                one_argument(positional, "trunc")?.as_float()?.trunc(),
            )?),
            "math.fabs" => Value::Float(one_argument(positional, "fabs")?.as_float()?.abs()),
            "math.exp" => Value::Float(one_argument(positional, "exp")?.as_float()?.exp()),
            "math.pow" => {
                let [base, exponent] = positional else {
                    return Err("math.pow() takes 2 arguments".to_string());
                };
                Value::Float(base.as_float()?.powf(exponent.as_float()?))
            }
            "math.log" => {
                let [value, rest @ ..] = positional else {
                    return Err("math.log() takes at least 1 argument".to_string());
                };
                let value = value.as_float()?;
                match rest {
                    [] => Value::Float(math_log(value)?),
                    [base] => Value::Float(math_log(value)? / math_log(base.as_float()?)?),
                    _ => return Err("math.log() takes at most 2 arguments".to_string()),
                }
            }
            "math.log10" => Value::Float(math_log(one_argument(positional, "log10")?.as_float()?)?),
            "math.log2" => Value::Float(math_log(one_argument(positional, "log2")?.as_float()?)?),
            "math.sin" => Value::Float(one_argument(positional, "sin")?.as_float()?.sin()),
            "math.cos" => Value::Float(one_argument(positional, "cos")?.as_float()?.cos()),
            "math.tan" => Value::Float(one_argument(positional, "tan")?.as_float()?.tan()),
            "math.asin" | "math.acos" => {
                let value =
                    one_argument(positional, name.trim_start_matches("math."))?.as_float()?;
                if !(-1.0..=1.0).contains(&value) {
                    return Err(format!(
                        "ValueError: expected a number in range from -1 up to 1, got {}",
                        format_float(value)
                    ));
                }
                Value::Float(if name == "math.asin" {
                    value.asin()
                } else {
                    value.acos()
                })
            }
            "math.atan" => Value::Float(one_argument(positional, "atan")?.as_float()?.atan()),
            "math.atan2" => {
                let [y, x] = positional else {
                    return Err("math.atan2() takes 2 arguments".to_string());
                };
                Value::Float(y.as_float()?.atan2(x.as_float()?))
            }
            "math.hypot" => {
                let mut total = 0.0;
                for value in positional {
                    let value = value.as_float()?;
                    total += value * value;
                }
                Value::Float(total.sqrt())
            }
            "math.degrees" => Value::Float(
                one_argument(positional, "degrees")?
                    .as_float()?
                    .to_degrees(),
            ),
            "math.radians" => Value::Float(
                one_argument(positional, "radians")?
                    .as_float()?
                    .to_radians(),
            ),
            "math.isqrt" => {
                let value = one_argument(positional, "isqrt")?.as_int()?;
                if value < 0 {
                    return Err("ValueError: math domain error".to_string());
                }
                Value::Int((value as f64).sqrt() as i64)
            }
            "math.fmod" => {
                let [x, y] = positional else {
                    return Err("math.fmod() takes 2 arguments".to_string());
                };
                Value::Float(x.as_float()? % y.as_float()?)
            }
            "math.gcd" => {
                let mut result = 0i64;
                for value in positional {
                    result = gcd(result, value.as_int()?.abs());
                }
                Value::Int(result)
            }
            "math.factorial" => {
                let value = one_argument(positional, "factorial")?.as_int()?;
                if value < 0 {
                    return Err(
                        "ValueError: factorial() not defined for negative values".to_string()
                    );
                }
                Value::Int((1..=value).product::<i64>())
            }
            "open" => {
                let (path, mode) = match positional {
                    [path] => (path.as_str()?.to_string(), "r".to_string()),
                    [path, mode] => (path.as_str()?.to_string(), mode.as_str()?.to_string()),
                    _ => return Err("open() takes 1 or 2 arguments".to_string()),
                };
                Value::File(Box::new(open_file(&path, &mode)?))
            }
            "set" => match positional {
                [] => Value::Set(Vec::new()),
                [value] => {
                    let mut items = Vec::new();
                    for item in value.items()? {
                        set_insert(&mut items, item);
                    }
                    Value::Set(items)
                }
                _ => return Err("set() takes at most 1 argument".to_string()),
            },
            "tuple" => match positional {
                [] => Value::Tuple(Vec::new()),
                [value] => Value::Tuple(value.items()?),
                _ => return Err("tuple() takes at most 1 argument".to_string()),
            },
            "dict" => match positional {
                [] => Value::Dict(Vec::new()),
                [value] => Value::Dict(value.dict_entries()?),
                _ => return Err("dict() takes at most 1 argument".to_string()),
            },
            "enumerate" => {
                let (iterable, mut start) = match positional {
                    [iterable] => (iterable, 0),
                    [iterable, start] => (iterable, start.as_int()?),
                    _ => return Err("enumerate() takes 1 or 2 arguments".to_string()),
                };
                for (keyword, value) in keywords {
                    match keyword.as_str() {
                        "start" => start = value.as_int()?,
                        other => {
                            return Err(format!("enumerate() got an unexpected keyword '{other}'"))
                        }
                    }
                }
                Value::List(
                    iterable
                        .items()?
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| {
                            Value::Tuple(vec![Value::Int(index as i64 + start), item])
                        })
                        .collect(),
                )
            }
            "zip" => {
                let sequences: Vec<Vec<Value>> = positional
                    .iter()
                    .map(Value::items)
                    .collect::<Result<_, _>>()?;
                let shortest = sequences.iter().map(Vec::len).min().unwrap_or(0);
                Value::List(
                    (0..shortest)
                        .map(|index| {
                            Value::Tuple(
                                sequences
                                    .iter()
                                    .map(|sequence| sequence[index].clone())
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            }
            "sorted" => {
                let [iterable] = positional else {
                    return Err(format!(
                        "sorted expected 1 argument, got {}",
                        positional.len()
                    ));
                };
                let mut reverse = false;
                let mut key = None;
                for (keyword, value) in keywords {
                    match keyword.as_str() {
                        "reverse" => reverse = value.truthy(),
                        "key" => key = Some(value.clone()),
                        other => {
                            return Err(format!("sorted() got an unexpected keyword '{other}'"))
                        }
                    }
                }
                let mut items = iterable.items()?;
                if let Some(key) = key {
                    let mut keyed = Vec::with_capacity(items.len());
                    for item in items {
                        let value = self.call_value(key.clone(), vec![item.clone()], Vec::new())?;
                        keyed.push((value, item));
                    }
                    items = sort_keyed(keyed, reverse)?;
                } else {
                    let mut error = None;
                    items.sort_by(|a, b| match values_compare(a, b) {
                        Some(ordering) => {
                            if reverse {
                                ordering.reverse()
                            } else {
                                ordering
                            }
                        }
                        None => {
                            error = Some(format!(
                                "'<' not supported between instances of '{}' and '{}'",
                                a.type_name(),
                                b.type_name()
                            ));
                            std::cmp::Ordering::Equal
                        }
                    });
                    if let Some(error) = error {
                        return Err(error);
                    }
                }
                Value::List(items)
            }
            "map" => {
                let [callable, iterable] = positional else {
                    return Err("map() takes 2 arguments".to_string());
                };
                let mut values = Vec::new();
                for item in iterable.items()? {
                    values.push(self.call_value(callable.clone(), vec![item], Vec::new())?);
                }
                Value::List(values)
            }
            "filter" => {
                let [callable, iterable] = positional else {
                    return Err("filter() takes 2 arguments".to_string());
                };
                let mut values = Vec::new();
                for item in iterable.items()? {
                    let keep = match callable {
                        Value::None => item.truthy(),
                        other => self
                            .call_value(other.clone(), vec![item.clone()], Vec::new())?
                            .truthy(),
                    };
                    if keep {
                        values.push(item);
                    }
                }
                Value::List(values)
            }
            "reversed" => {
                let mut items = one_argument(positional, "reversed")?.items()?;
                items.reverse();
                Value::List(items)
            }
            "any" => Value::Bool(
                one_argument(positional, "any")?
                    .items()?
                    .iter()
                    .any(Value::truthy),
            ),
            "all" => Value::Bool(
                one_argument(positional, "all")?
                    .items()?
                    .iter()
                    .all(Value::truthy),
            ),
            "repr" => Value::Str(one_argument(positional, "repr")?.repr()),
            "format" => match positional {
                [value] => Value::Str(format_value(value, "")?),
                [value, spec] => Value::Str(format_value(value, spec.as_str()?)?),
                _ => return Err("format() takes 1 or 2 arguments".to_string()),
            },
            "round" => match positional {
                [value] => match value {
                    Value::Float(number) => {
                        Value::Int(math_to_int(crate::helpers::text::rounding::round_float(*number, 0))?)
                    }
                    other => Value::Int(crate::helpers::text::rounding::round_int(other.as_int()?, 0)),
                },
                [value, digits] => {
                    let digits = digits.as_int()?;
                    match value {
                        Value::Float(number) => {
                            Value::Float(crate::helpers::text::rounding::round_float(*number, digits))
                        }
                        other => Value::Int(crate::helpers::text::rounding::round_int(other.as_int()?, digits)),
                    }
                }
                _ => return Err("round() takes 1 or 2 arguments".to_string()),
            },
            "chr" => {
                let code = one_argument(positional, "chr")?.as_int()?;
                match u32::try_from(code).ok().and_then(char::from_u32) {
                    Some(character) => Value::Str(character.to_string()),
                    None => return Err("chr() arg not in range".to_string()),
                }
            }
            "ord" => {
                let text = one_argument(positional, "ord")?.as_str()?;
                let mut characters = text.chars();
                match (characters.next(), characters.next()) {
                    (Some(character), None) => Value::Int(character as i64),
                    _ => return Err("ord() expected a character".to_string()),
                }
            }
            "hex" => Value::Str(format!(
                "0x{:x}",
                one_argument(positional, "hex")?.as_int()?
            )),
            "bin" => Value::Str(format!(
                "0b{:b}",
                one_argument(positional, "bin")?.as_int()?
            )),
            "oct" => Value::Str(format!(
                "0o{:o}",
                one_argument(positional, "oct")?.as_int()?
            )),
            "pow" => match positional {
                [base, exponent] => binary_values(BinaryOp::Pow, base, exponent)?,
                [base, exponent, modulus] => Value::Int(modular_pow(
                    base.as_int()?,
                    exponent.as_int()?,
                    modulus.as_int()?,
                )?),
                _ => return Err("pow() takes 2 or 3 arguments".to_string()),
            },
            "divmod" => {
                let [a, b] = positional else {
                    return Err("divmod() takes 2 arguments".to_string());
                };
                Value::Tuple(vec![
                    binary_values(BinaryOp::FloorDiv, a, b)?,
                    binary_values(BinaryOp::Mod, a, b)?,
                ])
            }
            "type" => match positional {
                [value] => Value::Type(value.type_name()),
                _ => return Err("type() takes 1 argument".to_string()),
            },
            "isinstance" => {
                let [value, types] = positional else {
                    return Err("isinstance() takes 2 arguments".to_string());
                };
                let candidates = match types {
                    Value::Tuple(entries) => entries.clone(),
                    other => vec![other.clone()],
                };
                let mut matches = false;
                for candidate in &candidates {
                    matches = match candidate {
                        Value::Type(name) => value.matches_type(name),
                        Value::Class(name) => match value {
                            Value::Instance(instance) => self.class_is(&instance.class, name),
                            _ => false,
                        },
                        _ => return Err("isinstance() arg 2 must be a type".to_string()),
                    };
                    if matches {
                        break;
                    }
                }
                Value::Bool(matches)
            }
            _ => return Ok(None),
        };
        Ok(Some(value))
    }
}
