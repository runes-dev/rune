use super::*;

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
