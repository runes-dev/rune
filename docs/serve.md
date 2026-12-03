# How do I serve a Python app with rune?

`rune serve main.py` starts an HTTP server from a plain Python file. The server itself runs in Rust. Handlers are ordinary Python functions discovered from the module.

```bash
rune serve main.py
rune serve main.py --host 127.0.0.1 --port 8000
rune serve main.py --watch
rune serve --watch main.py --fallback
```

Routes are declared as a `routes` list of `(method, path, handler)` tuples, or through the `Router` class from `rune.http`. Request and response objects come from the same module.

```python
from rune.http import Response

def hello(request):
    return Response("hello")

def echo(request):
    return Response(request.body)

routes = [
    ("GET", "/hello", hello),
    ("POST", "/echo", echo),
]
```

A handler receives a `Request` with `method`, `path`, `headers`, `body` and `query`. It returns a `Response(body, status=200, headers=None)`. Files in `public/` are served for GET requests before routes are checked.

`--watch` restarts the server when the source file changes. `--host` and `--port` control the bind address. A port already in use makes the command fail with a clear error.

Handlers run through the Python runtime resolved by [the python command](python.md). The current native compiler subset does not cover HTTP handlers, so compiled handler execution is not part of this first slice. The `--fallback` flag is accepted for compatibility with the run command. See [Issue #15](https://github.com/runes-dev/rune/issues/15).
