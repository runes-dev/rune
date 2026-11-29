import unittest

from scripts.release import targets


class TargetsTest(unittest.TestCase):
    def test_targets_have_four_entries(self) -> None:
        self.assertEqual(len(targets.all()), 4)

    def test_target_by_triple_finds_windows(self) -> None:
        target = targets.by_triple("x86_64-pc-windows-msvc")
        self.assertEqual(target.os, "windows")

    def test_target_for_maps_linux_x86_64(self) -> None:
        target = targets.for_platform("Linux", "x86_64")
        self.assertEqual(target.triple, "x86_64-unknown-linux-gnu")

    def test_target_for_maps_darwin_arm64(self) -> None:
        target = targets.for_platform("Darwin", "arm64")
        self.assertEqual(target.triple, "aarch64-apple-darwin")

    def test_target_for_maps_windows_amd64(self) -> None:
        target = targets.for_platform("Windows", "AMD64")
        self.assertEqual(target.triple, "x86_64-pc-windows-msvc")

    def test_target_for_rejects_windows_arm64(self) -> None:
        with self.assertRaises(ValueError):
            targets.for_platform("Windows", "arm64")

    def test_target_for_rejects_unknown_system(self) -> None:
        with self.assertRaises(ValueError):
            targets.for_platform("Plan9", "x86_64")

    def test_target_for_rejects_unknown_architecture(self) -> None:
        with self.assertRaises(ValueError):
            targets.for_platform("Linux", "riscv64")


if __name__ == "__main__":
    unittest.main()
