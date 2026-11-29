import unittest

from scripts.release import version


class VersionTest(unittest.TestCase):
    def test_bare_removes_the_tag_prefix(self) -> None:
        self.assertEqual(version.bare("v0.1.0"), "0.1.0")

    def test_bare_accepts_a_plain_version(self) -> None:
        self.assertEqual(version.bare("0.1.0"), "0.1.0")

    def test_bare_rejects_a_branch_name(self) -> None:
        with self.assertRaises(ValueError):
            version.bare("main")


if __name__ == "__main__":
    unittest.main()
