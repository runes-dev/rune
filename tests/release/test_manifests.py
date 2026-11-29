import json
import unittest

from scripts.release import manifests


class ManifestsTest(unittest.TestCase):
    version = "0.1.0"
    url = "https://example.invalid/rune-0.1.0-windows-x86_64.zip"
    sha256 = "a" * 64

    def test_winget_version_has_the_identifier(self) -> None:
        self.assertIn("PackageIdentifier: Espoir-Loem.rune", manifests.winget_version(self.version))

    def test_winget_installer_has_the_url(self) -> None:
        self.assertIn(self.url, manifests.winget_installer(self.version, self.url, self.sha256))

    def test_winget_installer_has_the_hash(self) -> None:
        self.assertIn(self.sha256, manifests.winget_installer(self.version, self.url, self.sha256))

    def test_winget_installer_declares_the_command(self) -> None:
        text = manifests.winget_installer(self.version, self.url, self.sha256)
        self.assertIn("Commands:\n- rune\n", text)

    def test_winget_installer_declares_a_portable_zip(self) -> None:
        text = manifests.winget_installer(self.version, self.url, self.sha256)
        self.assertIn("NestedInstallerType: portable", text)

    def test_winget_installer_declares_the_relative_binary(self) -> None:
        text = manifests.winget_installer(self.version, self.url, self.sha256)
        self.assertIn("RelativeFilePath: bin\\rune.exe", text)

    def test_winget_locale_has_the_license(self) -> None:
        self.assertIn("License: MIT", manifests.winget_locale(self.version))

    def test_scoop_is_valid_json(self) -> None:
        parsed = json.loads(manifests.scoop(self.version, self.url, self.sha256))
        self.assertEqual(parsed["version"], self.version)

    def test_scoop_has_the_hash(self) -> None:
        parsed = json.loads(manifests.scoop(self.version, self.url, self.sha256))
        self.assertEqual(parsed["hash"], self.sha256)

    def test_homebrew_has_the_url(self) -> None:
        self.assertIn(self.url, manifests.homebrew(self.version, self.url, self.sha256))

    def test_homebrew_has_the_binary(self) -> None:
        self.assertIn('bin.install "rune/bin/rune" => "rune"', manifests.homebrew(self.version, self.url, self.sha256))


if __name__ == "__main__":
    unittest.main()
