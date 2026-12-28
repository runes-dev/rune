use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_string_parameter_is_a_pointer() {
        let items = crate::core::syntax::parser::parse(
            "def greet(name: str):\n    print(name)\n\n\ngreet(\"hi\")\n",
        )
        .unwrap();
        let ir = emit_ir(&items);
        assert!(ir.contains("define i64 @rune_greet(ptr %name)"), "{ir}");
        assert!(ir.contains("@rune_greet(ptr %"), "{ir}");
    }

    #[test]
    fn test_static_element_is_compiled_to_a_string() {
        let items = crate::core::syntax::parser::parse("print(<p>hi</p>)\n").unwrap();
        let ir = emit_ir(&items);
        assert!(ir.contains("@rune_str_"), "{ir}");
        assert!(ir.contains("call i32 (ptr, ...) @printf"));
    }
    use crate::core::syntax::parser;

    #[test]
    fn test_emit_ir_declares_the_compiled_function() {
        let items = parser::parse(include_str!("../../../examples/fib.py")).unwrap();
        assert!(emit_ir(&items).contains("define i64 @rune_fib(i64 %n)"));
    }

    #[test]
    fn test_emit_ir_calls_printf_for_print() {
        let items = parser::parse("print(1)\n").unwrap();
        assert!(emit_ir(&items).contains("call i32 (ptr, ...) @printf"));
    }

    #[test]
    fn test_emit_ir_uses_a_wide_integer_format() {
        let items = parser::parse("print(1)\n").unwrap();
        assert!(emit_ir(&items).contains("c\"%lld\\0A\\00\""));
    }

    #[test]
    fn test_try_emit_ir_declines_source_the_codegen_cannot_lower() {
        // `import os` (module non-math) ne peut pas être compilé -> panic
        // dans le codegen -> try_emit_ir retourne None.
        let items = parser::parse("import os\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_returns_ir_for_the_native_subset() {
        let items = parser::parse(include_str!("../../../examples/fib.py")).unwrap();
        assert!(try_emit_ir(&items)
            .unwrap()
            .contains("define i64 @rune_fib"));
    }

    #[test]
    fn test_emit_ir_branches_on_a_condition() {
        let source = "def f(n):\n    if n:\n        return 1\n    return 0\n";
        let items = parser::parse(source).unwrap();
        assert!(emit_ir(&items).contains("icmp ne i64"));
    }

    #[test]
    fn test_emit_ir_checks_integer_overflow() {
        for (source, intrinsic) in [
            (
                "def f(n):\n    return n + 1\n",
                "@llvm.sadd.with.overflow.i64",
            ),
            (
                "def f(n):\n    return n - 1\n",
                "@llvm.ssub.with.overflow.i64",
            ),
            (
                "def f(n):\n    return n * 2\n",
                "@llvm.smul.with.overflow.i64",
            ),
        ] {
            let ir = emit_ir(&parser::parse(source).unwrap());
            assert!(ir.contains(intrinsic), "{source}: {ir}");
            assert!(ir.contains("overflow:"), "{source}: {ir}");
        }
    }

    #[test]
    fn test_emit_ir_omits_the_overflow_block_without_arithmetic() {
        let ir = emit_ir(&parser::parse("def f(n):\n    return n < 1\n").unwrap());
        assert!(!ir.contains("overflow:"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_accepts_while_loop() {
        let source =
            "i = 0\ntotal = 0\nwhile i < 3:\n    total = total + i\n    i = i + 1\nprint(total)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("while loop should be native-compilable");
        assert!(ir.contains("while_check"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_accepts_aug_assign() {
        let source = "n = 1\nn += 2\nn *= 3\nprint(n)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("aug assign should be native-compilable");
        assert!(ir.contains("@llvm.sadd.with.overflow.i64"), "{ir}");
        assert!(ir.contains("@llvm.smul.with.overflow.i64"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_accepts_break_and_continue() {
        let source = "i = 0\ntotal = 0\nwhile i < 10:\n    i = i + 1\n    if i == 3:\n        continue\n    if i == 8:\n        break\n    total = total + i\nprint(total)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("break/continue should be native-compilable");
        assert!(ir.contains("br label %"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_accepts_break_and_continue_in_for_loop() {
        let source = "total = 0\nfor i in [1, 2, 3, 4, 5]:\n    if i == 2:\n        continue\n    if i == 5:\n        break\n    total = total + i\nprint(total)\n";
        let items = parser::parse(source).unwrap();
        assert!(try_emit_ir(&items).is_some());
    }

    #[test]
    fn test_try_emit_ir_declines_break_outside_loop() {
        let items = parser::parse("break\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_not() {
        let items = parser::parse("print(not False)\nprint(not 0)\n").unwrap();
        let ir = try_emit_ir(&items).expect("not should be native-compilable");
        assert!(ir.contains("xor i1"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_short_circuit_and_or() {
        let source =
            "a = 0 and 9223372036854775807\nb = 1 or 9223372036854775807\nprint(a)\nprint(b)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("short-circuit and/or should be native-compilable");
        assert!(ir.contains("logicval"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_mixed_short_circuit_operands() {
        let items = parser::parse("print(False and 5)\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_unary_negation() {
        let items = parser::parse("x = 7\nprint(-5)\nprint(-x)\n").unwrap();
        let ir = try_emit_ir(&items).expect("unary negation should be native-compilable");
        assert!(ir.contains("@llvm.ssub.with.overflow.i64(i64 0,"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_negation_of_string() {
        let items = parser::parse("print(-\"a\")\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_subscript_and_assignment() {
        let source =
            "items = [4, 5, 6]\nprint(items[0])\nprint(items[-1])\nitems[1] = 9\nprint(items[1])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items)
            .expect("list subscript and item assignment should be native-compilable");
        assert!(ir.contains("idx_ok"), "{ir}");
        assert!(ir.contains("idx_err"), "{ir}");
        assert!(ir.contains("idx_adjust"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_slice_subscript() {
        let items = parser::parse("print([1, 2][0:1])\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_assign_targets() {
        let source = "a = b = 5\nitems = [1, 2, 3]\na = b = items[2]\nprint(a)\nprint(b)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("chained assignment should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_aug_assign_target() {
        let source =
            "items = [1, 2, 3]\nitems[0] += 2\nitems[-1] *= 3\nprint(items[0])\nprint(items[2])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items)
            .expect("augmented subscript assignment should be native-compilable");
        assert!(ir.contains("idx_ok"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_tuple_unpacking() {
        let items = parser::parse("a, b = [1, 2]\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_set_attribute() {
        let source = "class Counter:\n    def __init__(self, start):\n        self.start = start\n\nc = Counter(5)\nc.start = 9\nprint(c.start)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("set attribute should be native-compilable");
        assert!(ir.contains("define ptr @rune_Counter"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_set_attribute_on_string_field() {
        let source = "class Box:\n    def __init__(self, label):\n        self.label = label\n\nb = Box(\"x\")\nb.label = \"y\"\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_del() {
        let source = "x = 5\ny = 2\ndel x\nx = y\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("del should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_del_of_undefined_name() {
        let items = parser::parse("del missing\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_global() {
        let source = "global x\nx = 1\nx = 2\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("global scope declaration should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_assert() {
        let source = "x = 5\nassert x == 5\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("assert should be native-compilable");
        assert!(ir.contains("assert_fail"), "{ir}");
        assert!(ir.contains("unreachable"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_assert_non_string_message() {
        let items = parser::parse("assert False, x\n").unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_named() {
        let source = "x = 0\nif (n := 3) > 0:\n    print(n)\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("named expression should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_slice() {
        let source = "items = [1, 2, 3, 4, 5]\nx = items[1:4]\nprint(x[0])\nprint(x[2])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("slice should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_slice_with_step() {
        let source = "items = [1, 2, 3]\nprint(items[1:4:2])\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_tuple() {
        let source = "t = (1, 2, 3)\nprint(t[0])\nprint(t[-1])\nprint(t[1])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("tuple should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_dict() {
        let source = "d = {1: 10, 2: 20}\nprint(d[1])\nprint(d[2])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("dict should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_dict_non_int_key() {
        let source = "d = {\"a\": 1}\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_list_comp() {
        let source = "items = [1, 2, 3, 4, 5]\nsquares = [x * x for x in items]\nprint(squares[0])\nprint(squares[4])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list comp should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_list_comp_with_if() {
        let source = "items = [1, 2, 3, 4, 5]\nevens = [x for x in items if x % 2 == 0]\nprint(evens[0])\nprint(evens[1])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("list comp with if should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_set_and_in() {
        let source = "s = {1, 2, 3}\nprint(2 in s)\nprint(5 in s)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("set and in should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_set_float_element() {
        let source = "s = {1.5}\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_set_comp() {
        let source = "items = [1, 2, 3, 4, 5]\nsquares = {x * x for x in items}\nprint(4 in squares)\nprint(25 in squares)\nprint(10 in squares)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("set comp should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_dict_comp() {
        let source =
            "items = [1, 2, 3]\nd = {x: x * 10 for x in items}\nprint(d[1])\nprint(d[3])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("dict comp should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_lambda() {
        let source = "f = lambda x: x + 1\nprint(f(5))\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("lambda should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_float() {
        let source = "x = 3.5\ny = 2.0\nprint(x + y)\nprint(x * y)\nprint(x > y)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("float should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_declines_float_to_int_conversion() {
        // Implicit float->int conversion is not compiled yet.
        let source = "x = int(3.5)\n";
        let items = parser::parse(source).unwrap();
        assert_eq!(try_emit_ir(&items), None);
    }

    #[test]
    fn test_try_emit_ir_compiles_gen_expr() {
        // Generator expression is materialized eagerly into a list for the MVP.
        let source = "items = [1, 2, 3]\ng = (x * 2 for x in items)\nprint(g[0])\nprint(g[2])\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("gen expr should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_try_raise() {
        let source = "x = 1\ntry:\n    raise x\nexcept:\n    x = 2\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("try/raise should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }

    #[test]
    fn test_try_emit_ir_compiles_try_no_raise() {
        let source = "x = 1\ntry:\n    x = 2\nexcept:\n    x = 3\nprint(x)\n";
        let items = parser::parse(source).unwrap();
        let ir = try_emit_ir(&items).expect("try/except should be native-compilable");
        assert!(ir.contains("define i64 @main"), "{ir}");
    }
}
