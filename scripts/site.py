import argparse
import html
import pathlib
import posixpath
import re
import shutil

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPOSITORY = "https://github.com/runes-dev/rune"
FENCE = re.compile(r"```(\w*)\n(.*?)```", re.DOTALL)
HEADING = re.compile(r"^(#{1,6})\s+(.*)$")
LINK = re.compile(r"\[([^\]]+)\]\(([^)]+)\)")
CODE = re.compile(r"`([^`]+)`")

STYLE = """body { font: 16px/1.6 system-ui, sans-serif; margin: 0 auto; max-width: 48rem; padding: 2rem 1rem; color: #1b1b1b; }
header { border-bottom: 1px solid #ddd; margin-bottom: 2rem; padding-bottom: 1rem; }
header nav a { margin-right: 1rem; }
a { color: #1456a0; }
pre { background: #f5f5f5; overflow-x: auto; padding: 1rem; }
code { font-family: ui-monospace, monospace; }
h1, h2, h3 { line-height: 1.25; }
footer { border-top: 1px solid #ddd; color: #666; margin-top: 3rem; padding-top: 1rem; font-size: 0.875rem; }
"""

TEMPLATE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="description" content="{description}">
<title>{title} - rune</title>
<link rel="stylesheet" href="{root}assets/style.css">
</head>
<body>
<header>
<a class="brand" href="{root}index.html">rune</a>
<nav>
<a href="{root}install.html">Install</a>
<a href="{root}rx.html">rx</a>
<a href="{root}venv.html">Environments</a>
<a href="{root}README.html">Readme</a>
</nav>
</header>
<main>
{body}
</main>
<footer>Generated from the repository documentation.</footer>
</body>
</html>
"""


def sources() -> dict[str, str]:
    pages: dict[str, str] = {}
    for path in sorted((ROOT / "docs").rglob("*.md")):
        relative = path.relative_to(ROOT).as_posix()
        pages[relative] = (
            "index.html"
            if relative == "docs/README.md"
            else path.relative_to(ROOT / "docs").with_suffix(".html").as_posix()
        )
    for directory in (ROOT, ROOT / "benchmarks"):
        for path in sorted(directory.glob("*.md")):
            relative = path.relative_to(ROOT).as_posix()
            pages[relative] = path.relative_to(ROOT).with_suffix(".html").as_posix()
    return pages


def rewrite(url: str, source: str, pages: dict[str, str]) -> str:
    address, marker, fragment = url.partition("#")
    if not address or re.match(r"^[a-z]+:", address) or address.startswith("//"):
        return url
    target = posixpath.normpath(posixpath.join(posixpath.dirname(source), address))
    suffix = marker + fragment if marker else ""
    if target in pages:
        return pages[target] + suffix
    return f"{REPOSITORY}/blob/main/{target}{suffix}"


def inline(text: str, source: str, pages: dict[str, str]) -> str:
    escaped = html.escape(text, quote=False)
    escaped = CODE.sub(lambda match: f"<code>{match.group(1)}</code>", escaped)
    escaped = LINK.sub(
        lambda match: f'<a href="{rewrite(match.group(2), source, pages)}">{match.group(1)}</a>',
        escaped,
    )
    return re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", escaped)


def slug(label: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", label.lower()).strip("-")


def hide_fences(text: str) -> tuple[str, list[str]]:
    blocks: list[str] = []

    def keep(match: re.Match[str]) -> str:
        language, body = match.groups()
        blocks.append(f'<pre><code class="language-{language}">{html.escape(body)}</code></pre>')
        return f"\x00{len(blocks) - 1}\x00"

    return FENCE.sub(keep, text), blocks


def flush_paragraph(lines: list[str], paragraph: list[str], source: str, pages: dict[str, str]) -> None:
    if paragraph:
        lines.append(f"<p>{inline(' '.join(paragraph), source, pages)}</p>")
        paragraph.clear()


def flush_items(lines: list[str], items: list[str], source: str, pages: dict[str, str]) -> None:
    if items:
        rendered = "".join(f"<li>{inline(item, source, pages)}</li>" for item in items)
        lines.append(f"<ul>{rendered}</ul>")
        items.clear()


def heading_html(match: re.Match[str], source: str, pages: dict[str, str]) -> str:
    level = len(match.group(1))
    label = match.group(2)
    return f'<h{level} id="{slug(label)}">{inline(label, source, pages)}</h{level}>'


def render(text: str, source: str, pages: dict[str, str]) -> str:
    text, blocks = hide_fences(text)
    lines: list[str] = []
    paragraph: list[str] = []
    items: list[str] = []
    for raw in text.splitlines():
        stripped = raw.strip()
        if not stripped:
            flush_paragraph(lines, paragraph, source, pages)
            flush_items(lines, items, source, pages)
        elif match := HEADING.match(stripped):
            flush_paragraph(lines, paragraph, source, pages)
            flush_items(lines, items, source, pages)
            lines.append(heading_html(match, source, pages))
        elif stripped.startswith("- "):
            flush_paragraph(lines, paragraph, source, pages)
            items.append(stripped[2:])
        else:
            flush_items(lines, items, source, pages)
            paragraph.append(stripped)
    flush_paragraph(lines, paragraph, source, pages)
    flush_items(lines, items, source, pages)
    result = "\n".join(lines)
    for index, block in enumerate(blocks):
        result = result.replace(f"\x00{index}\x00", block)
    return result


def describe(text: str) -> str:
    for line in text.splitlines():
        stripped = line.strip()
        if stripped and not stripped.startswith(("#", "```", "- ")):
            plain = LINK.sub(r"\1", stripped)
            return html.escape(CODE.sub(r"\1", plain)[:200], quote=True)
    return "Documentation for the rune ahead of time Python compiler"


def title(text: str) -> str:
    for line in text.splitlines():
        if line.startswith("# "):
            return html.escape(line[2:].strip(), quote=True)
    return "rune"


def build(out_dir: pathlib.Path) -> list[pathlib.Path]:
    output = pathlib.Path(out_dir)
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    (output / "assets").mkdir()
    (output / "assets" / "style.css").write_text(STYLE, encoding="utf-8")
    pages = sources()
    written: list[pathlib.Path] = []
    for source, destination in pages.items():
        text = (ROOT / source).read_text(encoding="utf-8")
        relative_root = "../" * destination.count("/")
        document = TEMPLATE.format(
            description=describe(text),
            title=title(text),
            body=render(text, source, pages),
            root=relative_root,
        )
        path = output / destination
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(document, encoding="utf-8")
        written.append(path)
    return written


def main() -> None:
    parser = argparse.ArgumentParser(description="Build the GitHub Pages site from the docs")
    parser.add_argument("--out-dir", required=True)
    arguments = parser.parse_args()
    for path in build(pathlib.Path(arguments.out_dir)):
        print(path.name)


if __name__ == "__main__":
    main()
