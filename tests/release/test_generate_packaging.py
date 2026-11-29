import pathlib
import tempfile
import unittest

from scripts import generate_packaging


class GeneratePackagingTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.hashes = {
            "rune-0.1.0-windows-x86_64.zip": "a" * 64,
            "rune-0.1.0-macos-x86_64.tar.gz": "b" * 64,
            "rune-0.1.0-macos-arm64.tar.gz": "c" * 64,
        }

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def generate(self) -> list[pathlib.Path]:
        return generate_packaging.generate(
            self.root,
            version="0.1.0",
            hashes=self.hashes,
            repository="https://github.com/runes-dev/rune",
        )

    def test_writes_three_winget_files(self) -> None:
        winget = [path for path in self.generate() if "winget" in path.parts]
        self.assertEqual(len(winget), 3)

    def test_writes_one_scoop_file(self) -> None:
        scoop = [path for path in self.generate() if "scoop" in path.parts]
        self.assertEqual(len(scoop), 1)

    def test_writes_one_homebrew_file(self) -> None:
        homebrew = [path for path in self.generate() if "homebrew" in path.parts]
        self.assertEqual(len(homebrew), 1)

    def test_winget_uses_the_windows_hash(self) -> None:
        installer = next(path for path in self.generate() if path.name.endswith(".installer.yaml"))
        self.assertIn("a" * 64, installer.read_text(encoding="utf-8"))

    def test_homebrew_uses_both_macos_hashes(self) -> None:
        formula = next(path for path in self.generate() if path.name == "rune.rb")
        text = formula.read_text(encoding="utf-8")
        self.assertIn("b" * 64, text)
        self.assertIn("c" * 64, text)

    def test_manifests_are_generated_from_published_urls(self) -> None:
        text = "\n".join(path.read_text(encoding="utf-8") for path in self.generate())
        self.assertIn("https://github.com/runes-dev/rune/releases/download/v0.1.0/", text)


if __name__ == "__main__":
    unittest.main()
