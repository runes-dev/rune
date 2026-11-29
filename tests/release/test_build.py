import pathlib
import unittest

from scripts.release import build, targets


class BuildTest(unittest.TestCase):
    def test_command(self) -> None:
        target = targets.by_triple("x86_64-unknown-linux-gnu")
        self.assertEqual(
            build.command(target),
            ["cargo", "build", "--release", "--target", "x86_64-unknown-linux-gnu"],
        )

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
