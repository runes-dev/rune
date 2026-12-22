import hashlib
import io
import pathlib
import tarfile
import tempfile
import unittest

from scripts.release import debian

ROOT = pathlib.Path(__file__).resolve().parents[2]
RUNTIME = "usr/lib/rune/runtime"


class DebianTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.binaries = {"usr/bin/rune": b"native\n", "usr/bin/rx": b"alias\n"}

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def package(self) -> bytes:
        return debian.package("0.1.0", self.binaries)

    def runtime(self) -> dict[str, debian.Entry]:
        return {
            f"{RUNTIME}/bin/python3": debian.Entry(0o777, link="python3.14"),
            f"{RUNTIME}/bin/python3.14": debian.Entry(0o755, b"python\n"),
            f"{RUNTIME}/lib/libpython3.14.so.1.0": debian.Entry(0o755, b"library\n"),
            f"{RUNTIME}/lib/python3.14/os.py": debian.Entry(0o644, b"stdlib\n"),
        }

    def members(self, data: bytes) -> dict[str, tarfile.TarInfo]:
        payload = dict(debian.ar_members(data))["data.tar.gz"]
        with tarfile.open(fileobj=io.BytesIO(payload), mode="r:gz") as contents:
            return {member.name: member for member in contents.getmembers()}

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
        names = self.members(self.package())
        self.assertIn("./usr/bin/rune", names)
        self.assertIn("./usr/bin/rx", names)

    def test_package_control_is_a_gzip_tar(self) -> None:
        members = dict(debian.ar_members(self.package()))
        with tarfile.open(fileobj=io.BytesIO(members["control.tar.gz"]), mode="r:gz") as control:
            self.assertIn("./control", control.getnames())

    def test_package_is_deterministic(self) -> None:
        self.assertEqual(self.package(), self.package())

    def test_package_data_contains_the_runtime(self) -> None:
        package = debian.package("0.1.0", self.binaries, self.runtime())
        self.assertIn(f"./{RUNTIME}/bin/python3.14", self.members(package))

    def test_package_data_contains_parent_directories(self) -> None:
        members = self.members(self.package())
        self.assertTrue(members["./usr"].isdir())
        self.assertTrue(members["./usr/bin"].isdir())

    def test_package_data_contains_runtime_directories(self) -> None:
        members = self.members(debian.package("0.1.0", self.binaries, self.runtime()))
        self.assertTrue(members[f"./{RUNTIME}"].isdir())
        self.assertTrue(members[f"./{RUNTIME}/bin"].isdir())

    def test_package_marks_the_runtime_interpreter_executable(self) -> None:
        package = debian.package("0.1.0", self.binaries, self.runtime())
        self.assertEqual(self.members(package)[f"./{RUNTIME}/bin/python3.14"].mode, 0o755)

    def test_package_marks_a_runtime_library_executable(self) -> None:
        package = debian.package("0.1.0", self.binaries, self.runtime())
        self.assertEqual(
            self.members(package)[f"./{RUNTIME}/lib/libpython3.14.so.1.0"].mode, 0o755
        )

    def test_package_marks_a_standard_library_file_readable(self) -> None:
        package = debian.package("0.1.0", self.binaries, self.runtime())
        self.assertEqual(self.members(package)[f"./{RUNTIME}/lib/python3.14/os.py"].mode, 0o644)

    def test_package_keeps_the_runtime_interpreter_symlink(self) -> None:
        package = debian.package("0.1.0", self.binaries, self.runtime())
        self.assertEqual(self.members(package)[f"./{RUNTIME}/bin/python3"].linkname, "python3.14")

    def test_package_with_a_runtime_is_deterministic(self) -> None:
        first = debian.package("0.1.0", self.binaries, self.runtime())
        second = debian.package("0.1.0", self.binaries, self.runtime())
        self.assertEqual(first, second)

    def test_binary_searches_the_debian_runtime_library(self) -> None:
        build_script = (ROOT / "build.rs").read_text(encoding="utf-8")
        self.assertIn("{origin}/../lib/rune/runtime/lib", build_script)

    def test_build_deb_from_a_release_archive(self) -> None:
        result = debian.build_deb(self.archive(), self.root / "dist")
        self.assertEqual(result.name, "rune-0.1.0-linux-x86_64.deb")

    def test_build_deb_embeds_the_runtime(self) -> None:
        result = debian.build_deb(self.archive(), self.root / "dist")
        self.assertIn(f"./{RUNTIME}/bin/python3.14", self.members(result.read_bytes()))

    def test_build_deb_rejects_an_archive_without_the_runtime(self) -> None:
        with self.assertRaises(ValueError):
            debian.build_deb(self.archive(runtime=False), self.root / "dist")

    def test_build_deb_writes_a_checksum(self) -> None:
        result = debian.build_deb(self.archive(), self.root / "dist")
        checksum = debian.write_checksum(result)
        digest = hashlib.sha256(result.read_bytes()).hexdigest()
        self.assertIn(digest, checksum.read_text(encoding="utf-8"))

    def test_extract_binaries_ignores_the_runtime_interpreter(self) -> None:
        self.assertEqual(
            set(debian.extract_binaries(self.archive())), {"usr/bin/rune", "usr/bin/rx"}
        )

    def test_extract_runtime_maps_the_archive_tree(self) -> None:
        self.assertEqual(set(debian.extract_runtime(self.archive())), set(self.runtime()))

    def test_extract_runtime_keeps_the_interpreter_symlink(self) -> None:
        runtime = debian.extract_runtime(self.archive())
        self.assertEqual(runtime[f"{RUNTIME}/bin/python3"].link, "python3.14")

    def archive(self, runtime: bool = True) -> pathlib.Path:
        return release_archive(self.root, runtime)


def release_archive(root: pathlib.Path, runtime: bool = True) -> pathlib.Path:
    payload = root / "payload"
    binary = payload / "rune" / "bin"
    binary.mkdir(parents=True)
    (binary / "rune").write_bytes(b"native\n")
    (binary / "rx").write_bytes(b"alias\n")
    if runtime:
        tree = payload / "rune" / "runtime"
        (tree / "bin").mkdir(parents=True)
        (tree / "bin" / "python3.14").write_bytes(b"python\n")
        (tree / "lib" / "python3.14").mkdir(parents=True)
        (tree / "lib" / "libpython3.14.so.1.0").write_bytes(b"library\n")
        (tree / "lib" / "python3.14" / "os.py").write_bytes(b"stdlib\n")
    archive = root / "rune-0.1.0-linux-x86_64.tar.gz"
    with tarfile.open(archive, "w:gz") as contents:
        contents.add(payload / "rune", arcname="rune")
        if runtime:
            link = tarfile.TarInfo("rune/runtime/bin/python3")
            link.type = tarfile.SYMTYPE
            link.linkname = "python3.14"
            link.mode = 0o755
            contents.addfile(link)
    return archive


if __name__ == "__main__":
    unittest.main()
