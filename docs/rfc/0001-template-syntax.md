# RFC-0001: Template syntax with Python blocks

Status: draft. Tracked by [issue #1](https://github.com/runes-dev/rune/issues/1).

## Question

How is a UI template written in a `.py` file without adding a second template language?

## Proposal

A component is a function whose name starts with an uppercase letter. Its template is the return expression. Everything before the return is ordinary Python. Inside the template, `{}` holds a Python expression or a Python block statement. There is no Jinja2 and no custom condition syntax.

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

def UserList(users: list[User]):
    return <ul>
        {
            for user in users:
                <li>{user.name}</li>
        }
    </ul>
```

Nested control flow uses the same rules:

```python
def Dashboard(user: User, users: list[User]):
    return <main>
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

Fragments group children without adding an element:

```python
def Detail(name: str, value: str):
    return <>
        <dt>{name}</dt>
        <dd>{value}</dd>
    </>
```

Lowercase names are intrinsic elements. Uppercase names are component calls. Attribute values and `{}` expressions are Python. Block statements use Python `if`, `else` and `for` with the file indentation.

## Lowering

The neutral IR has six node kinds: element, component, text, expression, condition and loop. Each node carries source line and column. The IR has no HTML semantics, no DOM dependency and no framework runtime. Renderer adapters decide the output.

## Checks

A parser test covers nested tags, typed props, children, uppercase components, Python expressions, conditions, loops, nested control flow, fragments, unclosed tags and source line mapping. Every added branch is covered.

## Open questions

- Does `for ... else` have a useful meaning in a template, or should it be rejected with a diagnostic?
- How are keyword arguments with Python expressions in names handled in attributes?
- What is the exact diagnostic when a block has no element inside it?
