import pathlib
import tempfile
import unittest

from scripts import generate_packaging
from scripts.release import validate_manifests


class ValidateManifestsTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.hashes = {
            "rune-0.1.0-windows-x86_64.zip": "a" * 64,
            "rune-0.1.0-macos-x86_64.tar.gz": "b" * 64,
            "rune-0.1.0-macos-arm64.tar.gz": "c" * 64,
        }
        generate_packaging.generate(self.root, "0.1.0", self.hashes, "https://example.invalid")

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def test_accepts_generated_manifests(self) -> None:
        self.assertEqual(validate_manifests.validate(self.root, "0.1.0"), [])

    def test_rejects_a_missing_winget_file(self) -> None:
        (self.root / "winget" / "0.1.0" / "Espoir-Loem.rune.installer.yaml").unlink()
        self.assertTrue(validate_manifests.validate(self.root, "0.1.0"))

    def test_rejects_a_wrong_winget_path(self) -> None:
        installer = self.root / "winget" / "0.1.0" / "Espoir-Loem.rune.installer.yaml"
        text = installer.read_text(encoding="utf-8")
        installer.write_text(text.replace("rune\\bin\\rune.exe", "bin\\rune.exe"), encoding="utf-8")
        self.assertTrue(validate_manifests.validate(self.root, "0.1.0"))

    def test_rejects_a_short_hash(self) -> None:
        scoop = self.root / "scoop" / "rune.json"
        text = scoop.read_text(encoding="utf-8")
        scoop.write_text(text.replace("a" * 64, "abc"), encoding="utf-8")
        self.assertTrue(validate_manifests.validate(self.root, "0.1.0"))

    def test_rejects_a_single_architecture_homebrew_formula(self) -> None:
        formula = self.root / "homebrew" / "rune.rb"
        text = formula.read_text(encoding="utf-8")
        formula.write_text(text.replace("if Hardware::CPU.intel?", "if false"), encoding="utf-8")
        self.assertTrue(validate_manifests.validate(self.root, "0.1.0"))


if __name__ == "__main__":
    unittest.main()
