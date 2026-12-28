use super::*;

#[test]
fn test_run_prints_fib_20() {
    let source = include_str!("../../../../examples/fib.py").replace("fib(35)", "fib(20)");
    let items = parser::parse(&source).unwrap();
    let mut interpreter = Interpreter::default();
    assert_eq!(interpreter.run(&items).unwrap(), vec!["6765".to_string()]);
}

#[test]
fn test_run_uses_truthiness_in_a_python_condition() {
    let source = "def f(items):\n    if items:\n        return 1\n    else:\n        return 0\nprint(f([]))\nprint(f([1]))\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert_eq!(
        interpreter.run(&items).unwrap(),
        vec!["0".to_string(), "1".to_string()]
    );
}

#[test]
fn test_run_reports_undefined_name() {
    let items = parser::parse("print(missing)\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_uses_else_branch() {
    let source =
        "def f(n):\n    if n:\n        return 1\n    else:\n        return 2\nprint(f(0))\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert_eq!(interpreter.run(&items).unwrap(), vec!["2".to_string()]);
}

#[test]
fn test_run_renders_an_element() {
    let output =
        lines("def Greeting(label):\n    return <p>{label}</p>\nprint(Greeting(\"hi\"))\n");
    assert_eq!(output, vec!["<p>hi</p>".to_string()]);
}

#[test]
fn test_run_renders_attributes() {
    let output = lines(
            "def Input(value):\n    return <input class=\"field\" value={value} disabled />\nprint(Input(\"x\"))\n",
        );
    assert_eq!(
        output,
        vec!["<input class=\"field\" value=\"x\" disabled />".to_string()]
    );
}

#[test]
fn test_run_expands_a_component_without_props() {
    let output = lines(
            "def Badge(ignored):\n    return <b>ok</b>\ndef Panel(ignored):\n    return <div><Badge /></div>\nprint(<Panel />)\n",
        );
    assert_eq!(output, vec!["<div><b>ok</b></div>".to_string()]);
}

#[test]
fn test_run_passes_one_prop_to_a_component() {
    let output =
        lines("def Badge(label):\n    return <b>{label}</b>\nprint(<Badge label=\"x\" />)\n");
    assert_eq!(output, vec!["<b>x</b>".to_string()]);
}

#[test]
fn test_run_passes_a_bare_prop_as_true() {
    let output = lines("def Badge(flag):\n    return <b>{flag}</b>\nprint(<Badge flag />)\n");
    assert_eq!(output, vec!["<b>1</b>".to_string()]);
}

#[test]
fn test_run_rejects_an_unknown_prop_on_a_component() {
    let source =
        "def Badge(label):\n    return <b>{label}</b>\nprint(<Badge label=\"x\" other=\"y\" />)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_binds_a_prop_by_name_to_its_parameter() {
    let output = lines(
            "def Pair(first, second):\n    return <b>{first}{second}</b>\nprint(<Pair second=\"2\" first=\"1\" />)\n",
        );
    assert_eq!(output, vec!["<b>12</b>".to_string()]);
}

#[test]
fn test_run_formats_an_fstring() {
    let output =
        lines("def greet(name):\n    return f\"hi {name}, {1 + 1}\"\nprint(greet(\"x\"))\n");
    assert_eq!(output, vec!["hi x, 2".to_string()]);
}

#[test]
fn test_run_keeps_top_level_assignments() {
    let output = lines("x = 3\nprint(x + 1)\n");
    assert_eq!(output, vec!["4".to_string()]);
}

#[test]
fn test_run_selects_a_conditional_expression() {
    let output = lines("def pick(n):\n    return 1 if n else 2\nprint(pick(0))\nprint(pick(1))\n");
    assert_eq!(output, vec!["2".to_string(), "1".to_string()]);
}

#[test]
fn test_run_calls_a_two_parameter_function() {
    let output = lines("def add(a, b):\n    return a + b\nprint(add(2, 3))\n");
    assert_eq!(output, vec!["5".to_string()]);
}

#[test]
fn test_run_binds_keyword_arguments() {
    let output = lines("def sub(a, b):\n    return a - b\nprint(sub(b=1, a=5))\n");
    assert_eq!(output, vec!["4".to_string()]);
}

#[test]
fn test_run_constructs_a_class_and_reads_an_attribute() {
    let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\n\nu = User(\"Ada\")\nprint(u.name)\n",
        );
    assert_eq!(output, vec!["Ada".to_string()]);
}

#[test]
fn test_run_reads_an_attribute_in_a_template() {
    let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\ndef Badge(user):\n    return <b>{user.name}</b>\nprint(Badge(User(\"Ada\")))\n",
        );
    assert_eq!(output, vec!["<b>Ada</b>".to_string()]);
}

#[test]
fn test_run_calls_a_method() {
    let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\n    def label(self):\n        return f\"hi {self.name}\"\n\nu = User(\"Ada\")\nprint(u.label())\n",
        );
    assert_eq!(output, vec!["hi Ada".to_string()]);
}

#[test]
fn test_run_displays_an_instance() {
    let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\nprint(User(\"Ada\"))\n",
        );
    assert_eq!(output, vec!["User(name=Ada)".to_string()]);
}

#[test]
fn test_run_constructs_a_class_without_init() {
    let output =
        lines("class Empty:\n    def value(self):\n        return 1\ne = Empty()\nprint(1)\n");
    assert_eq!(output, vec!["1".to_string()]);
}

#[test]
fn test_run_uses_an_instance_as_true() {
    let output = lines(
            "class User:\n    def __init__(self, name):\n        self.name = name\nu = User(\"Ada\")\nif u:\n    print(1)\n",
        );
    assert_eq!(output, vec!["1".to_string()]);
}

#[test]
fn test_run_rejects_an_unknown_attribute() {
    let source = "class User:\n    def __init__(self, name):\n        self.name = name\nprint(User(\"Ada\").missing)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_an_attribute_on_a_non_instance() {
    let source = "x = 1\nprint(x.name)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_setting_an_attribute_on_a_non_instance() {
    let source = "x = 1\nx.name = 2\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_a_constructor_with_the_wrong_arguments() {
    let source = "class User:\n    def __init__(self, name):\n        self.name = name\nUser()\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_arguments_for_a_class_without_init() {
    let source = "class Empty:\n    def value(self):\n        return 1\nEmpty(1)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_an_init_without_self() {
    let source = "class User:\n    def __init__():\n        return 1\nUser()\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_an_init_that_rebinds_self() {
    let source = "class User:\n    def __init__(self):\n        self = 1\nUser()\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_an_unknown_keyword() {
    let source = "def sub(a, b):\n    return a - b\nprint(sub(a=1, c=2))\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_a_duplicate_argument() {
    let source = "def sub(a, b):\n    return a - b\nprint(sub(1, a=2))\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_too_many_positional_arguments() {
    let source = "def sub(a, b):\n    return a - b\nprint(sub(1, 2, 3))\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_joins_print_arguments_with_sep() {
    assert_eq!(lines("print(1, 2, 3, sep=\"-\")\n"), vec!["1-2-3"]);
}

#[test]
fn test_run_rejects_an_unknown_print_keyword() {
    let source = "print(1, bogus=2)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_calls_a_function_with_no_arguments() {
    let output = lines("def answer():\n    return 42\nprint(answer())\n");
    assert_eq!(output, vec!["42".to_string()]);
}

#[test]
fn test_run_rejects_a_wrong_argument_count() {
    let source = "def add(a, b):\n    return a + b\nprint(add(2))\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_prints_an_empty_line_without_arguments() {
    assert_eq!(lines("print()\n"), vec![String::new()]);
}

#[test]
fn test_run_keeps_print_end_on_the_same_line() {
    assert_eq!(lines("print(\"a\", end=\"\")\nprint(\"b\")\n"), vec!["ab"]);
}

#[test]
fn test_run_rejects_a_component_that_returns_a_number() {
    let source = "def Badge(ignored):\n    return 1\nprint(<Badge />)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_an_undefined_component() {
    let source = "print(<Missing />)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_renders_nothing_when_a_component_returns_nothing() {
    let output = lines("def Badge(ignored):\n    x = 1\nprint(<Badge />)\n");
    assert_eq!(output, vec![String::new()]);
}

#[test]
fn test_run_renders_the_then_branch_of_a_template_condition() {
    let output = lines(
            "def Badge(active):\n    return <span>{ if active: <b>on</b> else: <i>off</i> }</span>\nprint(Badge(1))\nprint(Badge(0))\n",
        );
    assert_eq!(
        output,
        vec![
            "<span><b>on</b></span>".to_string(),
            "<span><i>off</i></span>".to_string()
        ]
    );
}

#[test]
fn test_run_repeats_a_loop_body() {
    let output = lines(
            "def Items(items):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\nprint(Items([1, 2]))\n",
        );
    assert_eq!(output, vec!["<ul><li>1</li><li>2</li></ul>".to_string()]);
}

#[test]
fn test_run_rejects_a_loop_over_a_non_list() {
    let source = "def Items(items):\n    return <ul>{ for item in items: <li>{item}</li> }</ul>\nprint(Items(1))\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_an_undefined_name_in_an_element() {
    let source = "print(<p>{missing}</p>)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_an_element_where_an_integer_is_expected() {
    let source = "print(1 + <p>x</p>)\n";
    let items = parser::parse(source).unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_truthy_follows_python() {
    assert!(!Value::Int(0).truthy());
    assert!(Value::Int(1).truthy());
    assert!(!Value::Str(String::new()).truthy());
    assert!(Value::Str("x".to_string()).truthy());
    assert!(!Value::List(Vec::new()).truthy());
    assert!(Value::List(vec![Value::Int(1)]).truthy());
    assert!(!Value::Element(Vec::new()).truthy());
    assert!(Value::Element(vec![Node::Text {
        value: "x".to_string(),
        position: crate::core::element::Position::new(1, 1),
    }])
    .truthy());
}

#[test]
fn test_bind_keeps_a_single_target() {
    let mut scope = HashMap::new();
    bind(&mut scope, "item", Value::Int(3)).unwrap();
    assert_eq!(scope.get("item"), Some(&Value::Int(3)));
}

#[test]
fn test_bind_unpacks_a_list() {
    let mut scope = HashMap::new();
    bind(
        &mut scope,
        "a, b",
        Value::List(vec![Value::Int(1), Value::Int(2)]),
    )
    .unwrap();
    assert_eq!(scope.get("a"), Some(&Value::Int(1)));
    assert_eq!(scope.get("b"), Some(&Value::Int(2)));
}

#[test]
fn test_bind_rejects_a_non_list() {
    let mut scope = HashMap::new();
    assert!(bind(&mut scope, "a, b", Value::Int(1)).is_err());
}

#[test]
fn test_bind_rejects_a_length_mismatch() {
    let mut scope = HashMap::new();
    assert!(bind(&mut scope, "a, b", Value::List(vec![Value::Int(1)])).is_err());
}

#[test]
fn test_run_executes_a_for_loop_over_a_list() {
    assert_eq!(
        lines("total = 0\nfor value in [1, 2, 3]:\n    total = total + value\nprint(total)\n"),
        vec!["6"]
    );
}

#[test]
fn test_run_executes_a_for_loop_over_range() {
    assert_eq!(
        lines("for i in range(3):\n    print(i)\n"),
        vec!["0", "1", "2"]
    );
}

#[test]
fn test_run_executes_a_while_loop() {
    assert_eq!(
        lines("n = 3\nwhile n:\n    print(n)\n    n = n - 1\n"),
        vec!["3", "2", "1"]
    );
}

#[test]
fn test_run_returns_from_inside_a_loop() {
    assert_eq!(
            lines("def find(values):\n    for value in values:\n        if value > 1:\n            return value\n    return 0\nprint(find([1, 2, 3]))\n"),
            vec!["2"]
        );
}

#[test]
fn test_run_rejects_a_for_loop_over_a_non_iterable() {
    let items = parser::parse("for x in 1:\n    print(x)\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_true_division_returns_a_float() {
    assert_eq!(lines("print(10 / 4)\n"), vec!["2.5"]);
    assert_eq!(lines("print(10 / 2)\n"), vec!["5.0"]);
}

#[test]
fn test_run_floor_division_rounds_down() {
    assert_eq!(lines("print(-7 // 2)\n"), vec!["-4"]);
    assert_eq!(lines("print(7 // 2)\n"), vec!["3"]);
}

#[test]
fn test_run_modulo_follows_the_divisor_sign() {
    assert_eq!(lines("print(-7 % 3)\n"), vec!["2"]);
    assert_eq!(lines("print(7 % -3)\n"), vec!["-2"]);
}

#[test]
fn test_run_power_keeps_ints_for_int_exponents() {
    assert_eq!(lines("print(2 ** 10)\n"), vec!["1024"]);
    assert_eq!(lines("print(2 ** -1)\n"), vec!["0.5"]);
}

#[test]
fn test_run_compares_values() {
    assert_eq!(
        lines("print(1 == 1)\nprint(1 != 1)\nprint(2 > 1)\nprint(1 >= 2)\nprint(\"a\" == \"a\")\n"),
        vec!["True", "False", "True", "False", "True"]
    );
}

#[test]
fn test_run_uses_a_bool_as_an_int() {
    assert_eq!(
        lines("print(True + 1)\nprint(int(True))\nprint(True == 1)\n"),
        vec!["2", "1", "True"]
    );
}

#[test]
fn test_run_concatenates_strings() {
    assert_eq!(lines("print(\"a\" + \"b\")\n"), vec!["ab"]);
}

#[test]
fn test_run_formats_floats_like_python() {
    assert_eq!(
        lines("print(1.0)\nprint(0.1 + 0.2)\nprint(1e16)\n"),
        vec!["1.0", "0.30000000000000004", "1e+16"]
    );
}

#[test]
fn test_run_mixes_ints_and_floats() {
    assert_eq!(
        lines("print(1 + 2.5)\nprint(3.0 * 2)\n"),
        vec!["3.5", "6.0"]
    );
}

#[test]
fn test_run_prints_none_for_a_function_without_return() {
    assert_eq!(lines("def f():\n    x = 1\nprint(f())\n"), vec!["None"]);
}

#[test]
fn test_run_len_works_on_strings_lists_and_ranges() {
    assert_eq!(
        lines("print(len(\"abc\"))\nprint(len([1, 2]))\nprint(len(range(5)))\n"),
        vec!["3", "2", "5"]
    );
}

#[test]
fn test_run_converts_between_types() {
    assert_eq!(
        lines(
            "print(str(12))\nprint(int(\"7\"))\nprint(float(2))\nprint(bool(0))\nprint(int(2.9))\n"
        ),
        vec!["12", "7", "2.0", "False", "2"]
    );
}

#[test]
fn run_abs_min_and_max() {
    assert_eq!(
        lines("print(abs(-3))\nprint(min(3, 1, 2))\nprint(max([4, 9, 2]))\n"),
        vec!["3", "1", "9"]
    );
}

#[test]
fn test_run_sums_a_range_with_a_start() {
    assert_eq!(
        lines("print(sum(range(4)))\nprint(sum([1, 2], 10))\nprint(sum([1.5, 2]))\n"),
        vec!["6", "13", "3.5"]
    );
}

#[test]
fn test_run_prints_a_range_like_python() {
    assert_eq!(
        lines("print(range(3))\nprint(range(1, 7, 2))\n"),
        vec!["range(0, 3)", "range(1, 7, 2)"]
    );
}

#[test]
fn test_run_breaks_and_continues_a_loop() {
    assert_eq!(
            lines("for v in [1, 2, 3, 4]:\n    if v == 2:\n        continue\n    if v == 4:\n        break\n    print(v)\n"),
            vec!["1", "3"]
        );
}

#[test]
fn test_run_runs_an_elif_chain() {
    assert_eq!(
            lines("def sign(n):\n    if n < 0:\n        return \"neg\"\n    elif n == 0:\n        return \"zero\"\n    else:\n        return \"pos\"\nfor n in [-2, 0, 3]:\n    print(sign(n))\n"),
            vec!["neg", "zero", "pos"]
        );
}

#[test]
fn test_run_augments_an_assignment() {
    assert_eq!(
        lines("x = 10\nx += 5\nx -= 3\nx *= 2\nx //= 5\nx **= 3\nx %= 7\nprint(x)\n"),
        vec!["1"]
    );
}

#[test]
fn test_run_rejects_an_augmented_assignment_of_an_undefined_name() {
    let items = parser::parse("x += 1\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_and_and_or_return_an_operand() {
    assert_eq!(
        lines("print(1 and 2)\nprint(0 and 2)\nprint(1 or 2)\nprint(0 or 2)\nprint([] or [1])\n"),
        vec!["2", "0", "1", "2", "[1]"]
    );
}

#[test]
fn test_run_not_returns_a_bool() {
    assert_eq!(lines("print(not 1)\nprint(not 0)\n"), vec!["False", "True"]);
}

#[test]
fn test_run_reads_a_subscript() {
    assert_eq!(
        lines("items = [10, 20, 30]\nprint(items[0])\nprint(items[-1])\nprint(\"abc\"[1])\n"),
        vec!["10", "30", "b"]
    );
}

#[test]
fn test_run_rejects_an_out_of_range_subscript() {
    let items = parser::parse("items = [1]\nprint(items[3])\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_a_subscript_of_a_non_sequence() {
    let items = parser::parse("print(1[0])\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_leaves_a_loop_with_break_in_while_true() {
    assert_eq!(
        lines("x = 0\nwhile True:\n    x += 1\n    if x > 2:\n        break\nprint(x)\n"),
        vec!["3"]
    );
}

#[test]
fn test_run_rejects_break_outside_a_loop() {
    let items = parser::parse("break\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_formats_with_str_format() {
    assert_eq!(
            lines("print(\"{} and {}\".format(1, \"a\"))\nprint(\"{0}-{1}-{0}\".format(\"x\", \"y\"))\nprint(\"{name}={value:.2f}\".format(name=\"pi\", value=3.14159))\nprint(\"{:>5}|\".format(42))\nprint(\"{:05d}\".format(42))\nprint(\"{{literal}}\".format())\nprint(\"{!r}\".format(\"hi\"))\n"),
            vec![
                "1 and a",
                "x-y-x",
                "pi=3.14",
                "   42|",
                "00042",
                "{literal}",
                "'hi'"
            ]
        );
}

#[test]
fn test_run_formats_with_field_access() {
    assert_eq!(
            lines("print(\"{0[1]}\".format([\"a\", \"b\"]))\nprint(\"{0[0]}\".format((\"x\", \"y\")))\nprint(\"{d[key]}\".format(d={\"key\": 42}))\nprint(\"{d[1]}\".format(d={1: \"one\"}) )\nclass Point:\n    def __init__(self, x):\n        self.x = x\nprint(\"{0.x}\".format(Point(7)))\nprint(f\"{Point(9).x}\")\n"),
            vec!["b", "x", "42", "one", "7", "9"]
        );
}

#[test]
fn test_run_resolves_nested_format_specs() {
    assert_eq!(
            lines("value = 3.14159\nwidth = 8\nprecision = 2\nprint(f\"{value:{width}.{precision}f}|\")\nprint(\"{:{}}\".format(5, 8))\nprint(\"{value:{width}}\".format(value=7, width=3))\n"),
            vec!["    3.14|", "       5", "  7"]
        );
}

#[test]
fn test_run_reads_numeric_attributes_in_format_fields() {
    assert_eq!(
            lines("print(\"{0.real}\".format(5))\nprint(\"{0.imag}\".format(2.5))\nprint(\"{0.numerator}/{0.denominator}\".format(3))\nprint(\"{0.real}\".format(True))\n"),
            vec!["5", "0.0", "3/1", "1"]
        );
}

#[test]
fn test_run_reads_numeric_attributes() {
    assert_eq!(
            lines("print((5).real)\nx = 2.5\nprint(x.real, x.imag)\nprint(True.numerator, True.denominator)\nprint((6).numerator + (6).denominator)\n"),
            vec!["5", "2.5 0.0", "1 1", "7"]
        );
}

#[test]
fn test_run_rejects_an_unknown_numeric_attribute() {
    let items = parser::parse("print((5).bogus)\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_a_missing_format_argument() {
    let items = parser::parse("print(\"{}\".format())\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_runs_a_loop_else_without_break() {
    assert_eq!(
        lines("for value in [1, 2]:\n    print(value)\nelse:\n    print(\"done\")\n"),
        vec!["1", "2", "done"]
    );
}

#[test]
fn test_run_skips_a_loop_else_after_break() {
    assert_eq!(
            lines("for value in [1, 2, 3]:\n    if value == 2:\n        break\n    print(value)\nelse:\n    print(\"done\")\n"),
            vec!["1"]
        );
}

#[test]
fn test_run_runs_a_while_else() {
    assert_eq!(
        lines("n = 0\nwhile n < 2:\n    n += 1\nelse:\n    print(\"end\", n)\n"),
        vec!["end 2"]
    );
    assert_eq!(
            lines("n = 0\nwhile n < 2:\n    n += 1\n    if n == 1:\n        break\nelse:\n    print(\"end\")\nprint(n)\n"),
            vec!["1"]
        );
}

#[test]
fn test_run_augments_a_subscript() {
    assert_eq!(
            lines("d = {\"k\": 1}\nd[\"k\"] += 1\nitems = [10, 20]\nitems[0] -= 2\nitems[-1] *= 3\nprint(d)\nprint(items)\n"),
            vec!["{'k': 2}", "[8, 60]"]
        );
}

#[test]
fn test_run_augments_an_attribute() {
    assert_eq!(
            lines("class Counter:\n    total = 5\n\ncounter = Counter()\ncounter.value = 1\ncounter.value += 4\ncounter.total += 10\nprint(counter.value, counter.total, Counter.total)\n"),
            vec!["5 15 5"]
        );
}

#[test]
fn test_run_rejects_augmenting_a_missing_key() {
    let items = parser::parse("d = {}\nd[\"k\"] += 1\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_reads_and_writes_dict_items() {
    assert_eq!(
        lines(
            "user = {\"name\": \"Ada\"}\nuser[\"age\"] = 36\nprint(user)\nprint(user[\"name\"])\n"
        ),
        vec!["{'name': 'Ada', 'age': 36}", "Ada"]
    );
}

#[test]
fn test_run_rejects_a_missing_dict_key() {
    let items = parser::parse("d = {}\nprint(d[\"k\"])\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_writes_a_list_item() {
    assert_eq!(
        lines("items = [1, 2, 3]\nitems[1] = 9\nitems[-1] = 7\nprint(items)\n"),
        vec!["[1, 9, 7]"]
    );
}

#[test]
fn test_run_rejects_an_out_of_range_item_assignment() {
    let items = parser::parse("items = [1]\nitems[2] = 0\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_swaps_with_tuple_unpacking() {
    assert_eq!(
        lines("a, b = 1, 2\na, b = b, a\nprint(a, b)\n"),
        vec!["2 1"]
    );
}

#[test]
fn test_run_assigns_a_chain() {
    assert_eq!(lines("x = y = 10\nprint(x, y)\n"), vec!["10 10"]);
}

#[test]
fn test_run_rejects_unpacking_a_length_mismatch() {
    let items = parser::parse("a, b = [1]\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_membership() {
    assert_eq!(
            lines("print(30 in [10, 20, 30])\nprint(5 not in [10])\nprint(\"Ad\" in \"Ada\")\nprint(2 in range(5))\nprint(\"k\" in {\"k\": 1})\n"),
            vec!["True", "True", "True", "True", "True"]
        );
}

#[test]
fn test_run_indexes_a_tuple() {
    assert_eq!(lines("p = (2, 3)\nprint(p[0], p[-1])\n"), vec!["2 3"]);
}

#[test]
fn test_run_slices_lists_strings_and_tuples() {
    assert_eq!(
            lines("items = [0, 1, 2, 3, 4]\nprint(items[1:3])\nprint(items[::-1])\nprint(items[4:1:-1])\nprint(\"abcdef\"[1:4])\nprint((1, 2, 3)[1:])\n"),
            vec!["[1, 2]", "[4, 3, 2, 1, 0]", "[4, 3, 2]", "bcd", "(2, 3)"]
        );
}

#[test]
fn test_run_slices_a_range() {
    assert_eq!(
        lines("print(range(10)[2:8:2])\nprint(range(10)[::-1])\n"),
        vec!["range(2, 8, 2)", "range(9, -1, -1)"]
    );
}

#[test]
fn test_run_rejects_a_zero_slice_step() {
    let items = parser::parse("print([1, 2][::0])\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_formats_with_percent() {
    assert_eq!(
            lines("print(\"hello %s\" % \"Ada\")\nprint(\"%d items\" % 3)\nprint(\"%5.2f\" % 3.14159)\nprint(\"%05d\" % 42)\nprint(\"%x %X %o\" % (255, 255, 8))\nprint(\"%r\" % \"text\")\nprint(\"%(name)s is %(age)d\" % {\"name\": \"Ada\", \"age\": 36})\nprint(\"100%% done\")\n"),
            vec![
                "hello Ada",
                "3 items",
                " 3.14",
                "00042",
                "ff FF 10",
                "'text'",
                "Ada is 36",
                "100%% done"
            ]
        );
}

#[test]
fn test_run_rejects_percent_with_missing_arguments() {
    let items = parser::parse("\"%s %s\" % \"one\"\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_calls_a_lambda() {
    assert_eq!(
            lines("double = lambda x: x * 2\nadd = lambda a, b=10: a + b\nprint(double(21))\nprint(add(1))\nprint(add(1, 2))\n"),
            vec!["42", "11", "3"]
        );
}

#[test]
fn test_run_passes_a_function_as_a_value() {
    assert_eq!(
        lines("def add(a, b):\n    return a + b\noperation = add\nprint(operation(2, 3))\n"),
        vec!["5"]
    );
}

#[test]
fn test_run_sorts_with_a_key() {
    assert_eq!(
            lines("words = [\"bbb\", \"a\", \"cc\"]\nprint(sorted(words, key=len))\nprint(sorted(words, key=len, reverse=True))\n"),
            vec!["['a', 'cc', 'bbb']", "['bbb', 'cc', 'a']"]
        );
}

#[test]
fn test_run_maps_and_filters() {
    assert_eq!(
            lines("print(list(map(lambda x: x * 2, [1, 2, 3])))\nprint(list(filter(lambda x: x > 1, [1, 2, 3])))\nprint(list(filter(None, [0, 1, 2])))\n"),
            vec!["[2, 4, 6]", "[2, 3]", "[1, 2]"]
        );
}

#[test]
fn test_run_rejects_calling_a_non_callable() {
    let items = parser::parse("x = 1\nx()\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}
