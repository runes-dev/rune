import hashlib
import io
import pathlib
import tarfile
import tempfile
import unittest
from unittest import mock

from scripts.release import runtime, targets

LINUX = targets.by_triple("x86_64-unknown-linux-gnu")
WINDOWS = targets.by_triple("x86_64-pc-windows-msvc")


def write_archive(path: pathlib.Path, members: dict[str, bytes]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(path, "w:gz") as contents:
        for name, payload in members.items():
            info = tarfile.TarInfo(name)
            info.size = len(payload)
            info.mode = 0o755
            contents.addfile(info, io.BytesIO(payload))


class RuntimeTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.mirror = self.root / "mirror"
        self.release = self.mirror / runtime.RELEASE
        self.release.mkdir(parents=True)

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def publish(self, asset: str, members: dict[str, bytes]) -> str:
        archive = self.release / asset
        write_archive(archive, members)
        return hashlib.sha256(archive.read_bytes()).hexdigest()

    def bundle(self, digest: str, asset: str = "fake-runtime.tar.gz") -> runtime.Bundle:
        return runtime.Bundle(target=LINUX, asset=asset, digest=digest)

    def test_pins_the_four_release_targets(self) -> None:
        self.assertEqual(set(runtime.BUNDLES), {target.triple for target in targets.all()})

    def test_assets_name_the_pinned_release(self) -> None:
        for bundle in runtime.BUNDLES.values():
            self.assertTrue(bundle.asset.startswith(f"cpython-{runtime.VERSION}+{runtime.RELEASE}-"))
            self.assertTrue(bundle.asset.endswith("-install_only_stripped.tar.gz"))

    def test_digests_are_sha256(self) -> None:
        for bundle in runtime.BUNDLES.values():
            self.assertEqual(len(bundle.digest), 64)
            self.assertTrue(all(character in "0123456789abcdef" for character in bundle.digest))

    def test_url_names_the_release_tag_and_asset(self) -> None:
        self.assertEqual(
            runtime.url("runtime.tar.gz", "https://example.test/runtimes"),
            f"https://example.test/runtimes/{runtime.RELEASE}/runtime.tar.gz",
        )

    def test_python_path_uses_bin_python3_on_unix(self) -> None:
        self.assertEqual(runtime.python_path(LINUX), pathlib.Path("bin/python3"))

    def test_python_path_uses_python_exe_on_windows(self) -> None:
        self.assertEqual(runtime.python_path(WINDOWS), pathlib.Path("python.exe"))

    def test_loader_libraries_are_the_windows_shared_objects(self) -> None:
        directory = self.root / "runtime"
        directory.mkdir()
        for name in ("python3.dll", "python314.dll", "python.exe", "notes.txt"):
            (directory / name).write_bytes(b"payload")
        self.assertEqual(
            runtime.loader_libraries(directory, WINDOWS),
            [directory / "python3.dll", directory / "python314.dll"],
        )

    def test_loader_libraries_are_empty_on_unix(self) -> None:
        self.assertEqual(runtime.loader_libraries(self.root, LINUX), [])


    def test_install_verifies_and_extracts_the_runtime(self) -> None:
        digest = self.publish(
            "fake-runtime.tar.gz", {"python/bin/python3": b"python-binary"}
        )
        destination = self.root / "installed"
        runtime.install(self.bundle(digest), self.mirror.as_uri(), destination)
        self.assertEqual((destination / "bin/python3").read_bytes(), b"python-binary")

    def test_install_rejects_a_corrupted_archive(self) -> None:
        self.publish("fake-runtime.tar.gz", {"python/bin/python3": b"python-binary"})
        destination = self.root / "installed"
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            runtime.install(self.bundle("0" * 64), self.mirror.as_uri(), destination)
        self.assertFalse(destination.exists())

    def test_install_rejects_an_archive_without_the_python_directory(self) -> None:
        digest = self.publish("fake-runtime.tar.gz", {"other/file": b"payload"})
        with self.assertRaisesRegex(ValueError, "python directory"):
            runtime.install(self.bundle(digest), self.mirror.as_uri(), self.root / "installed")

    def test_install_replaces_an_installed_runtime(self) -> None:
        digest = self.publish(
            "fake-runtime.tar.gz", {"python/bin/python3": b"new-binary"}
        )
        destination = self.root / "installed"
        (destination / "bin").mkdir(parents=True)
        (destination / "bin/python3").write_bytes(b"old-binary")
        runtime.install(self.bundle(digest), self.mirror.as_uri(), destination)
        self.assertEqual((destination / "bin/python3").read_bytes(), b"new-binary")

    def test_ensure_reuses_an_installed_runtime(self) -> None:
        directory = runtime.cache_dir(self.root, LINUX)
        (directory / "bin").mkdir(parents=True)
        (directory / "bin/python3").write_bytes(b"python-binary")
        (directory / runtime.MARKER).write_text(runtime.VERSION + "\n", encoding="utf-8")
        result = runtime.ensure(self.root, LINUX, base_url="file:///nonexistent")
        self.assertEqual(result, directory)

    def test_ensure_installs_into_the_target_cache(self) -> None:
        digest = self.publish(
            "fake-runtime.tar.gz", {"python/bin/python3": b"python-binary"}
        )
        bundle = self.bundle(digest)
        with mock.patch.dict(runtime.BUNDLES, {LINUX.triple: bundle}):
            result = runtime.ensure(self.root, LINUX, base_url=self.mirror.as_uri())
        self.assertEqual(result, runtime.cache_dir(self.root, LINUX))
        self.assertTrue((result / "bin/python3").is_file())

    def test_stage_copies_the_runtime_tree(self) -> None:
        source = self.root / "source"
        (source / "bin").mkdir(parents=True)
        (source / "bin/python3").write_bytes(b"python-binary")
        destination = self.root / "stage" / "runtime"
        runtime.stage(source, destination, LINUX)
        self.assertEqual((destination / "bin/python3").read_bytes(), b"python-binary")

    def test_stage_rejects_a_source_without_the_executable(self) -> None:
        source = self.root / "source"
        source.mkdir()
        with self.assertRaises(FileNotFoundError):
            runtime.stage(source, self.root / "stage" / "runtime", LINUX)


if __name__ == "__main__":
    unittest.main()
