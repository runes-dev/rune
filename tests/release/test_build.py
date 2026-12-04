import pathlib
import unittest
from unittest import mock

from scripts.release import build, targets


class BuildTest(unittest.TestCase):
    def test_command(self) -> None:
        target = targets.by_triple("x86_64-unknown-linux-gnu")
        self.assertEqual(
            build.command(target),
            [
                "cargo",
                "build",
                "--release",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--features",
                "python-bridge",
            ],
        )

    def test_environment_points_pyo3_at_the_runtime(self) -> None:
        target = targets.by_triple("x86_64-unknown-linux-gnu")
        runtime_dir = pathlib.Path("/cache")
        with mock.patch.object(build.runtime, "ensure", return_value=runtime_dir):
            environment = build.environment("/project", target)
        self.assertEqual(environment, {"PYO3_PYTHON": str(runtime_dir / "bin" / "python3")})

    def test_environment_points_pyo3_at_python_exe_on_windows(self) -> None:
        target = targets.by_triple("x86_64-pc-windows-msvc")
        runtime_dir = pathlib.Path("C:/cache")
        with mock.patch.object(build.runtime, "ensure", return_value=runtime_dir):
            environment = build.environment("C:/project", target)
        self.assertEqual(environment, {"PYO3_PYTHON": str(runtime_dir / "python.exe")})

    def test_binary_path_on_linux(self) -> None:
        target = targets.by_triple("x86_64-unknown-linux-gnu")
        self.assertEqual(
            build.binary_path("/project", target),
            pathlib.Path("/project/target/x86_64-unknown-linux-gnu/release/rune"),
        )

    def test_binary_path_on_windows(self) -> None:
        target = targets.by_triple("x86_64-pc-windows-msvc")
        self.assertTrue(str(build.binary_path("/project", target)).endswith("rune.exe"))

    def test_stage_layout(self) -> None:
        target = targets.by_triple("x86_64-unknown-linux-gnu")
        self.assertEqual(build.stage_binary_name(target), "bin/rune")

    def test_alias_path_on_linux(self) -> None:
        target = targets.by_triple("x86_64-unknown-linux-gnu")
        self.assertEqual(
            build.alias_path("/project", target),
            pathlib.Path("/project/target/x86_64-unknown-linux-gnu/release/rx"),
        )

    def test_alias_path_on_windows(self) -> None:
        target = targets.by_triple("x86_64-pc-windows-msvc")
        self.assertTrue(str(build.alias_path("/project", target)).endswith("rx.exe"))


if __name__ == "__main__":
    unittest.main()
