import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
INSTALLER = ROOT / "scripts" / "install.ps1"


class InstallPs1Test(unittest.TestCase):
    def setUp(self) -> None:
        self.text = INSTALLER.read_text(encoding="utf-8")

    def test_uses_a_checksum(self) -> None:
        self.assertIn("Get-FileHash -Algorithm SHA256", self.text)

    def test_accepts_a_local_release_file(self) -> None:
        self.assertIn("if ($uri.IsFile)", self.text)
        self.assertIn("Copy-Item -Path $uri.LocalPath", self.text)

    def test_downloads_through_one_helper(self) -> None:
        self.assertEqual(self.text.count("Get-RuneAsset "), 3)

    def test_rejects_a_checksum_mismatch(self) -> None:
        self.assertIn("checksum mismatch", self.text)

    def test_expands_the_windows_archive(self) -> None:
        self.assertIn("Expand-Archive", self.text)

    def test_installs_the_executable(self) -> None:
        self.assertIn('Join-Path $binDir "rune.exe"', self.text)

    def test_installs_the_rx_alias(self) -> None:
        self.assertIn('Join-Path $binDir "rx.exe"', self.text)

    def test_installs_the_python_libraries_next_to_the_launchers(self) -> None:
        self.assertIn(
            'Copy-Item -Path (Join-Path $versionDir "bin\\*.dll") -Destination $binDir', self.text
        )

    def test_updates_the_user_path(self) -> None:
        self.assertIn('[Environment]::SetEnvironmentVariable("Path", $newPath, "User")', self.text)

    def test_avoids_duplicate_path_entries(self) -> None:
        self.assertIn("if (-not ($entries -contains $binDir))", self.text)


if __name__ == "__main__":
    unittest.main()
