use super::*;

#[test]
fn test_run_inherits_methods_and_overrides_them() {
    assert_eq!(
            lines("class Animal:\n    def __init__(self, name):\n        self.name = name\n    def speak(self):\n        return f\"{self.name} makes a sound\"\n    def describe(self):\n        return f\"{self.name} says: {self.speak()}\"\n\nclass Dog(Animal):\n    def __init__(self, name, breed):\n        Animal.__init__(self, name)\n        self.breed = breed\n    def speak(self):\n        return f\"{self.name} barks\"\n\ndog = Dog(\"Rex\", \"lab\")\nprint(dog.name, dog.breed)\nprint(dog.speak())\nprint(dog.describe())\nprint(isinstance(dog, Dog))\n"),
            vec!["Rex lab", "Rex barks", "Rex says: Rex barks", "True"]
        );
}

#[test]
fn test_run_calls_super_for_init_and_methods() {
    assert_eq!(
            lines("class Animal:\n    def __init__(self, name):\n        self.name = name\n    def speak(self):\n        return f\"{self.name} speaks\"\n\nclass Dog(Animal):\n    def __init__(self, name, breed):\n        super().__init__(name)\n        self.breed = breed\n    def speak(self):\n        return super().speak() + \" loudly\"\n\ndog = Dog(\"Rex\", \"lab\")\nprint(dog.name, dog.breed)\nprint(dog.speak())\n"),
            vec!["Rex lab", "Rex speaks loudly"]
        );
}

#[test]
fn test_run_calls_super_in_a_grandchild() {
    assert_eq!(
            lines("class A:\n    def label(self):\n        return \"a\"\nclass B(A):\n    def label(self):\n        return super().label() + \"b\"\nclass C(B):\n    def label(self):\n        return super().label() + \"c\"\nprint(C().label())\n"),
            vec!["abc"]
        );
}

