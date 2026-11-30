import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
README = ROOT / "README.md"
INSTALL = ROOT / "docs" / "install.md"
SHELL_COMMAND = "curl -fsSL https://github.com/runes-dev/rune/releases/latest/download/install.sh | sh"
POWERSHELL_COMMAND = "irm https://github.com/runes-dev/rune/releases/latest/download/install.ps1 | iex"


class OneCommandInstallTest(unittest.TestCase):
    def test_readme_shows_one_shell_command(self) -> None:
        self.assertIn(SHELL_COMMAND, README.read_text(encoding="utf-8"))

    def test_readme_does_not_ask_for_a_separate_checksum_download(self) -> None:
        self.assertNotIn("install.sh.sha256", README.read_text(encoding="utf-8"))

    def test_install_guide_shows_one_shell_command(self) -> None:
        self.assertIn(SHELL_COMMAND, INSTALL.read_text(encoding="utf-8"))

    def test_install_guide_shows_one_powershell_command(self) -> None:
        self.assertIn(POWERSHELL_COMMAND, INSTALL.read_text(encoding="utf-8"))

    def test_install_guide_does_not_ask_for_a_separate_checksum_download(self) -> None:
        self.assertNotIn("install.sh.sha256", INSTALL.read_text(encoding="utf-8"))

    def test_install_guide_documents_the_path_for_new_shells(self) -> None:
        self.assertIn("new shells", INSTALL.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
