import hashlib
import io
import pathlib
import tarfile
import tempfile
import unittest

from scripts.release import debian

ROOT = pathlib.Path(__file__).resolve().parents[2]


class DebianTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.binaries = {"usr/bin/rune": b"native\n", "usr/bin/rx": b"alias\n"}

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def package(self) -> bytes:
        return debian.package("0.1.0", self.binaries)

    def test_control_has_the_package_name(self) -> None:
        self.assertIn("Package: rune", debian.control("0.1.0"))

    def test_control_has_the_version(self) -> None:
        self.assertIn("Version: 0.1.0", debian.control("0.1.0"))

    def test_control_has_the_architecture(self) -> None:
        self.assertIn("Architecture: amd64", debian.control("0.1.0"))

    def test_control_has_a_maintainer(self) -> None:
        self.assertIn("Maintainer: ", debian.control("0.1.0"))

    def test_package_is_an_ar_archive(self) -> None:
        self.assertTrue(self.package().startswith(b"!<arch>\n"))

    def test_package_has_the_three_debian_members(self) -> None:
        names = [name for name, _ in debian.ar_members(self.package())]
        self.assertEqual(names, ["debian-binary", "control.tar.gz", "data.tar.gz"])

    def test_package_data_contains_both_executables(self) -> None:
        members = dict(debian.ar_members(self.package()))
        with tarfile.open(fileobj=io.BytesIO(members["data.tar.gz"]), mode="r:gz") as data:
            names = data.getnames()
        self.assertIn("./usr/bin/rune", names)
        self.assertIn("./usr/bin/rx", names)

    def test_package_control_is_a_gzip_tar(self) -> None:
        members = dict(debian.ar_members(self.package()))
        with tarfile.open(fileobj=io.BytesIO(members["control.tar.gz"]), mode="r:gz") as control:
            self.assertIn("./control", control.getnames())

    def test_package_is_deterministic(self) -> None:
        self.assertEqual(self.package(), self.package())

    def test_binary_searches_the_debian_runtime_library(self) -> None:
        build_script = (ROOT / "build.rs").read_text(encoding="utf-8")
        self.assertIn("{origin}/../lib/rune/runtime/lib", build_script)

    def test_build_deb_from_a_release_archive(self) -> None:
        payload = self.root / "payload"
        binary = payload / "rune" / "bin"
        binary.mkdir(parents=True)
        (binary / "rune").write_bytes(b"native\n")
        (binary / "rx").write_bytes(b"alias\n")
        archive = self.root / "rune-0.1.0-linux-x86_64.tar.gz"
        with tarfile.open(archive, "w:gz") as contents:
            contents.add(payload / "rune", arcname="rune")
        result = debian.build_deb(archive, self.root / "dist")
        self.assertEqual(result.name, "rune-0.1.0-linux-x86_64.deb")

    def test_build_deb_writes_a_checksum(self) -> None:
        result = debian.build_deb(self.archive(), self.root / "dist")
        checksum = debian.write_checksum(result)
        digest = hashlib.sha256(result.read_bytes()).hexdigest()
        self.assertIn(digest, checksum.read_text(encoding="utf-8"))

    def archive(self) -> pathlib.Path:
        payload = self.root / "other"
        binary = payload / "rune" / "bin"
        binary.mkdir(parents=True)
        (binary / "rune").write_bytes(b"native\n")
        (binary / "rx").write_bytes(b"alias\n")
        archive = self.root / "rune-0.1.0-linux-x86_64.tar.gz"
        with tarfile.open(archive, "w:gz") as contents:
            contents.add(payload / "rune", arcname="rune")
        return archive


if __name__ == "__main__":
    unittest.main()
