pub const CPYTHON_RUNNER: &str = r#"import ast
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
    suffix_is_colon(after_close)
}

fn suffix_is_colon(value: &str) -> bool {
    let value = value.trim_start();
    if value.starts_with(':') {
        return true;
    }
    let Some(return_type) = value.strip_prefix("->") else {
        return false;
    };
    return_type.trim_start().find(':').is_some()
}

fn def_main_opens_empty_parens(line: &str) -> bool {
    if line.chars().next().is_some_and(char::is_whitespace) {
        return false;
    }
    let Some(rest) = line.strip_prefix("def main") else {
        return false;
    };
    let Some(after_open) = rest.trim_start().strip_prefix('(') else {
        return false;
    };
    let inside = after_open.trim_start();
    inside.is_empty() || inside.starts_with('#')
}

fn has_closing_paren_with_colon(lines: &[&str], start: usize) -> bool {
    let mut next = start + 1;
    while next < lines.len() {
        let trimmed = lines[next].trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            next += 1;
            continue;
        }
        return trimmed.strip_prefix(')').is_some_and(suffix_is_colon);
    }
    false
}

fn defines_main_with_multiline_empty_parens(source: &str) -> bool {
    let lines: Vec<&str> = source.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        if def_main_opens_empty_parens(line) && has_closing_paren_with_colon(&lines, index) {
            return true;
        }
    }
    false
}

pub fn defines_main(source: &str) -> bool {
    source.lines().any(defines_empty_main) || defines_main_with_multiline_empty_parens(source)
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
    fn test_defines_main_with_empty_multiline_parentheses() {
        assert!(defines_main("def main(\n):\n    print(1)\n"));
    }

    #[test]
    fn test_defines_main_ignores_comments_indented_code_and_other_names() {
        assert!(!defines_main("# def main():\n"));
        assert!(!defines_main("if True:\n    def main():\n        pass\n"));
        assert!(!defines_main("def main(arg):\n    return arg\n"));
    }
}
