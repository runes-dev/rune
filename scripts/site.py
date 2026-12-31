import argparse
import html
import pathlib
import posixpath
import re
import shutil

ROOT = pathlib.Path(__file__).resolve().parent.parent
REPOSITORY = "https://github.com/runes-dev/rune"
HOME_SOURCE = "README.md"
DOCS_SOURCE = "docs/README.md"
INSTALLERS = ("install.sh", "install.ps1")
FENCE = re.compile(r"```(\w*)\n(.*?)```", re.DOTALL)
HEADING = re.compile(r"^(#{1,6})\s+(.*)$")
LINK = re.compile(r"\[([^\]]+)\]\(([^)]+)\)")
CODE = re.compile(r"`([^`]+)`")
BLOCK = re.compile(r"^\x00(\d+)\x00$")
ORDERED = re.compile(r"^\d+\.\s+(.*)$")

STYLE = """
:root {
  --accent: #6d5efc;
  --accent-light: #22d3ee;
  --dark: #0b1020;
  --ink: #111827;
  --line: #e2e8f0;
  --muted: #5b6472;
  --paper: #f8fafc;
}

* { box-sizing: border-box; }

body {
  background: radial-gradient(circle at 15% 0%, #eef2ff 0, transparent 32rem), var(--paper);
  color: var(--ink);
  font: 16px/1.65 system-ui, -apple-system, "Segoe UI", sans-serif;
  margin: 0;
}

a { color: #4f46e5; text-decoration: none; }
a:hover { text-decoration: underline; }

.site-header {
  background: rgba(248, 250, 252, 0.86);
  border-bottom: 1px solid rgba(226, 232, 240, 0.9);
  position: sticky;
  top: 0;
  z-index: 10;
  backdrop-filter: blur(12px);
}

.header-inner {
  align-items: center;
  display: flex;
  gap: 2rem;
  justify-content: space-between;
  margin: 0 auto;
  max-width: 72rem;
  padding: 1rem 1.5rem;
}

.brand {
  align-items: center;
  color: var(--ink);
  display: flex;
  font-size: 1.3rem;
  font-weight: 800;
  letter-spacing: -0.04em;
}

.brand::before {
  background: linear-gradient(135deg, var(--accent), var(--accent-light));
  border-radius: 0.35rem;
  content: "";
  height: 0.85rem;
  margin-right: 0.5rem;
  width: 0.85rem;
}

.site-header nav { display: flex; flex-wrap: wrap; gap: 1.25rem; }
.site-header nav a { color: var(--muted); font-size: 0.95rem; font-weight: 600; }
.site-header nav a:hover { color: var(--accent); text-decoration: none; }

main { margin: 0 auto; max-width: 72rem; padding: 0 1.5rem 4rem; }

.hero {
  align-items: center;
  display: grid;
  gap: 3rem;
  grid-template-columns: minmax(0, 1.05fr) minmax(0, 0.95fr);
  padding: 5rem 0 3rem;
}

.eyebrow {
  color: var(--accent);
  font-size: 0.8rem;
  font-weight: 750;
  letter-spacing: 0.16em;
  margin: 0;
  text-transform: uppercase;
}

.hero h1 {
  background: linear-gradient(100deg, var(--ink), var(--accent) 55%, #0891b2);
  background-clip: text;
  font-size: clamp(3rem, 7vw, 5.5rem);
  letter-spacing: -0.06em;
  line-height: 0.95;
  margin: 1rem 0 1.25rem;
  -webkit-background-clip: text;
  -webkit-text-fill-color: transparent;
}

.lead { color: var(--muted); font-size: 1.2rem; max-width: 38rem; }

.actions { display: flex; flex-wrap: wrap; gap: 0.75rem; margin-top: 2rem; }

.button {
  align-items: center;
  background: #fff;
  border: 1px solid var(--line);
  border-radius: 999px;
  display: inline-flex;
  font-weight: 650;
  padding: 0.8rem 1.1rem;
}

.button:hover { border-color: var(--accent); text-decoration: none; }

.button.primary {
  background: linear-gradient(100deg, var(--accent), #4f46e5);
  border-color: transparent;
  box-shadow: 0 10px 30px rgba(109, 94, 252, 0.28);
  color: #fff;
}

.terminal {
  background: var(--dark);
  border: 1px solid rgba(255, 255, 255, 0.12);
  border-radius: 1.25rem;
  box-shadow: 0 30px 70px rgba(15, 23, 42, 0.24);
  overflow: hidden;
  transform: rotate(0.4deg);
}

.terminal-bar {
  align-items: center;
  background: rgba(255, 255, 255, 0.05);
  display: flex;
  gap: 0.4rem;
  padding: 0.8rem 1rem;
}

.dot { border-radius: 50%; height: 0.65rem; width: 0.65rem; background: #fb7185; }
.dot:nth-child(2) { background: #fbbf24; }
.dot:nth-child(3) { background: #34d399; }

.terminal-label { color: #94a3b8; font: 0.8rem ui-monospace, monospace; margin-left: auto; }
.terminal pre { color: #e2e8f0; margin: 0; overflow-x: auto; padding: 1.4rem; }
.terminal code { font-size: 0.9rem; }

.prose, .article { margin: 0 auto; max-width: 52rem; }
.article { padding: 3rem 0; }

.prose h2, .article h2 {
  font-size: clamp(1.8rem, 4vw, 2.4rem);
  letter-spacing: -0.03em;
  margin: 3.5rem 0 1rem;
}

.prose h2::before {
  background: linear-gradient(100deg, var(--accent), var(--accent-light));
  border-radius: 999px;
  content: "";
  display: block;
  height: 0.2rem;
  margin-bottom: 0.85rem;
  width: 2.5rem;
}

.article > h1:first-child {
  font-size: clamp(2.4rem, 5vw, 3.6rem);
  letter-spacing: -0.04em;
  line-height: 1.1;
}

p code, li code, td code {
  background: #eef2ff;
  border-radius: 0.35rem;
  color: #4338ca;
  font-size: 0.9em;
  padding: 0.1rem 0.35rem;
}

pre {
  background: var(--dark);
  border-radius: 1rem;
  color: #e2e8f0;
  overflow-x: auto;
  padding: 1.25rem;
  box-shadow: 0 18px 40px rgba(15, 23, 42, 0.14);
}

pre code { background: none; color: inherit; padding: 0; }
code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }

body.home .prose > ul {
  display: grid;
  gap: 0.9rem;
  grid-template-columns: repeat(auto-fit, minmax(16rem, 1fr));
  list-style: none;
  padding: 0;
}

body.home .prose > ul li {
  background: #fff;
  border: 1px solid var(--line);
  border-radius: 1rem;
  box-shadow: 0 10px 30px rgba(15, 23, 42, 0.06);
  padding: 1rem 1.15rem;
}

li { margin: 0.35rem 0; }

table {
  background: #fff;
  border: 1px solid var(--line);
  border-collapse: collapse;
  border-radius: 1rem;
  display: table;
  margin: 1.5rem 0;
  overflow: hidden;
  width: 100%;
}

th, td { border-bottom: 1px solid var(--line); padding: 0.75rem; text-align: left; }
th { background: #f1f5f9; font-size: 0.9rem; text-transform: uppercase; }

.site-footer {
  border-top: 1px solid var(--line);
  color: var(--muted);
  font-size: 0.875rem;
  margin-top: 4rem;
  padding: 1.5rem 0;
  text-align: center;
}

@media (max-width: 860px) {
  .hero { grid-template-columns: 1fr; padding-top: 3rem; }
  .terminal { transform: none; }
  .header-inner { align-items: flex-start; flex-direction: column; gap: 0.75rem; }
  .site-header nav { gap: 0.9rem; }
}

@media (prefers-reduced-motion: reduce) {
  .terminal { transform: none; }
}
"""

