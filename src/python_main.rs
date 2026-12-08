pub const CPYTHON_RUNNER: &str = r#"import ast
import os
import runpy
import sys

path = sys.argv[1]
user_arguments = sys.argv[2:]
sys.argv = [path, *user_arguments]
filename = os.path.abspath(path)
with open(filename, encoding="utf-8") as handle:
    source = handle.read()
tree = ast.parse(source, filename)

def no_arguments(node):
    return (
        not node.args.posonlyargs
        and not node.args.args
        and node.args.vararg is None
        and not node.args.kwonlyargs
        and node.args.kwarg is None
    )

def is_main_definition(node):
    return isinstance(node, ast.FunctionDef) and node.name == "main" and no_arguments(node)

main_nodes = [node for node in tree.body if is_main_definition(node)]
if not main_nodes:
    runpy.run_path(filename, run_name="__main__")
else:
    main_node = main_nodes[0]
    remaining = [node for node in tree.body if node is not main_node]
    scanned = [node for node in remaining if not isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))]
    called = any(
        isinstance(call, ast.Call)
        and isinstance(call.func, ast.Name)
        and call.func.id == "main"
        for node in scanned
        for call in ast.walk(node)
    )
    if not called:
        tree.body.append(ast.Expr(ast.Call(ast.Name("main", ast.Load()), [], [])))
    directory = os.path.dirname(filename)
    if sys.path:
        sys.path[0] = directory
    else:
        sys.path.insert(0, directory)
    globals_dict = {
        "__name__": "__main__",
        "__file__": filename,
        "__cached__": None,
        "__package__": None,
        "__loader__": None,
        "__spec__": None,
    }
    exec(compile(ast.fix_missing_locations(tree), filename, "exec"), globals_dict)
"#;

pub fn defines_main(source: &str) -> bool {
    source.lines().any(|line| {
        let line = line.trim_end();
        !line.chars().next().is_some_and(char::is_whitespace) && line.starts_with("def main():")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_defines_main_at_module_level() {
        assert!(defines_main("def main():\n    print(1)\n"));
        assert!(defines_main("def main(): print(1)\n"));
        assert!(defines_main("def main():  # comment\n    print(1)\n"));
    }

    #[test]
    fn test_defines_main_ignores_comments_indented_code_and_other_names() {
        assert!(!defines_main("# def main():\n"));
        assert!(!defines_main("if True:\n    def main():\n        pass\n"));
        assert!(!defines_main("def main(arg):\n    return arg\n"));
    }
}
