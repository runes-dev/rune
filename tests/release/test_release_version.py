import pathlib
import re
import unittest

from scripts.release import runtime

ROOT = pathlib.Path(__file__).resolve().parents[2]
CARGO = ROOT / "Cargo.toml"
CACHE = ROOT / "src" / "helpers" / "cache" / "mod.rs"
SHELL_INSTALLER = ROOT / "scripts" / "install.sh"
POWERSHELL_INSTALLER = ROOT / "scripts" / "install.ps1"
README = ROOT / "README.md"
INSTALL = ROOT / "docs" / "install.md"
PACKAGES = ROOT / "docs" / "packages.md"
PYTHON_GUIDE = ROOT / "docs" / "python.md"
EXPECTED_VERSION = "0.9.0"


def cargo_version() -> str:
    text = CARGO.read_text(encoding="utf-8")
    match = re.search(r'^version = "([^"]+)"$', text, re.MULTILINE)
    assert match is not None
    return match.group(1)


class ReleaseVersionTest(unittest.TestCase):
    def test_cargo_version_is_the_next_release(self) -> None:
        self.assertEqual(cargo_version(), EXPECTED_VERSION)

    def test_shell_installer_defaults_to_the_cargo_version(self) -> None:
        text = SHELL_INSTALLER.read_text(encoding="utf-8")
        self.assertIn(f"RUNE_VERSION:-{cargo_version()}", text)

    def test_powershell_installer_defaults_to_the_cargo_version(self) -> None:
        text = POWERSHELL_INSTALLER.read_text(encoding="utf-8")
        self.assertIn(f'else {{ "{cargo_version()}" }}', text)

    def test_cache_version_matches_the_cargo_version(self) -> None:
        text = CACHE.read_text(encoding="utf-8")
        self.assertIn(f"rune-{cargo_version()}", text)

    def test_readme_names_the_cargo_version(self) -> None:
        text = README.read_text(encoding="utf-8")
        self.assertIn(f"Version {cargo_version()} publishes", text)

    def test_install_guide_uses_the_cargo_version(self) -> None:
        text = INSTALL.read_text(encoding="utf-8")
        self.assertIn(f"RUNE_VERSION={cargo_version()}", text)

    def test_packages_guide_uses_the_cargo_version(self) -> None:
        text = PACKAGES.read_text(encoding="utf-8")
        self.assertIn(f'compiler = "{cargo_version()}"', text)

    def test_python_guide_names_the_pinned_runtime(self) -> None:
        text = PYTHON_GUIDE.read_text(encoding="utf-8")
        self.assertIn(f"Python {runtime.VERSION}", text)

    def test_python_guide_names_the_runtime_release(self) -> None:
        text = PYTHON_GUIDE.read_text(encoding="utf-8")
        self.assertIn(f"release {runtime.RELEASE}", text)

    def test_readme_names_the_pinned_runtime(self) -> None:
        text = README.read_text(encoding="utf-8")
        self.assertIn(f"Python {runtime.VERSION}", text)


if __name__ == "__main__":
    unittest.main()
