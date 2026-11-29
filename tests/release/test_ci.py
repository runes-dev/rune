import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
CI = ROOT / ".github" / "workflows" / "ci.yml"


class CiTest(unittest.TestCase):
    def setUp(self) -> None:
        self.text = CI.read_text(encoding="utf-8")

    def test_runs_on_linux(self) -> None:
        self.assertIn("ubuntu-latest", self.text)

    def test_runs_on_macos(self) -> None:
        self.assertIn("macos-latest", self.text)

    def test_runs_on_windows(self) -> None:
        self.assertIn("windows-latest", self.text)

    def test_sets_up_python(self) -> None:
        self.assertIn("actions/setup-python", self.text)


if __name__ == "__main__":
    unittest.main()
