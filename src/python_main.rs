pub const CPYTHON_RUNNER: &str = r#"import ast
import importlib.machinery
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

def used_names(tree):
    names = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Name):
            names.add(node.id)
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            names.add(node.name)
        elif isinstance(node, (ast.Global, ast.Nonlocal)):
            names.update(node.names)
    return names

def fresh_name(tree, base):
    names = used_names(tree)
    name = base
    suffix = 1
    while name in names:
        name = f"{base}_{suffix}"
        suffix += 1
    return name

main_nodes = [node for node in tree.body if is_main_definition(node)]
if not main_nodes:
    runpy.run_path(filename, run_name="__main__")
else:
    main_node = main_nodes[0]
    called_name = fresh_name(tree, "_rune_main_called")
    original_name = fresh_name(tree, "_rune_original_main")
    main_node.name = original_name
    wrapper = ast.parse(
        f"def main():\n"
        f"    global {called_name}\n"
        f"    {called_name} = True\n"
        f"    return {original_name}()\n"
    ).body[0]
    main_index = next(index for index, node in enumerate(tree.body) if node is main_node)
    tree.body.insert(main_index + 1, wrapper)
    tree.body.append(ast.parse(f"if not {called_name}:\n    main()").body[0])
    directory = os.path.dirname(filename)
    if sys.path:
        sys.path[0] = directory
    else:
        sys.path.insert(0, directory)
    globals_dict = {
        "__doc__": None,
        "__name__": "__main__",
        "__file__": filename,
        "__cached__": None,
        "__package__": None,
        "__loader__": importlib.machinery.SourceFileLoader("__main__", filename),
        "__spec__": None,
    }
    globals_dict[called_name] = False
    exec(compile(ast.fix_missing_locations(tree), filename, "exec"), globals_dict)
"#;

fn defines_empty_main(line: &str) -> bool {
    let line = line.trim_end();
    if line.chars().next().is_some_and(char::is_whitespace) {
        return false;
    }
    let Some(rest) = line.strip_prefix("def main") else {
        return false;
    };
    let Some(after_open) = rest.trim_start().strip_prefix('(') else {
        return false;
    };
    let Some(after_close) = after_open.trim_start().strip_prefix(')') else {
        return false;
    };
    let after_close = after_close.trim_start();
    if after_close.starts_with(':') {
        return true;
    }
    let Some(return_type) = after_close.strip_prefix("->") else {
        return false;
    };
    return_type.trim_start().find(':').is_some()
}

pub fn defines_main(source: &str) -> bool {
    source.lines().any(defines_empty_main)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_defines_main_at_module_level() {
        assert!(defines_main("def main():\n    print(1)\n"));
        assert!(defines_main("def main(): print(1)\n"));
        assert!(defines_main("def main():  # comment\n    print(1)\n"));
        assert!(defines_main("def main( ):\n    print(1)\n"));
        assert!(defines_main("def main( ) -> int:\n    return 0\n"));
        assert!(defines_main("def main() -> int:\n    return 0\n"));
        assert!(defines_main("def main() -> int: return 0\n"));
    }

    #[test]
    fn test_defines_main_ignores_comments_indented_code_and_other_names() {
        assert!(!defines_main("# def main():\n"));
        assert!(!defines_main("if True:\n    def main():\n        pass\n"));
        assert!(!defines_main("def main(arg):\n    return arg\n"));
    }
}
