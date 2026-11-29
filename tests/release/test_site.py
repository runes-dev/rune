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

    def test_index_is_generated_from_the_docs_index(self) -> None:
        self.assertIn("Documentation index", self.text("index.html"))

    def test_install_page_is_generated(self) -> None:
        self.assertIn("How do I install rune?", self.text("install.html"))

    def test_architecture_page_is_generated(self) -> None:
        self.assertTrue((self.output / "adr" / "0001-ahead-of-time-compilation.html").is_file())

    def test_headings_have_identifiers(self) -> None:
        self.assertIn('<h1 id="how-do-i-install-rune">', self.text("install.html"))

    def test_code_fences_are_escaped(self) -> None:
        self.assertIn("&lt;file.py&gt;", self.text("README.html"))

    def test_local_markdown_links_become_site_links(self) -> None:
        self.assertIn('href="install.html"', self.text("index.html"))

    def test_parent_markdown_links_stay_inside_the_site(self) -> None:
        self.assertIn('href="README.html"', self.text("index.html"))

    def test_external_links_are_kept(self) -> None:
        self.assertIn("https://github.com/runes-dev/rune", self.text("index.html"))

    def test_pages_have_a_description(self) -> None:
        self.assertIn('<meta name="description"', self.text("install.html"))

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
