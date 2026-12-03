import hashlib
import os
import pathlib
import platform
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest

from scripts.release import assets, checksums, targets

ROOT = pathlib.Path(__file__).resolve().parents[2]
INSTALLER = ROOT / "scripts" / "install.sh"

CURL_STUB = """#!/bin/sh
output=""
url=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o) output="$2"; shift 2 ;;
        -*) shift ;;
        *) url="$1"; shift ;;
    esac
done
cp "$FIXTURE_DIR/${url##*/}" "$output"
"""


@unittest.skipIf(sys.platform == "win32", "install.sh is a POSIX installer")
class InstallShTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.base = pathlib.Path(self.temporary.name)
        self.fixtures = self.base / "fixtures"
        self.fixtures.mkdir()
        self.home = self.base / "home"
        self.home.mkdir()
        self.install = self.base / "install"
        self.target = targets.for_platform(platform.system(), platform.machine())
        self.asset = assets.name("9.9.9", self.target)
        self.archive = self.fixtures / self.asset
        self.write_archive()

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def write_archive(self) -> None:
        payload = self.base / "payload"
        binary = payload / "rune" / "bin"
        binary.mkdir(parents=True)
        (binary / "rune").write_bytes(b"native-binary\n")
        (binary / "rx").write_bytes(b"alias-binary\n")
        with tarfile.open(self.archive, "w:gz") as archive:
            archive.add(payload / "rune", arcname="rune")

    def write_checksum(self, digest: str) -> None:
        (self.fixtures / f"{self.asset}.sha256").write_text(
            checksums.line(digest, self.asset), encoding="utf-8"
        )

    def environment(self) -> dict[str, str]:
        stub_dir = self.base / "bin"
        stub_dir.mkdir(exist_ok=True)
        stub = stub_dir / "curl"
        stub.write_text(CURL_STUB, encoding="utf-8")
        stub.chmod(stub.stat().st_mode | stat.S_IXUSR)
        environment = os.environ.copy()
        environment.update(
            {
                "FIXTURE_DIR": str(self.fixtures),
                "HOME": str(self.home),
                "PATH": str(stub_dir) + os.pathsep + environment["PATH"],
                "RUNE_INSTALL_DIR": str(self.install),
                "RUNE_REPO": "https://example.invalid/rune",
                "RUNE_VERSION": "9.9.9",
            }
        )
        return environment

    def test_install_creates_the_binary(self) -> None:
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.write_checksum(digest)
        result = subprocess.run([str(INSTALLER)], env=self.environment(), capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_install_links_the_current_version(self) -> None:
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.write_checksum(digest)
        subprocess.run([str(INSTALLER)], env=self.environment(), capture_output=True, text=True, check=True)
        link = self.install / "bin" / "rune"
        self.assertTrue(link.is_symlink())

    def test_install_links_the_rx_alias(self) -> None:
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.write_checksum(digest)
        subprocess.run([str(INSTALLER)], env=self.environment(), capture_output=True, text=True, check=True)
        link = self.install / "bin" / "rx"
        self.assertTrue(link.is_symlink())

    def test_install_rejects_a_wrong_checksum(self) -> None:
        self.write_checksum("0" * 64)
        result = subprocess.run([str(INSTALLER)], env=self.environment(), capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)

    def test_install_adds_the_bin_directory_to_shell_profiles(self) -> None:
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.write_checksum(digest)
        subprocess.run([str(INSTALLER)], env=self.environment(), capture_output=True, text=True, check=True)
        line = f'export PATH="{self.install / "bin"}:$PATH"'
        contents = [(self.home / name).read_text(encoding="utf-8") for name in (".profile", ".bashrc", ".zshrc")]
        self.assertTrue(all(line in content for content in contents))

    def test_install_does_not_duplicate_the_path_line(self) -> None:
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.write_checksum(digest)
        environment = self.environment()
        subprocess.run([str(INSTALLER)], env=environment, capture_output=True, text=True, check=True)
        subprocess.run([str(INSTALLER)], env=environment, capture_output=True, text=True, check=True)
        line = f'export PATH="{self.install / "bin"}:$PATH"'
        content = (self.home / ".profile").read_text(encoding="utf-8")
        self.assertEqual(content.count(line), 1)

    def test_install_prints_the_activation_command(self) -> None:
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.write_checksum(digest)
        result = subprocess.run([str(INSTALLER)], env=self.environment(), capture_output=True, text=True, check=True)
        self.assertIn(f'source "{self.install / "env"}"', result.stdout)

    def test_install_skips_the_activation_command_when_the_bin_directory_is_on_path(self) -> None:
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        self.write_checksum(digest)
        environment = self.environment()
        environment["PATH"] = str(self.install / "bin") + os.pathsep + environment["PATH"]
        result = subprocess.run([str(INSTALLER)], env=environment, capture_output=True, text=True, check=True)
        self.assertNotIn("source ", result.stdout)


if __name__ == "__main__":
    unittest.main()
