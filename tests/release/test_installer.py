import pathlib
import unittest

from scripts.release import installer


class InstallerTest(unittest.TestCase):
    def setUp(self) -> None:
        self.home = pathlib.Path("/home/user")

    def test_root(self) -> None:
        self.assertEqual(installer.root(self.home), pathlib.Path("/home/user/.rune"))

    def test_version_dir(self) -> None:
        self.assertEqual(
            installer.version_dir(self.home, "0.1.0"),
            pathlib.Path("/home/user/.rune/versions/0.1.0"),
        )

    def test_bin_dir(self) -> None:
        self.assertEqual(installer.bin_dir(self.home), pathlib.Path("/home/user/.rune/bin"))

    def test_binary_name_uses_exe_on_windows(self) -> None:
        self.assertEqual(installer.binary_name("windows"), "rune.exe")

    def test_binary_name_has_no_suffix_on_linux(self) -> None:
        self.assertEqual(installer.binary_name("linux"), "rune")

    def test_alias_name_uses_exe_on_windows(self) -> None:
        self.assertEqual(installer.alias_name("windows"), "rx.exe")

    def test_alias_name_has_no_suffix_on_linux(self) -> None:
        self.assertEqual(installer.alias_name("linux"), "rx")

    def test_command_hint(self) -> None:
        self.assertEqual(
            installer.command_hint(self.home),
            "export PATH=/home/user/.rune/bin:$PATH",
        )


if __name__ == "__main__":
    unittest.main()