TEMPLATE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="theme-color" content="#6d5efc">
<meta name="description" content="{description}">
<title>{title} - rune</title>
<link rel="stylesheet" href="{root}assets/style.css">
</head>
<body class="{body_class}">
<header class="site-header">
<div class="header-inner">
<a class="brand" href="{root}index.html">rune</a>
<nav aria-label="Main">
<a href="{root}install.html">Install</a>
<a href="{root}run.html">Run</a>
<a href="{root}docs.html">Docs</a>
<a href="{repository}">GitHub</a>
</nav>
</div>
</header>
<main>
{body}
</main>
<footer class="site-footer">Built from the repository documentation.</footer>
</body>
</html>
"""


def sources() -> dict[str, str]:
    pages: dict[str, str] = {}
    for path in sorted((ROOT / "docs").rglob("*.md")):
        relative = path.relative_to(ROOT).as_posix()
        pages[relative] = (
            "docs.html" if relative == DOCS_SOURCE else path.relative_to(ROOT / "docs").with_suffix(".html").as_posix()
        )
    for directory in (ROOT, ROOT / "benchmarks"):
        for path in sorted(directory.glob("*.md")):
            relative = path.relative_to(ROOT).as_posix()
            destination = "index.html" if relative == HOME_SOURCE else path.relative_to(ROOT).with_suffix(".html").as_posix()
            pages[relative] = destination
    return pages


def rewrite(url: str, source: str, pages: dict[str, str]) -> str:
    address, marker, fragment = url.partition("#")
    if not address or re.match(r"^[a-z]+:", address) or address.startswith("//"):
        return url
    target = posixpath.normpath(posixpath.join(posixpath.dirname(source), address))
    suffix = marker + fragment if marker else ""
    if target in pages:
        # The href is relative to the page that carries it, so a page in a
        # subdirectory must walk back up to reach a page elsewhere.
        origin = posixpath.dirname(pages[source])
        return posixpath.relpath(pages[target], origin) + suffix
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


def cells(line: str) -> list[str]:
    return [cell.strip() for cell in line.strip().strip("|").split("|")]


def table_html(rows: list[str], source: str, pages: dict[str, str]) -> str:
    header = "".join(f"<th>{inline(cell, source, pages)}</th>" for cell in cells(rows[0]))
    body = []
    for row in rows[2:]:
        columns = "".join(f"<td>{inline(cell, source, pages)}</td>" for cell in cells(row))
        body.append(f"<tr>{columns}</tr>")
    return f"<table><thead><tr>{header}</tr></thead><tbody>{''.join(body)}</tbody></table>"


def flush_paragraph(lines: list[str], paragraph: list[str], source: str, pages: dict[str, str]) -> None:
    if paragraph:
        lines.append(f"<p>{inline(' '.join(paragraph), source, pages)}</p>")
        paragraph.clear()


def flush_items(lines: list[str], items: list[str], source: str, pages: dict[str, str]) -> None:
    if items:
        rendered = "".join(f"<li>{inline(item, source, pages)}</li>" for item in items)
        lines.append(f"<ul>{rendered}</ul>")
        items.clear()


def flush_ordered(lines: list[str], ordered: list[str], source: str, pages: dict[str, str]) -> None:
    if ordered:
        rendered = "".join(f"<li>{inline(item, source, pages)}</li>" for item in ordered)
        lines.append(f"<ol>{rendered}</ol>")
        ordered.clear()


def flush_table(lines: list[str], table: list[str], source: str, pages: dict[str, str]) -> None:
    if table:
        lines.append(table_html(table, source, pages))
        table.clear()


def flush_all(
    lines: list[str],
    paragraph: list[str],
    items: list[str],
    ordered: list[str],
    table: list[str],
    source: str,
    pages: dict[str, str],
) -> None:
    flush_paragraph(lines, paragraph, source, pages)
    flush_items(lines, items, source, pages)
    flush_ordered(lines, ordered, source, pages)
    flush_table(lines, table, source, pages)


def heading_html(match: re.Match[str], source: str, pages: dict[str, str]) -> str:
    level = len(match.group(1))
    label = match.group(2)
    return f'<h{level} id="{slug(label)}">{inline(label, source, pages)}</h{level}>'


def render(text: str, source: str, pages: dict[str, str]) -> str:
    text, blocks = hide_fences(text)
    lines: list[str] = []
    paragraph: list[str] = []
    items: list[str] = []
    ordered: list[str] = []
    table: list[str] = []
    state = (lines, paragraph, items, ordered, table, source, pages)
    for raw in text.splitlines():
        stripped = raw.strip()
        if not stripped:
            flush_all(*state)
        elif match := BLOCK.match(stripped):
            flush_all(*state)
            lines.append(blocks[int(match.group(1))])
        elif match := HEADING.match(stripped):
            flush_all(*state)
            lines.append(heading_html(match, source, pages))
        elif stripped.startswith("|"):
            flush_paragraph(lines, paragraph, source, pages)
            flush_items(lines, items, source, pages)
            flush_ordered(lines, ordered, source, pages)
            table.append(stripped)
        elif match := ORDERED.match(stripped):
            flush_paragraph(lines, paragraph, source, pages)
            flush_items(lines, items, source, pages)
            flush_table(lines, table, source, pages)
            ordered.append(match.group(1))
        elif stripped.startswith("- "):
            flush_paragraph(lines, paragraph, source, pages)
            flush_ordered(lines, ordered, source, pages)
            flush_table(lines, table, source, pages)
            items.append(stripped[2:])
        else:
            flush_items(lines, items, source, pages)
            flush_ordered(lines, ordered, source, pages)
            flush_table(lines, table, source, pages)
            paragraph.append(stripped)
    flush_all(*state)
    return "\n".join(lines)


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


def skip_blank(lines: list[str], cursor: int) -> int:
    while cursor < len(lines) and not lines[cursor].strip():
        cursor += 1
    return cursor


def take_lead(lines: list[str], cursor: int) -> tuple[str, int]:
    parts: list[str] = []
    while cursor < len(lines) and lines[cursor].strip() and not lines[cursor].startswith("```"):
        parts.append(lines[cursor].strip())
        cursor += 1
    return " ".join(parts), cursor


def take_code(lines: list[str], cursor: int) -> tuple[str, int]:
    if cursor >= len(lines) or not lines[cursor].startswith("```"):
        return "", cursor
    cursor += 1
    body: list[str] = []
    while cursor < len(lines) and not lines[cursor].startswith("```"):
        body.append(lines[cursor])
        cursor += 1
    return "\n".join(body), min(cursor + 1, len(lines))


def opening(text: str) -> tuple[str, str, str, str]:
    lines = text.splitlines()
    heading = lines[0][2:].strip() if lines and lines[0].startswith("# ") else "rune"
    cursor = skip_blank(lines, 1)
    lead, cursor = take_lead(lines, cursor)
    cursor = skip_blank(lines, cursor)
    code, cursor = take_code(lines, cursor)
    return heading, lead, code, "\n".join(lines[cursor:])


def hero(heading: str, lead: str, code: str, source: str, pages: dict[str, str], root: str) -> str:
    return f"""<section class="hero">
