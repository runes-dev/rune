import pathlib
import tempfile
import unittest

from scripts.release import checksums, installer_assets


class InstallerAssetsTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        scripts = self.root / "scripts"
        scripts.mkdir()
        (scripts / "install.sh").write_bytes(b"#!/bin/sh\necho rune\n")
        (scripts / "install.ps1").write_bytes(b"Write-Output rune\n")
        self.out = self.root / "dist"

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def test_publishes_both_installers(self) -> None:
        written = installer_assets.publish(self.root, self.out)
        names = [path.name for path in written]
        self.assertIn("install.sh", names)

    def test_publishes_a_checksum_for_each_installer(self) -> None:
        written = installer_assets.publish(self.root, self.out)
        names = [path.name for path in written]
        self.assertIn("install.ps1.sha256", names)

    def test_checksum_matches_the_published_script(self) -> None:
        installer_assets.publish(self.root, self.out)
        script = self.out / "install.sh"
        text = (self.out / "install.sh.sha256").read_text(encoding="utf-8")
        self.assertEqual(text.strip(), checksums.line(checksums.digest(script.read_bytes()), "install.sh"))


if __name__ == "__main__":
    unittest.main()
