import hashlib
import pathlib
import tarfile
import tempfile
import unittest
import zipfile

from scripts.release import build, package, targets


class PackageTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        (self.root / "README.md").write_text("rune readme\n", encoding="utf-8")
        (self.root / "LICENSE").write_text("MIT\n", encoding="utf-8")
        self.target = targets.by_triple("x86_64-unknown-linux-gnu")
        binary = build_binary(self.root, self.target)
        binary.write_bytes(b"native-binary")
        build.alias_path(self.root, self.target).write_bytes(b"alias-binary")

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def test_build_creates_an_archive(self) -> None:
        archive = package.build_archive(self.root, "0.1.0", self.target, self.root / "dist")
        self.assertTrue(archive.is_file())

    def test_archive_contains_the_binary(self) -> None:
        archive = package.build_archive(self.root, "0.1.0", self.target, self.root / "dist")
        with tarfile.open(archive) as contents:
            names = contents.getnames()
        self.assertIn("rune/bin/rune", names)

    def test_archive_contains_the_license(self) -> None:
        archive = package.build_archive(self.root, "0.1.0", self.target, self.root / "dist")
        with tarfile.open(archive) as contents:
            names = contents.getnames()
        self.assertIn("rune/LICENSE", names)

    def test_checksum_file_matches_the_archive(self) -> None:
        archive = package.build_archive(self.root, "0.1.0", self.target, self.root / "dist")
        checksum_file = package.write_checksum(archive)
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        self.assertEqual(checksum_file.read_text(encoding="utf-8"), f"{digest}  {archive.name}\n")

    def test_archive_contains_the_rx_alias(self) -> None:
        archive = package.build_archive(self.root, "0.1.0", self.target, self.root / "dist")
        with tarfile.open(archive) as contents:
            names = contents.getnames()
        self.assertIn("rune/bin/rx", names)

    def test_windows_archive_is_a_zip(self) -> None:
        target = targets.by_triple("x86_64-pc-windows-msvc")
        build_binary(self.root, target).write_bytes(b"native-binary")
        build.alias_path(self.root, target).write_bytes(b"alias-binary")
        archive = package.build_archive(self.root, "0.1.0", target, self.root / "dist-zip")
        self.assertTrue(zipfile.is_zipfile(archive))

    def test_zip_entries_use_forward_slashes(self) -> None:
        target = targets.by_triple("x86_64-pc-windows-msvc")
        build_binary(self.root, target).write_bytes(b"native-binary")
        build.alias_path(self.root, target).write_bytes(b"alias-binary")
        archive = package.build_archive(self.root, "0.1.0", target, self.root / "dist-zip")
        with zipfile.ZipFile(archive) as contents:
            names = contents.namelist()
        self.assertIn("rune/bin/rune.exe", names)
        self.assertNotIn("rune/bin\\rune.exe", names)

    def test_zip_contains_the_rx_alias(self) -> None:
        target = targets.by_triple("x86_64-pc-windows-msvc")
        build_binary(self.root, target).write_bytes(b"native-binary")
        build.alias_path(self.root, target).write_bytes(b"alias-binary")
        archive = package.build_archive(self.root, "0.1.0", target, self.root / "dist-zip")
        with zipfile.ZipFile(archive) as contents:
            names = contents.namelist()
        self.assertIn("rune/bin/rx.exe", names)

    def test_build_rejects_a_missing_binary(self) -> None:
        from scripts.release import build

        build.binary_path(self.root, self.target).unlink()
        with self.assertRaises(FileNotFoundError):
            package.build_archive(self.root, "0.1.0", self.target, self.root / "dist")


def build_binary(root: pathlib.Path, target: object) -> pathlib.Path:
    from scripts.release import build

    path = build.binary_path(root, target)
    path.parent.mkdir(parents=True, exist_ok=True)
    return path


if __name__ == "__main__":
    unittest.main()
