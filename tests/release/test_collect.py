import pathlib
import tempfile
import unittest

from scripts.release import collect


class CollectTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.digest = "c" * 64
        (self.root / "asset.tar.gz.sha256").write_text(
            f"{self.digest}  asset.tar.gz\n", encoding="utf-8"
        )

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def test_load_reads_a_checksum_file(self) -> None:
        self.assertEqual(collect.load(self.root), {"asset.tar.gz": self.digest})

    def test_load_ignores_other_files(self) -> None:
        (self.root / "notes.txt").write_text("not a checksum\n", encoding="utf-8")
        self.assertEqual(collect.load(self.root), {"asset.tar.gz": self.digest})


if __name__ == "__main__":
    unittest.main()
