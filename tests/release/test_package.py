import hashlib
import pathlib
import tarfile
import tempfile
import unittest
import zipfile
from unittest import mock

from scripts.release import build, package, runtime, targets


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

    def runtime_tree(self, target: targets.Target) -> pathlib.Path:
        directory = self.root / "runtime" / target.triple
        executable = directory / runtime.python_path(target)
        executable.parent.mkdir(parents=True, exist_ok=True)
        executable.write_bytes(b"python-binary")
        (directory / "lib" / "python3.14").mkdir(parents=True)
        (directory / "lib" / "python3.14/os.py").write_bytes(b"stdlib")
        if target.os == "windows":
            for name in ("python3.dll", "python314.dll", "vcruntime140.dll"):
                (directory / name).write_bytes(b"library")
        return directory

    def package_archive(
        self, target: targets.Target | None = None, out_dir: str = "dist"
    ) -> pathlib.Path:
        target = target or self.target
        return package.build_archive(
            self.root,
            "0.1.0",
            target,
            self.root / out_dir,
            runtime_dir=self.runtime_tree(target),
        )

    def test_build_creates_an_archive(self) -> None:
        archive = self.package_archive()
        self.assertTrue(archive.is_file())

    def test_archive_contains_the_binary(self) -> None:
        with tarfile.open(self.package_archive()) as contents:
            names = contents.getnames()
        self.assertIn("rune/bin/rune", names)

    def test_archive_contains_the_license(self) -> None:
        with tarfile.open(self.package_archive()) as contents:
            names = contents.getnames()
        self.assertIn("rune/LICENSE", names)

    def test_checksum_file_matches_the_archive(self) -> None:
        archive = self.package_archive()
        checksum_file = package.write_checksum(archive)
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        self.assertEqual(checksum_file.read_text(encoding="utf-8"), f"{digest}  {archive.name}\n")

    def test_archive_contains_the_rx_alias(self) -> None:
        with tarfile.open(self.package_archive()) as contents:
            names = contents.getnames()
        self.assertIn("rune/bin/rx", names)

    def test_archive_contains_the_runtime(self) -> None:
        with tarfile.open(self.package_archive()) as contents:
            names = contents.getnames()
        self.assertIn("rune/runtime/bin/python3", names)
        self.assertIn("rune/runtime/lib/python3.14/os.py", names)

    def test_windows_archive_is_a_zip(self) -> None:
        archive = self.package_archive(windows_target(self.root), "dist-zip")
        self.assertTrue(zipfile.is_zipfile(archive))

    def test_zip_entries_use_forward_slashes(self) -> None:
        archive = self.package_archive(windows_target(self.root), "dist-zip")
        with zipfile.ZipFile(archive) as contents:
            names = contents.namelist()
        self.assertIn("rune/bin/rune.exe", names)
        self.assertNotIn("rune/bin\\rune.exe", names)

    def test_zip_contains_the_rx_alias(self) -> None:
        archive = self.package_archive(windows_target(self.root), "dist-zip")
        with zipfile.ZipFile(archive) as contents:
            names = contents.namelist()
        self.assertIn("rune/bin/rx.exe", names)

    def test_zip_contains_the_runtime(self) -> None:
        archive = self.package_archive(windows_target(self.root), "dist-zip")
        with zipfile.ZipFile(archive) as contents:
            names = contents.namelist()
        self.assertIn("rune/runtime/python.exe", names)

    def test_zip_puts_the_python_libraries_next_to_the_binary(self) -> None:
        archive = self.package_archive(windows_target(self.root), "dist-zip")
        with zipfile.ZipFile(archive) as contents:
            names = contents.namelist()
        self.assertIn("rune/bin/python314.dll", names)

    def test_build_rejects_a_missing_binary(self) -> None:
        build.binary_path(self.root, self.target).unlink()
        with self.assertRaises(FileNotFoundError):
            self.package_archive()

    def test_build_rejects_a_missing_runtime(self) -> None:
        with self.assertRaises(FileNotFoundError):
            package.build_archive(
                self.root,
                "0.1.0",
                self.target,
                self.root / "dist",
                runtime_dir=self.root / "missing-runtime",
            )

    def test_build_fetches_the_runtime_without_an_injected_tree(self) -> None:
        staged = self.runtime_tree(self.target)
        with mock.patch.object(package.runtime, "ensure", return_value=staged) as ensure:
            package.build_archive(self.root, "0.1.0", self.target, self.root / "dist")
        ensure.assert_called_once_with(self.root, self.target)


def windows_target(root: pathlib.Path) -> targets.Target:
    target = targets.by_triple("x86_64-pc-windows-msvc")
    build_binary(root, target).write_bytes(b"native-binary")
    build.alias_path(root, target).write_bytes(b"alias-binary")
    return target


def build_binary(root: pathlib.Path, target: object) -> pathlib.Path:
    path = build.binary_path(root, target)
    path.parent.mkdir(parents=True, exist_ok=True)
    return path


if __name__ == "__main__":
    unittest.main()
