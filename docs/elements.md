# How do I write a UI element in rune?

A template is the element returned by a component, written with angle brackets and lowered to a neutral element tree.

Elements are the only enhanced syntax. A file without an element stays valid Python and still runs under CPython. A file that uses an element is parsed by rune. The IR below has no HTML, DOM or framework semantics; a renderer adapter decides the output.

## Where elements are allowed

- A component is a function whose name starts with an uppercase letter.
- A component template is the element expression of a `return` statement.
- Everything before the return is ordinary Python.
- Props are normal typed Python parameters.

```python
def Button(label: str, items: list[str]):
    variant = "primary" if items else "empty"
    return <button class={variant}>{label}</button>
```

## Grammar

`NAME` is a Python identifier shape. Whitespace between tokens is not significant outside text.

```text
template    := element
element     := tag | fragment
tag         := "<" NAME attributes ( "/>" | ">" children "</" NAME ">" )
fragment    := "<>" children "</>"
attributes  := attribute*
attribute   := NAME ( "=" attribute_value )?
attribute_value := STRING | "{" expression "}"
children    := child*
child       := text | tag | fragment | "{" block "}"
block       := expression
             | "if" expression ":" children ( "else:" children )?
             | "for" target "in" expression ":" children
target      := NAME ( "," NAME )*
```

Rules the grammar leaves to the parser:

- The closing name must equal the opening name, compared case-sensitively.
- A lowercase name is an intrinsic element. An uppercase name is a component call.
- `/>` closes an element with no children. `<></>` is an empty fragment.
- Only `if`, `else` and `for` are accepted inside a block. `elif` is rejected; write `else:` with a nested `if`.
- Inside a block, indentation follows Python: one indented sequence after `if ...:`, `else:` or `for ...:`.
- An unclosed tag or a mismatched closing tag is a parse error at its line and column.

## Text

A text run is the raw characters between two tags, or between a tag and a brace.

- A run without a newline is kept unchanged.
- A run with a newline is split into lines, each line is trimmed, empty lines are dropped, and the remaining lines are joined with one space.
- A run whose result is empty produces no node.

## Attributes and props

Three forms are accepted:

```python
<input class="field" value={value} disabled />
```

- `class="field"` is text.
- `value={value}` is a Python expression.
- `disabled` is a bare attribute with no value. A renderer treats it as boolean true.

Attribute names are Python identifier shapes. The same forms are props on a component.

## Expressions and braces

`{...}` holds one Python expression, or a block statement.

- The closing brace is the one that matches the opening brace, counting nested `()`, `[]` and `{}` and skipping Python string literals.
- `{index + 1}` and `{user.name}` are expression nodes.
- `{ if ...: ... else: ... }` is a condition node.
- `{ for ... in ...: ... }` is a loop node.
- These blocks nest, and a block body can hold several children.

## The neutral IR

A template lowers to a JSON array of nodes. A fragment contributes no node of its own: its children are spliced into the surrounding array.

Every node has a `position` with a 1-based `line` and `column`, pointing at the first character of the node (`<` for a tag, the first character of a text run, `{` for a block).

| kind | keys |
| --- | --- |
| element | `tag`, `attributes`, `children`, `position` |
| component | `name`, `props`, `children`, `position` |
| text | `value`, `position` |
| expression | `source`, `position` |
| condition | `condition`, `then`, `else`, `position` |
| loop | `target`, `iterable`, `body`, `position` |

An attribute is `{"name": ..., "value": ...}` where the value is one of:

- `{"kind": "text", "value": "field"}`
- `{"kind": "expression", "source": "value"}`
- `null` for a bare attribute.

`condition`, `source`, `iterable` and `target` keep the Python source text. The IR does not parse them; a renderer adapter does.

## Examples

### A plain Python file

A file with no element has no IR and still runs under CPython.

```python
def fib(n: int) -> int:
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)
```

### A component with Python code

```python
def Button(label: str, items: list[str]):
    variant = "primary" if items else "empty"
    return <button class={variant}>{label}</button>
```

```json
[
  {
    "kind": "element",
    "tag": "button",
    "attributes": [
      {"name": "class", "value": {"kind": "expression", "source": "variant"}}
    ],
    "children": [
      {"kind": "expression", "source": "label", "position": {"line": 3, "column": 36}}
    ],
    "position": {"line": 3, "column": 12}
  }
]
```

### Attributes in all three forms

```python
def Input(value: str):
    return <input class="field" value={value} disabled />
```

```json
[
  {
    "kind": "element",
    "tag": "input",
    "attributes": [
      {"name": "class", "value": {"kind": "text", "value": "field"}},
      {"name": "value", "value": {"kind": "expression", "source": "value"}},
      {"name": "disabled", "value": null}
    ],
    "children": [],
    "position": {"line": 2, "column": 12}
  }
]
```

### Text

```python
def Message():
    return <p>No users</p>
```

```json
[
  {
    "kind": "element",
    "tag": "p",
    "attributes": [],
    "children": [
      {"kind": "text", "value": "No users", "position": {"line": 2, "column": 15}}
    ],
    "position": {"line": 2, "column": 12}
  }
]
```

