import unittest

from scripts.release import assets, targets


class AssetsTest(unittest.TestCase):
    def setUp(self) -> None:
        self.target = targets.by_triple("x86_64-unknown-linux-gnu")

    def test_asset_name(self) -> None:
        self.assertEqual(
            assets.name("0.1.0", self.target),
            "rune-0.1.0-linux-x86_64.tar.gz",
        )

    def test_checksum_name(self) -> None:
        self.assertEqual(
            assets.checksum_name("0.1.0", self.target),
            "rune-0.1.0-linux-x86_64.tar.gz.sha256",
        )

    def test_release_url(self) -> None:
        self.assertEqual(
            assets.release_url("https://github.com/runes-dev/rune", "0.1.0", "asset.tar.gz"),
            "https://github.com/runes-dev/rune/releases/download/v0.1.0/asset.tar.gz",
        )

    def test_asset_name_uses_zip_on_windows(self) -> None:
        target = targets.by_triple("x86_64-pc-windows-msvc")
        self.assertTrue(assets.name("0.1.0", target).endswith(".zip"))


if __name__ == "__main__":
    unittest.main()
