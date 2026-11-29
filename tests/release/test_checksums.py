import unittest

from scripts.release import checksums


class ChecksumsTest(unittest.TestCase):
    def test_digest(self) -> None:
        expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        self.assertEqual(checksums.digest(b"abc"), expected)

    def test_line_uses_two_spaces(self) -> None:
        digest = "a" * 64
        self.assertEqual(checksums.line(digest, "asset.tar.gz"), f"{digest}  asset.tar.gz")

    def test_line_rejects_a_short_digest(self) -> None:
        with self.assertRaises(ValueError):
            checksums.line("abc", "asset.tar.gz")

    def test_parse_reads_one_line(self) -> None:
        digest = "a" * 64
        parsed = checksums.parse(f"{digest}  asset.tar.gz\n")
        self.assertEqual(parsed, {"asset.tar.gz": digest})

    def test_parse_ignores_blank_lines(self) -> None:
        digest = "a" * 64
        parsed = checksums.parse(f"\n{digest}  asset.tar.gz\n\n")
        self.assertEqual(parsed, {"asset.tar.gz": digest})

    def test_parse_rejects_a_single_space(self) -> None:
        with self.assertRaises(ValueError):
            checksums.parse(f"{'a' * 64} asset.tar.gz\n")

    def test_verify_accepts_a_matching_digest(self) -> None:
        self.assertTrue(checksums.verify(b"abc", checksums.digest(b"abc")))

    def test_verify_rejects_a_different_digest(self) -> None:
        self.assertFalse(checksums.verify(b"abc", "0" * 64))


if __name__ == "__main__":
    unittest.main()