### A Python condition

```python
def Header(user: User):
    return <header>
        {
            if user.is_admin:
                <AdminBadge />
            else:
                <UserBadge />
        }
    </header>
```

```json
[
  {
    "kind": "element",
    "tag": "header",
    "attributes": [],
    "children": [
      {
        "kind": "condition",
        "condition": "user.is_admin",
        "then": [
          {"kind": "component", "name": "AdminBadge", "props": [], "children": [], "position": {"line": 5, "column": 17}}
        ],
        "else": [
          {"kind": "component", "name": "UserBadge", "props": [], "children": [], "position": {"line": 7, "column": 17}}
        ],
        "position": {"line": 3, "column": 9}
      }
    ],
    "position": {"line": 2, "column": 12}
  }
]
```

### A Python loop

```python
def UserList(users: list[User]):
    return <ul>
        {
            for user in users:
                <li>{user.name}</li>
        }
    </ul>
```

```json
[
  {
    "kind": "element",
    "tag": "ul",
    "attributes": [],
    "children": [
      {
        "kind": "loop",
        "target": "user",
        "iterable": "users",
        "body": [
          {
            "kind": "element",
            "tag": "li",
            "attributes": [],
            "children": [
              {"kind": "expression", "source": "user.name", "position": {"line": 5, "column": 21}}
            ],
            "position": {"line": 5, "column": 17}
          }
        ],
        "position": {"line": 3, "column": 9}
      }
    ],
    "position": {"line": 2, "column": 12}
  }
]
```

### Nested condition and loop

```python
def Dashboard(user: User, users: list[User]):
    return <main>
        <h1>{user.name}</h1>
        {
            if not users:
                <p>No users</p>
            else:
                <ul>
                    {
                        for index, member in enumerate(users):
                            <li>{index + 1}: {member.name}</li>
                    }
                </ul>
        }
    </main>
```

```json
[
  {
    "kind": "element",
    "tag": "main",
    "attributes": [],
    "children": [
      {
        "kind": "element",
        "tag": "h1",
        "attributes": [],
        "children": [
          {"kind": "expression", "source": "user.name", "position": {"line": 3, "column": 13}}
        ],
        "position": {"line": 3, "column": 9}
      },
      {
        "kind": "condition",
        "condition": "not users",
        "then": [
          {
            "kind": "element",
            "tag": "p",
            "attributes": [],
            "children": [
              {"kind": "text", "value": "No users", "position": {"line": 6, "column": 20}}
            ],
            "position": {"line": 6, "column": 17}
          }
        ],
        "else": [
          {
            "kind": "element",
            "tag": "ul",
            "attributes": [],
            "children": [
              {
                "kind": "loop",
                "target": "index, member",
                "iterable": "enumerate(users)",
                "body": [
                  {
                    "kind": "element",
                    "tag": "li",
                    "attributes": [],
                    "children": [
                      {"kind": "expression", "source": "index + 1", "position": {"line": 11, "column": 33}},
                      {"kind": "text", "value": ": ", "position": {"line": 11, "column": 44}},
                      {"kind": "expression", "source": "member.name", "position": {"line": 11, "column": 46}}
                    ],
                    "position": {"line": 11, "column": 29}
                  }
                ],
                "position": {"line": 9, "column": 21}
              }
            ],
            "position": {"line": 8, "column": 17}
          }
        ],
        "position": {"line": 4, "column": 9}
      }
    ],
    "position": {"line": 2, "column": 12}
  }
]
```

### A fragment

A fragment groups children without adding a node, so the template lowers to two nodes.

```python
def Detail(name: str, value: str):
    return <>
        <dt>{name}</dt>
        <dd>{value}</dd>
    </>
```

```json
[
  {
    "kind": "element",
    "tag": "dt",
    "attributes": [],
    "children": [
      {"kind": "expression", "source": "name", "position": {"line": 3, "column": 13}}
    ],
    "position": {"line": 3, "column": 9}
  },
  {
    "kind": "element",
    "tag": "dd",
    "attributes": [],
    "children": [
      {"kind": "expression", "source": "value", "position": {"line": 4, "column": 13}}
    ],
    "position": {"line": 4, "column": 9}
  }
]
```

## Execution

- A fully literal element is compiled to a string constant on the native path.
- An element with expression leaves is rendered natively: the structure becomes a format string and each expression an argument.
- An element with conditions, loops or components runs in the interpreter; the run command detects it and skips the native cache.
- The native (LLVM) subset does not compile elements yet. `rune build` on a template file stops with an error instead of writing a launcher.
- Printing an element renders markup, for example `print(<p>hi</p>)` prints `<p>hi</p>`.
- A render adapter decides the output: the console adapter renders markup, and the IR adapter renders JSON.
- `--emit-ir` prints the element IR as JSON.
- The default run and `--fallback` share the same interpreter, and their output is compared by the parity tests.

## What a parser test must cover

- nested tags, children and self-closing tags
- typed props and the three attribute forms
- uppercase components
- Python expressions
- conditions, loops and nested control flow
- fragments
- unclosed and mismatched tags
- source line and column mapping