<div class="hero-copy">
<p class="eyebrow">Ahead of time Python runtime</p>
<h1>{html.escape(heading)}</h1>
<p class="lead">{inline(lead, source, pages)}</p>
<div class="actions">
<a class="button primary" href="{root}install.html">Install rune</a>
<a class="button" href="{root}docs.html">Documentation</a>
<a class="button" href="{REPOSITORY}">GitHub</a>
</div>
</div>
<div class="terminal" aria-label="Quick start commands">
<div class="terminal-bar">
<span class="dot"></span><span class="dot"></span><span class="dot"></span>
<span class="terminal-label">quick start</span>
</div>
<pre><code>{html.escape(code)}</code></pre>
</div>
</section>"""


def render_home(text: str, source: str, pages: dict[str, str], root: str) -> str:
    heading, lead, code, rest = opening(text)
    opening_html = hero(heading, lead, code, source, pages, root)
    return f'{opening_html}\n<section class="prose">\n{render(rest, source, pages)}\n</section>'


def document(text: str, source: str, pages: dict[str, str], root: str, home: bool) -> str:
    body = render_home(text, source, pages, root) if home else render(text, source, pages)
    return TEMPLATE.format(
        description=describe(text),
        title=title(text),
        body=body,
        root=root,
        repository=REPOSITORY,
        body_class="home" if home else "page",
    )


def publish_installers(output: pathlib.Path) -> list[pathlib.Path]:
    written: list[pathlib.Path] = []
    for name in INSTALLERS:
        destination = output / name
        shutil.copy2(ROOT / "scripts" / name, destination)
        written.append(destination)
    return written


def build(out_dir: pathlib.Path) -> list[pathlib.Path]:
    output = pathlib.Path(out_dir)
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    (output / "assets").mkdir()
    (output / "assets" / "style.css").write_text(STYLE, encoding="utf-8")
    pages = sources()
    written = publish_installers(output)
    for source, destination in pages.items():
        text = (ROOT / source).read_text(encoding="utf-8")
        relative_root = "../" * destination.count("/")
        page = document(text, source, pages, relative_root, source == HOME_SOURCE)
        path = output / destination
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(page, encoding="utf-8")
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
