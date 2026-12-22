import json
import unittest

from scripts.release import manifests


class ManifestsTest(unittest.TestCase):
    version = "0.1.0"
    url = "https://example.invalid/rune-0.1.0-windows-x86_64.zip"
    sha256 = "a" * 64
    intel_url = "https://example.invalid/rune-0.1.0-macos-x86_64.tar.gz"
    intel_sha256 = "b" * 64
    arm_url = "https://example.invalid/rune-0.1.0-macos-arm64.tar.gz"
    arm_sha256 = "c" * 64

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
        self.assertIn("RelativeFilePath: rune\\bin\\rune.exe", text)

    def test_winget_installer_declares_the_relative_alias(self) -> None:
        text = manifests.winget_installer(self.version, self.url, self.sha256)
        self.assertIn("RelativeFilePath: rune\\bin\\rx.exe", text)

    def test_winget_installer_declares_both_commands(self) -> None:
        text = manifests.winget_installer(self.version, self.url, self.sha256)
        self.assertIn("Commands:\n- rune\n- rx\n", text)

    def test_winget_locale_has_the_license(self) -> None:
        self.assertIn("License: MIT", manifests.winget_locale(self.version))

    def test_scoop_is_valid_json(self) -> None:
        parsed = json.loads(manifests.scoop(self.version, self.url, self.sha256))
        self.assertEqual(parsed["version"], self.version)

    def test_scoop_has_the_hash(self) -> None:
        parsed = json.loads(manifests.scoop(self.version, self.url, self.sha256))
        self.assertEqual(parsed["hash"], self.sha256)

    def test_scoop_has_both_executables(self) -> None:
        parsed = json.loads(manifests.scoop(self.version, self.url, self.sha256))
        self.assertEqual(parsed["bin"], ["bin\\rune.exe", "bin\\rx.exe"])

    def test_scoop_extracts_the_rune_directory(self) -> None:
        parsed = json.loads(manifests.scoop(self.version, self.url, self.sha256))
        self.assertEqual(parsed["extract_dir"], "rune")

    def test_homebrew_uses_intel_and_arm_archives(self) -> None:
        formula = manifests.homebrew(
            self.version, self.intel_url, self.intel_sha256, self.arm_url, self.arm_sha256
        )
        self.assertIn("if Hardware::CPU.intel?", formula)
        self.assertIn(self.intel_url, formula)
        self.assertIn(self.arm_url, formula)

    def test_homebrew_has_both_hashes(self) -> None:
        formula = manifests.homebrew(
            self.version, self.intel_url, self.intel_sha256, self.arm_url, self.arm_sha256
        )
        self.assertIn(self.intel_sha256, formula)
        self.assertIn(self.arm_sha256, formula)

    def test_homebrew_installs_the_runtime(self) -> None:
        formula = manifests.homebrew(
            self.version, self.intel_url, self.intel_sha256, self.arm_url, self.arm_sha256
        )
        self.assertIn('(lib/"rune").install "runtime"', formula)

    def test_homebrew_installs_both_executables(self) -> None:
        formula = manifests.homebrew(
            self.version, self.intel_url, self.intel_sha256, self.arm_url, self.arm_sha256
        )
        self.assertIn('bin.install "bin/rune" => "rune"', formula)
        self.assertIn('bin.install "bin/rx" => "rx"', formula)


if __name__ == "__main__":
    unittest.main()