#[test]
fn test_run_rejects_super_outside_a_method() {
    let items = parser::parse("super()\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_resolves_a_method_of_a_grandparent() {
    assert_eq!(
            lines("class A:\n    def label(self):\n        return \"a\"\nclass B(A):\n    pass\nclass C(B):\n    pass\nprint(C().label())\n"),
            vec!["a"]
        );
}

#[test]
fn test_run_isinstance_checks_base_classes() {
    assert_eq!(
            lines("class A:\n    pass\nclass B(A):\n    pass\nb = B()\nprint(isinstance(b, B), isinstance(b, A), isinstance(b, (int, A)))\n"),
            vec!["True True True"]
        );
}

#[test]
fn test_run_writes_and_reads_a_file() {
    let directory = std::path::PathBuf::from("tmp").join(format!(
        "rune-interp-file-{}-{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("notes.txt");
    let path = file.to_string_lossy().into_owned();
    let source = format!(
            "with open({path:?}, \"w\") as handle:\n    handle.write(\"one\\ntwo\\n\")\nwith open({path:?}) as handle:\n    print(handle.read())\nwith open({path:?}) as handle:\n    for line in handle:\n        print(line.strip())\nwith open({path:?}, \"a\") as handle:\n    handle.write(\"three\\n\")\nprint(open({path:?}).readlines())\n"
        );
    let result = lines(&source);
    let _ = std::fs::remove_dir_all(&directory);
    assert_eq!(
        result,
        vec![
            "one",
            "two",
            "",
            "one",
            "two",
            "['one\\n', 'two\\n', 'three\\n']"
        ]
    );
}

#[test]
fn test_run_catches_a_missing_file() {
    let directory = std::path::PathBuf::from("tmp").join(format!(
        "rune-interp-missing-{}-{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("absent.txt");
    let path = file.to_string_lossy().into_owned();
    let result = lines(&format!(
        "try:\n    open({path:?})\nexcept FileNotFoundError as error:\n    print(\"missing\")\n"
    ));
    let _ = std::fs::remove_dir_all(&directory);
    assert_eq!(result, vec!["missing"]);
}

#[test]
fn test_run_imports_a_module() {
    let directory = std::path::PathBuf::from("tmp").join(format!(
        "rune_interp_module_m{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("helper.py"),
        "greeting = \"hi\"\n\ndef greet(name):\n    return f\"{greeting} {name}\"\n",
    )
    .unwrap();
    let package = format!("tmp.{}", directory.file_name().unwrap().to_string_lossy());
    let result = lines(&format!(
            "from {package}.helper import greet, greeting\nprint(greet(\"Ada\"))\nprint(greeting)\nimport {package}.helper as helper\nprint(helper.greet(\"Bob\"))\nprint(helper.greeting)\n"
        ));
    let _ = std::fs::remove_dir_all(&directory);
    assert_eq!(result, vec!["hi Ada", "hi", "hi Bob", "hi"]);
}

#[test]
fn test_run_rejects_a_missing_module() {
    let items = parser::parse("import surely_missing_module\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rebinds_with_nonlocal() {
    assert_eq!(
            lines("def counter():\n    count = 0\n    def bump(step=1):\n        nonlocal count\n        count += step\n        return count\n    return bump\nbump = counter()\nprint(bump())\nprint(bump(2))\nprint(bump())\n"),
            vec!["1", "3", "4"]
        );
}

#[test]
fn test_run_sees_a_nonlocal_rebind_in_the_enclosing_scope() {
    assert_eq!(
            lines("def outer():\n    count = 0\n    def bump():\n        nonlocal count\n        count += 1\n    bump()\n    bump()\n    return count\nprint(outer())\n"),
            vec!["2"]
        );
}

#[test]
fn test_run_shares_a_nonlocal_between_two_closures() {
    assert_eq!(
            lines("def make():\n    x = 0\n    def a():\n        nonlocal x\n        x += 1\n        return x\n    def b():\n        nonlocal x\n        x += 1\n        return x\n    return a, b\na, b = make()\nprint(a(), b(), a())\n"),
            vec!["1 2 3"]
        );
}

#[test]
fn test_run_writes_a_global() {
    assert_eq!(
            lines("x = 0\ndef increment():\n    global x\n    x = x + 1\nincrement()\nincrement()\nprint(x)\n"),
            vec!["2"]
        );
}

#[test]
fn test_run_negates_a_negative_zero_float() {
    assert_eq!(
        lines("print(-0.0)\nprint(-0.0 ** 2)\nprint(round(-0.0, 2))\n"),
        vec!["-0.0", "-0.0", "-0.0"]
    );
}

#[test]
fn test_run_rounds_floats_on_exact_binary_values() {
    assert_eq!(
            lines("print(round(2.675, 2))\nprint(round(2.685, 2))\nprint(round(-2.675, 2))\nprint(round(1.005, 2))\nprint(round(-0.1, 0))\n"),
            vec!["2.67", "2.69", "-2.67", "1.0", "-0.0"]
        );
}

#[test]
fn test_run_compares_large_ints_with_floats_exactly() {
    assert_eq!(
            lines("print(9007199254740993 == 9007199254740992.0)\nprint(2 ** 53 + 1 == 2.0 ** 53)\nprint(2 ** 53 + 1 > 2.0 ** 53)\nprint(9007199254740993 < 9007199254740992.0)\nprint(1 == 1.0)\nprint(1 < 1.5)\nprint(2.5 == 2)\nprint(float('inf') > 10 ** 18)\nprint(float('nan') == 1)\nprint(0 == -0.0)\nprint(0 == 0.0)\nprint(0 < -0.0)\nprint(-1 < 0.0)\nprint(-9007199254740993 == -9007199254740992.0)\nprint(-9007199254740993 < -9007199254740992.0)\nprint(True == 1.0)\nprint(False == 0.0)\nprint(1.0 == True)\nprint(True < 1.5)\nprint(True == 2.0)\nprint(False < 0.5)\n"),
            vec!["False", "False", "True", "False", "True", "True", "False", "True", "False", "True", "True", "False", "True", "False", "True", "True", "True", "True", "True", "False", "True"]
        );
}

#[test]
fn test_run_reports_integer_overflow() {
    for source in [
        "print(9223372036854775807 + 1)\n",
        "print(-9223372036854775807 - 2)\n",
        "print(9223372036854775807 * 2)\n",
        "print(2 ** 64)\n",
        "print(abs(-9223372036854775807 - 1))\n",
        "print(int(1e30))\n",
    ] {
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        let error = interpreter.run(&items).unwrap_err();
        assert!(error.starts_with("OverflowError"), "{source}: {error}");
    }
}

#[test]
fn test_run_keeps_in_range_integer_arithmetic() {
    assert_eq!(
            lines("print(2 ** 62)\nprint(-2 ** 3)\nprint(0 ** 100)\nprint((-1) ** 3)\nprint(7 // -2)\nprint(-9223372036854775807 % -1)\n"),
            vec![
                "4611686018427387904",
                "-8",
                "0",
                "-1",
                "-4",
                "0"
            ]
        );
}

#[test]
fn test_run_compares_ranges_as_sequences() {
    assert_eq!(
            lines("print(range(3) == range(3))\nprint(range(0, 3, 2) == range(0, 4, 2))\nprint(range(0) == range(2, 1, 3))\nprint(range(3) == range(4))\nprint(range(0, 2, 2) == range(0, 1, 1))\nprint(range(3) != range(3))\n"),
            vec!["True", "True", "True", "False", "True", "False"]
        );
}

#[test]
fn test_run_rounds_integers_to_tens() {
    assert_eq!(
            lines("print(round(1234, -2))\nprint(round(1250, -2))\nprint(round(1350, -2))\nprint(round(1234, 2))\n"),
            vec!["1200", "1200", "1400", "1234"]
        );
}

#[test]
fn test_run_formats_a_debug_fstring_field() {
    assert_eq!(
            lines("x = 5\nprint(f\"{x=}\")\nprint(f\"{x = }\")\nprint(f\"{x=:03d}\")\nprint(f\"{x=!s}\")\nname = \"Ada\"\nprint(f\"{name=}\")\nprint(f\"{x + 1=}\")\n"),
            vec!["x=5", "x = 5", "x=005", "x=5", "name='Ada'", "x + 1=6"]
        );
}

#[test]
fn test_run_binds_with_a_walrus() {
    assert_eq!(
            lines("if (n := 10) > 5:\n    print(n)\nvalues = [1, 2, 3]\nprint((total := sum(values)))\nprint(total)\n"),
            vec!["10", "6", "6"]
        );
}

#[test]
fn test_run_reads_a_nested_function_closure() {
    assert_eq!(
            lines("def make_adder(n):\n    def add(x):\n        return x + n\n    return add\nadd5 = make_adder(5)\nprint(add5(3))\n"),
            vec!["8"]
        );
}

#[test]
fn test_run_recurses_in_a_nested_function() {
    assert_eq!(
            lines("def outer():\n    def fact(n):\n        if n <= 1:\n            return 1\n        return n * fact(n - 1)\n    return fact(5)\nprint(outer())\n"),
            vec!["120"]
        );
}

#[test]
fn test_run_reads_class_attributes() {
    assert_eq!(
            lines("class Counter:\n    count = 0\n    label = \"counter\"\n\nprint(Counter.count, Counter.label)\nvalue = Counter()\nprint(value.count, value.label)\nvalue.count = 5\nprint(value.count, Counter.count)\nCounter.count = 7\nprint(Counter.count)\n"),
            vec!["0 counter", "0 counter", "5 0", "7"]
        );
}

#[test]
fn test_run_inherits_class_attributes() {
    assert_eq!(
        lines("class A:\n    kind = \"a\"\nclass B(A):\n    pass\nprint(B.kind, B().kind)\n"),
        vec!["a a"]
    );
}

#[test]
fn test_run_feeds_a_generator_expression_to_builtins() {
    assert_eq!(
            lines("items = [1, 2, 3]\nprint(sum(x * 2 for x in items))\nprint(any(x > 2 for x in items))\nprint(list(x for x in items if x % 2))\nprint(sorted(x % 3 for x in items))\n"),
            vec!["12", "True", "[1, 3]", "[0, 1, 2]"]
        );
}

#[test]
fn test_run_reads_a_nested_generator_expression() {
    assert_eq!(
        lines("pairs = [(1, 2), (3, 4)]\nprint(sum(a * b for a, b in pairs))\n"),
        vec!["14"]
    );
}

#[test]
fn test_run_reports_math_domain_errors() {
    assert_eq!(
            lines("import math\nfor value in [-1, 0]:\n    try:\n        print(math.sqrt(value))\n    except ValueError as error:\n        print(\"domain:\", error)\ntry:\n    math.log(0)\nexcept ValueError as error:\n    print(\"log:\", error)\ntry:\n    math.acos(2)\nexcept ValueError as error:\n    print(\"acos:\", error)\ntry:\n    math.floor(float(\"inf\"))\nexcept OverflowError:\n    print(\"overflow\")\n"),
            vec![
                "domain: expected a nonnegative input, got -1.0",
                "0.0",
                "log: expected a positive input",
                "acos: expected a number in range from -1 up to 1, got 2.0",
                "overflow"
            ]
        );
}

#[test]
fn test_run_pow_with_a_modulus() {
    assert_eq!(
        lines("print(pow(2, 10, 1000))\nprint(pow(2, -1, 5))\nprint(pow(3, 200, 7))\n"),
        vec!["24", "3", "2"]
    );
}

#[test]
fn test_run_imports_the_native_math_module() {
    assert_eq!(
            lines("import math\nprint(math.sqrt(16))\nprint(math.floor(2.7), math.ceil(2.1))\nprint(math.pi)\nprint(math.e)\nprint(round(math.pow(2, 10)))\nprint(round(math.log(math.e)))\nprint(round(math.exp(1), 4))\nprint(round(math.sin(0), 4), round(math.cos(0), 4))\nprint(math.factorial(5), math.gcd(12, 18))\n"),
            vec![
                "4.0",
                "2 3",
                "3.141592653589793",
                "2.718281828459045",
                "1024",
                "1",
                "2.7183",
                "0.0 1.0",
                "120 6"
            ]
        );
}

#[test]
fn test_run_imports_math_functions_directly() {
    assert_eq!(
        lines("from math import sqrt, floor\nprint(sqrt(9), floor(2.9))\n"),
        vec!["3.0 2"]
    );
}

#[test]
fn test_run_reads_relative_imports() {
    let directory = std::path::PathBuf::from("tmp").join(format!(
        "rune_rel_m{}_{}",
        std::process::id(),
        line!()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("__init__.py"),
        "from .helper import doubled\nfrom . import helper\nname = \"pkg\"\n",
    )
    .unwrap();
    std::fs::write(
        directory.join("helper.py"),
        "value = 21\n\ndef doubled():\n    return value * 2\n",
    )
    .unwrap();
    let package = format!("tmp.{}", directory.file_name().unwrap().to_string_lossy());
    let result = lines(&format!(
            "from {package} import doubled, name, helper\nprint(doubled())\nprint(name)\nprint(helper.value)\n"
        ));
    let _ = std::fs::remove_dir_all(&directory);
    assert_eq!(result, vec!["42", "pkg", "21"]);
}

#[test]
fn test_run_rejects_a_relative_import_outside_a_package() {
    let items = parser::parse("from .helper import value\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_imports_a_stdlib_module() {
    let items = parser::parse(
        "import keyword\nprint(keyword.iskeyword(\"if\"), keyword.iskeyword(\"hello\"))\n",
    )
    .unwrap();
    let mut interpreter = Interpreter::default();
    match interpreter.run(&items) {
        Ok(output) => assert_eq!(output, vec!["True False"]),
        // A platform without a lib/python3.x standard library layout.
        Err(error) if error.starts_with("ModuleNotFoundError") => {}
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn test_run_orders_an_int_set_like_cpython() {
    // These expected strings come from CPython 3.14.
    assert_eq!(
            lines("print({3, 1, 2})\nprint({10, 1, 2})\nprint({8, 0})\nprint({16, 0, 8})\nprint({100, 3, 7})\nprint({-3, 5})\nprint({5, -3})\nprint({-1, 2})\n"),
            vec![
                "{1, 2, 3}",
                "{1, 10, 2}",
                "{8, 0}",
                "{16, 0, 8}",
                "{3, 100, 7}",
                "{5, -3}",
                "{-3, 5}",
                "{2, -1}"
            ]
        );
}

#[test]
fn test_run_reads_a_set_literal() {
    assert_eq!(
        lines("print({1, 2, 2})\nprint({'a'})\nprint(set())\nprint({})\n"),
        vec!["{1, 2}", "{'a'}", "set()", "{}"]
    );
}

#[test]
fn test_run_builds_a_set_from_an_iterable() {
    assert_eq!(
            lines("print(set([1, 2, 2, 3]))\nprint(set(range(3)))\nprint(set(\"aba\"))\nprint(len(set([1, 1])))\n"),
            vec!["{1, 2, 3}", "{0, 1, 2}", "{'a', 'b'}", "1"]
        );
}

#[test]
fn test_run_mutates_a_set_through_its_methods() {
    assert_eq!(
            lines("items = {1}\nitems.add(2)\nitems.add(1)\nprint(items)\nitems.discard(1)\nprint(items)\nitems.update([5, 6])\nprint(items)\n"),
            vec!["{1, 2}", "{2}", "{2, 5, 6}"]
        );
}

#[test]
fn test_run_unions_and_intersects_sets() {
    assert_eq!(
            lines("a = {1, 2}\nb = {2, 3}\nprint(a.union(b))\nprint(a.intersection(b))\nprint(a.difference(b))\n"),
            vec!["{1, 2, 3}", "{2}", "{1}"]
        );
}

#[test]
fn test_run_tests_membership_in_a_set() {
    assert_eq!(
        lines("items = {1, 2}\nprint(1 in items, 3 in items, 3 not in items)\n"),
        vec!["True False True"]
    );
}

#[test]
fn test_run_iterates_a_set() {
    assert_eq!(
        lines("total = 0\nfor item in {1, 2, 3}:\n    total += item\nprint(total)\n"),
        vec!["6"]
    );
}

#[test]
fn test_run_compares_sets_ignoring_order() {
    assert_eq!(
        lines("print({1, 2} == {2, 1})\nprint({1} == {1, 2})\n"),
        vec!["True", "False"]
    );
}

#[test]
fn test_run_reads_a_set_comprehension() {
    assert_eq!(
        lines("print({x % 3 for x in range(7)})\n"),
        vec!["{0, 1, 2}"]
    );
}

#[test]
fn test_run_rejects_an_unknown_set_method() {
    let items = parser::parse("{1}.bogus()\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_deletes_a_name() {
    assert_eq!(
        lines("x = 1\ndel x\ntry:\n    print(x)\nexcept NameError:\n    print(\"gone\")\n"),
        vec!["gone"]
    );
}

#[test]
fn test_run_rejects_deleting_an_undefined_name() {
    let items = parser::parse("del missing\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_passes_a_true_assertion() {
    assert_eq!(
        lines("assert 1 < 2\nassert [1], \"never\"\nprint(\"ok\")\n"),
        vec!["ok"]
    );
}

#[test]
fn test_run_rejects_a_false_assertion() {
    let items = parser::parse("assert 1 > 2\n").unwrap();
    let mut interpreter = Interpreter::default();
    let error = interpreter.run(&items).unwrap_err();
    assert!(error.starts_with("AssertionError"), "{error}");
}

#[test]
fn test_run_assertion_message_is_caught() {
    assert_eq!(
            lines("try:\n    assert 0, \"nope\"\nexcept AssertionError as error:\n    print(\"caught:\", error)\n"),
            vec!["caught: nope"]
        );
}

#[test]
fn test_run_catches_a_zero_division() {
    assert_eq!(
            lines("try:\n    print(1 // 0)\nexcept ZeroDivisionError as error:\n    print(\"caught:\", error)\n"),
            vec!["caught: division by zero"]
        );
}

#[test]
fn test_run_catches_an_index_error() {
    assert_eq!(
        lines("try:\n    print([1][5])\nexcept IndexError:\n    print(\"index\")\n"),
        vec!["index"]
    );
}

#[test]
fn test_run_raises_and_catches_a_value_error() {
    assert_eq!(
            lines("try:\n    raise ValueError(\"bad value\")\nexcept (TypeError, ValueError) as error:\n    print(\"raised:\", error)\n"),
            vec!["raised: bad value"]
        );
}

#[test]
fn test_run_catches_a_key_error_with_quoted_str() {
    assert_eq!(
            lines("try:\n    print({\"a\": 1}[\"missing\"])\nexcept KeyError as error:\n    print(\"key:\", error)\n"),
            vec!["key: 'missing'"]
        );
}

#[test]
fn test_run_keeps_an_unmatched_exception() {
    let items =
        parser::parse("try:\n    raise ValueError(\"v\")\nexcept KeyError:\n    print(1)\n")
            .unwrap();
    let mut interpreter = Interpreter::default();
    let error = interpreter.run(&items).unwrap_err();
    assert!(error.starts_with("ValueError"), "{error}");
}

#[test]
fn test_run_runs_else_and_finally() {
    assert_eq!(
            lines("try:\n    print(\"body\")\nexcept ValueError:\n    print(\"except\")\nelse:\n    print(\"else\")\nfinally:\n    print(\"finally\")\n"),
            vec!["body", "else", "finally"]
        );
}

#[test]
fn test_run_keeps_finally_output_when_an_exception_escapes() {
    let items =
        parser::parse("try:\n    raise ValueError(\"v\")\nfinally:\n    print(\"cleanup\")\n")
            .unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_catches_any_exception_with_a_bare_except() {
    assert_eq!(
        lines("try:\n    raise RuntimeError(\"boom\")\nexcept:\n    print(\"any\")\n"),
        vec!["any"]
    );
}

#[test]
fn test_run_formats_fstring_specs() {
    assert_eq!(
            lines("value = 3.14159\nprint(f\"{value:.2f}\")\nprint(f\"{value:10.3f}\")\nprint(f\"{value:<10.3f}|\")\nprint(f\"{42:05d}\")\nprint(f\"{-42:05d}\")\nprint(f\"{42:+d}\")\nprint(f\"{1234567:,}\")\nprint(f\"{255:x} {255:#x} {5:o} {5:b}\")\n"),
            vec![
                "3.14",
                "     3.142",
                "3.142     |",
                "00042",
                "-0042",
                "+42",
                "1,234,567",
                "ff 0xff 5 101"
            ]
        );
}

#[test]
fn test_run_formats_fstring_conversions() {
    assert_eq!(
        lines("print(f\"{[1, 'a']!r}\")\nprint(f\"{1 < 2}\")\nprint(f\"{True:d}\")\n"),
        vec!["[1, 'a']", "True", "1"]
    );
}

#[test]
fn test_run_formats_text_and_percent() {
    assert_eq!(
        lines("print(f\"{'hi':>5}|\")\nprint(f\"{'hello':.3}\")\nprint(f\"{0.5:%}\")\n"),
        vec!["   hi|", "hel", "50.000000%"]
    );
}

#[test]
fn test_run_rejects_an_unknown_format_code() {
    let items = parser::parse("print(f\"{1:q}\")\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_reads_a_list_comprehension() {
    assert_eq!(
            lines("squares = [x * x for x in range(5)]\nprint(squares)\nprint([x for x in range(10) if x % 2 == 0])\n"),
            vec!["[0, 1, 4, 9, 16]", "[0, 2, 4, 6, 8]"]
        );
}

#[test]
fn test_run_reads_a_dict_comprehension() {
    assert_eq!(
            lines("print({x: x * 2 for x in range(3)})\nprint({k: len(k) for k in [\"a\", \"bb\"] if len(k) > 1})\n"),
            vec!["{0: 0, 1: 2, 2: 4}", "{'bb': 2}"]
        );
}

#[test]
fn test_run_nests_comprehension_clauses() {
    assert_eq!(
            lines("nested = [[1, 2], [3, 4]]\nprint([item for row in nested for item in row])\nprint([(a, b) for a in [1, 2] for b in [3, 4] if a < b])\nprint({a: b for a in [1, 2] for b in [\"x\", \"y\"]})\n"),
            vec![
                "[1, 2, 3, 4]",
                "[(1, 3), (1, 4), (2, 3), (2, 4)]",
                "{1: 'y', 2: 'y'}"
            ]
        );
}

#[test]
fn test_run_unpacks_a_comprehension_target() {
    assert_eq!(
        lines("pairs = [(1, 2), (3, 4)]\nprint([a + b for a, b in pairs])\n"),
        vec!["[3, 7]"]
    );
}

#[test]
fn test_run_uses_parameter_defaults() {
    assert_eq!(
            lines("def greet(name, greeting=\"Hello\", punctuation=\"!\"):\n    return f\"{greeting}, {name}{punctuation}\"\nprint(greet(\"Ada\"))\nprint(greet(\"Ada\", \"Hi\"))\nprint(greet(\"Ada\", punctuation=\"?\"))\n"),
            vec!["Hello, Ada!", "Hi, Ada!", "Hello, Ada?"]
        );
}

#[test]
fn test_run_collects_varargs() {
    assert_eq!(
            lines("def total(*values):\n    result = 0\n    for value in values:\n        result += value\n    return result\nprint(total())\nprint(total(1, 2, 3))\n"),
            vec!["0", "6"]
        );
}

#[test]
fn test_run_collects_kwargs() {
    assert_eq!(
        lines("def show(**options):\n    return options\nprint(show(a=1, b=2))\nprint(show())\n"),
        vec!["{'a': 1, 'b': 2}", "{}"]
    );
}

#[test]
fn test_run_binds_positional_varargs_and_keywords_together() {
    assert_eq!(
            lines("def mixed(first, *rest, keyword=\"k\", **others):\n    return (first, rest, keyword, others)\nprint(mixed(1, 2, 3, keyword=\"x\", extra=4))\n"),
            vec!["(1, (2, 3), 'x', {'extra': 4})"]
        );
}

#[test]
fn test_run_rejects_a_missing_required_argument() {
    let items = parser::parse("def f(a, b):\n    return a\nf(1)\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_an_extra_positional_argument() {
    let items = parser::parse("def f(a):\n    return a\nf(1, 2)\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_rejects_a_keyword_for_a_bound_parameter() {
    let items = parser::parse("def f(a):\n    return a\nf(1, a=2)\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_string_methods() {
    assert_eq!(
            lines("text = \"  Hi there  \"\nprint(text.strip())\nprint(text.upper())\nprint(\"a,b\".split(\",\"))\nprint(\"-\".join([\"a\", \"b\"]))\nprint(\"hello\".replace(\"l\", \"L\"))\nprint(\"hello\".find(\"zz\"))\nprint(\"hello\".startswith(\"he\"))\n"),
            vec![
                "Hi there",
                "  HI THERE  ",
                "['a', 'b']",
                "a-b",
                "heLLo",
                "-1",
                "True"
            ]
        );
}

#[test]
fn test_run_rejects_an_unknown_string_method() {
    let items = parser::parse("\"a\".bogus()\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_mutates_a_list_through_its_methods() {
    assert_eq!(
            lines("items = [3, 1, 2]\nitems.append(4)\nitems.sort()\nprint(items)\nprint(items.pop())\nitems.reverse()\nprint(items)\nitems[0] = 9\nprint(items)\n"),
            vec!["[1, 2, 3, 4]", "4", "[3, 2, 1]", "[9, 2, 1]"]
        );
}

#[test]
fn test_run_rejects_sorting_mixed_types() {
    let items = parser::parse("items = [1, \"a\"]\nitems.sort()\n").unwrap();
    let mut interpreter = Interpreter::default();
    assert!(interpreter.run(&items).is_err());
}

#[test]
fn test_run_dict_views_display_like_python() {
    assert_eq!(
            lines("user = {\"name\": \"Ada\", \"age\": 36}\nprint(user.keys())\nprint(user.values())\nprint(user.items())\nprint(list(user.keys()))\n"),
            vec![
                "dict_keys(['name', 'age'])",
                "dict_values(['Ada', 36])",
                "dict_items([('name', 'Ada'), ('age', 36)])",
                "['name', 'age']"
            ]
        );
}

#[test]
fn test_run_updates_and_pops_a_dict() {
    assert_eq!(
            lines("user = {\"a\": 1}\nuser.update({\"b\": 2})\nprint(user)\nprint(user.pop(\"a\"))\nprint(user.get(\"zz\", 0))\nprint(user.setdefault(\"b\", 9))\nprint(user.setdefault(\"c\", 3))\nprint(user)\n"),
            vec![
                "{'a': 1, 'b': 2}",
                "1",
                "0",
                "2",
                "3",
                "{'b': 2, 'c': 3}"
            ]
        );
}

#[test]
fn test_run_more_builtins() {
    assert_eq!(
            lines("print(enumerate([\"a\"]))\nprint(list(zip([1], [\"a\"])))\nprint(sorted([3, 1, 2]))\nprint(reversed([1, 2]))\nprint(any([0, 1]), all([1, 1]))\nprint(repr(\"hi\"))\nprint(round(2.5), round(3.5), round(2.567, 2))\nprint(chr(65), ord(\"A\"))\nprint(hex(255), bin(5), oct(8))\nprint(pow(2, 10))\nprint(divmod(7, 2))\nprint(type(1))\nprint(isinstance(True, int), isinstance(1.0, int))\n"),
            vec![
                "[(0, 'a')]",
                "[(1, 'a')]",
                "[1, 2, 3]",
                "[2, 1]",
                "True True",
                "'hi'",
                "2 4 2.57",
                "A 65",
                "0xff 0b101 0o10",
                "1024",
                "(3, 1)",
                "<class 'int'>",
                "True False"
            ]
        );
}

#[test]
fn test_run_reprs_container_items() {
    assert_eq!(
        lines("print([1, \"a\", 2.5, True, None, (1, 2), {\"k\": \"v\"}])\n"),
        vec!["[1, 'a', 2.5, True, None, (1, 2), {'k': 'v'}]"]
    );
}
