pub const CPYTHON_RUNNER: &str = r#"import ast
import functools
import importlib.machinery
import os
import re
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

def fresh_name(source, base):
    name = base
    suffix = 1
    while re.search(rf"\b{re.escape(name)}\b", source):
        name = f"{base}_{suffix}"
        suffix += 1
    return name

main_nodes = [node for node in tree.body if is_main_definition(node)]
if not main_nodes:
    runpy.run_path(filename, run_name="__main__")
else:
    main_node = main_nodes[0]
    called_name = fresh_name(source, "_rune_main_called")
    original_name = fresh_name(source, "_rune_original_main")
    functools_name = fresh_name(source, "_rune_functools")
    main_node.name = original_name
    wrapper = ast.parse(
        f"@{functools_name}.wraps({original_name})\n"
        f"def main():\n"
        f"    global {called_name}\n"
        f"    {called_name} = True\n"
        f"    return {original_name}()\n"
    ).body[0]
    main_index = next(index for index, node in enumerate(tree.body) if node is main_node)
    tree.body.insert(main_index + 1, wrapper)
    if main_node.decorator_list:
        restore_name = []
    else:
        restore_name = ast.parse(
            "main.__name__ = 'main'\n"
            "main.__qualname__ = 'main'\n"
            "main.__dict__.pop('__wrapped__', None)"
        ).body
    for index, node in enumerate(restore_name):
        tree.body.insert(main_index + 2 + index, node)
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
    globals_dict[functools_name] = functools
    exec(compile(ast.fix_missing_locations(tree), filename, "exec"), globals_dict)
"#;

const DEFINES_MAIN_SCRIPT: &str = r#"import ast
import sys

try:
    tree = ast.parse(sys.stdin.buffer.read().decode("utf-8"))
except (SyntaxError, ValueError):
    raise SystemExit(1)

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

raise SystemExit(0 if any(is_main_definition(node) for node in tree.body) else 1)
"#;

pub fn defines_main(source: &str) -> bool {
    if !source.contains("def") {
        return false;
    }
    let Ok(runtime) = crate::runtime::resolve() else {
        return false;
    };
    let mut command = if runtime.origin == crate::runtime::Origin::Project {
        crate::python_cache::project_command(&runtime.path)
    } else {
        crate::python_cache::command(runtime.path)
    };
    let Ok(mut child) = command
        .arg("-c")
        .arg(DEFINES_MAIN_SCRIPT)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let Some(mut stdin) = child.stdin.take() else {
        return false;
    };
    let _ = std::io::Write::write_all(&mut stdin, source.as_bytes());
    drop(stdin);
    child.wait().is_ok_and(|status| status.success())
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
    fn test_defines_main_with_comment_inside_parentheses() {
        assert!(defines_main("def main(  # comment\n):\n    print(1)\n"));
    }

    #[test]
    fn test_defines_main_with_multiline_return_annotation() {
        assert!(defines_main(
            "def main() -> (\n    None\n):\n    print(1)\n"
        ));
    }

    #[test]
    fn test_defines_main_ignores_comments_indented_code_and_other_names() {
        assert!(!defines_main("# def main():\n"));
        assert!(!defines_main("if True:\n    def main():\n        pass\n"));
        assert!(!defines_main("def main(arg):\n    return arg\n"));
    }
}
