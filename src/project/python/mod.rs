pub const CPYTHON_RUNNER: &str = r#"import ast
import functools
import importlib.machinery
import os
import re
import runpy
import sys
import types

_rune_update_wrapper = functools.update_wrapper
_rune_wrapper_assignments = functools.WRAPPER_ASSIGNMENTS
_rune_wrapper_updates = functools.WRAPPER_UPDATES

def _rune_wraps(original):
    def apply_wrapper(wrapper):
        return _rune_update_wrapper(
            wrapper,
            original,
            assigned=_rune_wrapper_assignments,
            updated=_rune_wrapper_updates,
        )
    return apply_wrapper

path = sys.argv[1]
user_arguments = sys.argv[2:]
sys.argv = [path, *user_arguments]
filename = os.path.abspath(path)
with open(filename, "rb") as handle:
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
    while re.search(rb"\b" + re.escape(name.encode()) + rb"\b", source):
        name = f"{base}_{suffix}"
        suffix += 1
    return name

def _rune_make_main(original, called):
    if not callable(original):
        return original

    @_rune_wraps(original)
    def wrapped():
        called[0] = True
        return original()

    if hasattr(original, "__wrapped__"):
        wrapped.__wrapped__ = original.__wrapped__
    else:
        wrapped.__dict__.pop("__wrapped__", None)
    called[1] = wrapped
    return wrapped

main_nodes = [node for node in tree.body if is_main_definition(node)]
if not main_nodes:
    runpy.run_path(filename, run_name="__main__")
else:
    main_node = main_nodes[0]
    make_main_name = fresh_name(source, "_rune_make_main")
    make_main_saved_name = fresh_name(source, "_rune_make_main_saved")
    main_node.decorator_list.insert(0, ast.Name(id=make_main_name, ctx=ast.Load()))
    called = [False, None]
    restore_make_main = ast.Assign(
        targets=[ast.Name(id=make_main_name, ctx=ast.Store())],
        value=ast.Name(id=make_main_saved_name, ctx=ast.Load()),
    )
    main_index = next(index for index, node in enumerate(tree.body) if node is main_node)
    tree.body.insert(main_index, restore_make_main)
    directory = os.path.dirname(filename)
    if sys.path:
        sys.path[0] = directory
    else:
        sys.path.insert(0, directory)
    module_name = "__main__"
    modules = sys.modules
    runner_module = modules.get(module_name)
    script_module = types.ModuleType(module_name)
    script_globals = script_module.__dict__
    script_globals.update(
        {
            "__doc__": None,
            "__name__": module_name,
            "__file__": filename,
            "__cached__": None,
            "__package__": None,
            "__loader__": importlib.machinery.SourceFileLoader(module_name, filename),
            "__spec__": None,
        }
    )
    if runner_module is not None:
        builtins = runner_module.__dict__.get("__builtins__")
        if builtins is not None:
            script_globals["__builtins__"] = builtins
    script_globals[make_main_saved_name] = functools.partial(
        _rune_make_main,
        called=called,
    )
    modules[module_name] = script_module
    try:
        exec(compile(ast.fix_missing_locations(tree), filename, "exec"), script_globals)
        script_globals.pop(make_main_name, None)
        script_globals.pop(make_main_saved_name, None)
        if not called[0] and called[1] is not None and script_globals.get("main") is called[1]:
            script_globals["main"]()
    finally:
        if modules.get(module_name) is script_module:
            if runner_module is None:
                modules.pop(module_name, None)
            else:
                modules[module_name] = runner_module
"#;

const DEFINES_MAIN_SCRIPT: &str = r#"import ast
import sys

try:
    tree = ast.parse(sys.stdin.buffer.read())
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
    let Ok(runtime) = crate::helpers::runtime::resolve() else {
        return false;
    };
    let mut command = if runtime.origin == crate::helpers::runtime::Origin::Project {
        crate::helpers::cache::python::project_command(&runtime.path)
    } else {
        crate::helpers::cache::python::command(runtime.path)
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
