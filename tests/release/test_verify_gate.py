import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
VERIFY = ROOT / "scripts" / "verify.py"


class VerifyGateTest(unittest.TestCase):
    def setUp(self) -> None:
        self.text = VERIFY.read_text(encoding="utf-8")

    def test_uses_the_running_interpreter(self) -> None:
        self.assertIn("sys.executable", self.text)

    def test_does_not_require_python3(self) -> None:
        self.assertNotIn('"python3"', self.text)

    def test_character_check_covers_the_hooks(self) -> None:
        self.assertIn('name.startswith(".githooks/")', self.text)


if __name__ == "__main__":
    unittest.main()
