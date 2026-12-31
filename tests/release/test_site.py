import pathlib
import re
import tempfile
import unittest

from scripts import site

ROOT = pathlib.Path(__file__).resolve().parents[2]
PAGES = ROOT / ".github" / "workflows" / "pages.yml"


class SiteTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.output = pathlib.Path(self.temporary.name)
        site.build(self.output)

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def text(self, name: str) -> str:
        return (self.output / name).read_text(encoding="utf-8")

    def styles(self) -> str:
        return (self.output / "assets" / "style.css").read_text(encoding="utf-8")

    def test_index_is_generated_from_the_readme(self) -> None:
        self.assertIn("rune is an installable Python compiler", self.text("index.html"))

    def test_documentation_index_has_its_own_page(self) -> None:
        self.assertIn("Documentation index", self.text("docs.html"))

    def test_install_page_is_generated(self) -> None:
        self.assertIn("How do I install rune?", self.text("install.html"))

    def test_architecture_page_is_generated(self) -> None:
        self.assertTrue((self.output / "adr" / "0001-ahead-of-time-compilation.html").is_file())

    def test_headings_have_identifiers(self) -> None:
        self.assertIn('<h1 id="how-do-i-install-rune">', self.text("install.html"))

    def test_code_fences_are_escaped(self) -> None:
        self.assertIn("&lt;file.py&gt;", self.text("index.html"))

    def test_code_fences_are_blocks(self) -> None:
        self.assertNotIn("<p><pre>", self.text("index.html"))

    def test_ordered_lists_are_rendered(self) -> None:
        self.assertIn("<ol>", self.text("index.html"))

    def test_tables_are_rendered(self) -> None:
        self.assertIn("<table>", self.text("index.html"))

    def test_homepage_has_a_hero(self) -> None:
        self.assertIn('<section class="hero">', self.text("index.html"))

    def test_homepage_shows_the_one_command_install(self) -> None:
        command = "curl -fsSL https://runes-dev.github.io/rune/install.sh | sh"
        self.assertIn(command, self.text("index.html"))

    def test_shell_installer_is_published(self) -> None:
        self.assertIn("New shells will pick it up automatically.", (self.output / "install.sh").read_text(encoding="utf-8"))

    def test_powershell_installer_is_published(self) -> None:
        self.assertIn("SetEnvironmentVariable", (self.output / "install.ps1").read_text(encoding="utf-8"))

    def test_homepage_shows_a_plain_python_command(self) -> None:
        self.assertIn("rune main.py", self.text("index.html"))

    def test_homepage_links_to_the_install_guide(self) -> None:
        self.assertIn('class="button primary" href="install.html"', self.text("index.html"))

    def test_local_markdown_links_become_site_links(self) -> None:
        self.assertIn('href="install.html"', self.text("index.html"))

    def test_documentation_link_points_to_the_docs_page(self) -> None:
        self.assertIn('href="docs.html"', self.text("index.html"))

    def test_external_links_are_kept(self) -> None:
        self.assertIn("https://github.com/runes-dev/rune", self.text("index.html"))

    def test_pages_have_a_description(self) -> None:
        self.assertIn('<meta name="description"', self.text("install.html"))

    def test_styles_have_a_gradient_hero(self) -> None:
        self.assertIn("linear-gradient", self.styles())

    def test_styles_adapt_to_small_screens(self) -> None:
        self.assertIn("@media (max-width:", self.styles())

    def test_a_link_from_a_subdirectory_stays_relative_to_its_page(self) -> None:
        pages = {
            "docs/rfc/0001-template-syntax.md": "rfc/0001-template-syntax.html",
            "docs/adr/0001-ahead-of-time-compilation.md": "adr/0001-ahead-of-time-compilation.html",
        }
        link = site.rewrite(
            "../adr/0001-ahead-of-time-compilation.md",
            "docs/rfc/0001-template-syntax.md",
            pages,
        )
        self.assertEqual(link, "../adr/0001-ahead-of-time-compilation.html")

    def test_a_link_from_the_root_stays_relative_to_the_root(self) -> None:
        pages = {"README.md": "index.html", "docs/README.md": "docs.html"}
        self.assertEqual(site.rewrite("docs/README.md", "README.md", pages), "docs.html")

    def test_every_internal_link_has_a_target(self) -> None:
        missing: list[str] = []
        for page in sorted(self.output.rglob("*.html")):
            for href in re.findall(r'href="([^"]+)"', page.read_text(encoding="utf-8")):
                if href.startswith(("http:", "https:", "#", "mailto:")):
                    continue
                target = (page.parent / href.split("#", 1)[0]).resolve()
                if not target.is_file():
                    missing.append(f"{page.name}: {href}")
        self.assertEqual(missing, [])

    def test_pages_workflow_publishes_on_main(self) -> None:
        text = PAGES.read_text(encoding="utf-8")
        self.assertIn("branches: [main]", text)

    def test_pages_workflow_uses_the_generated_site(self) -> None:
        text = PAGES.read_text(encoding="utf-8")
        self.assertIn("python -m scripts.site", text)
        self.assertIn("actions/deploy-pages", text)


if __name__ == "__main__":
    unittest.main()
