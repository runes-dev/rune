import contextlib
import io
import unittest

from scripts import compat


class ClassifyTest(unittest.TestCase):
    def test_classifies_a_success(self) -> None:
        self.assertEqual(compat.classify(0, ""), "ok")

    def test_classifies_a_panic_before_the_exit_code(self) -> None:
        self.assertEqual(
            compat.classify(101, "thread 'main' panicked at src/interp.rs"), "panic"
        )

    def test_classifies_a_signal(self) -> None:
        self.assertEqual(compat.classify(-11, ""), "signal11")

    def test_classifies_a_unittest_failure(self) -> None:
        self.assertEqual(compat.classify(1, "FAILED (errors=1)"), "fail")

    def test_classifies_another_exit_code(self) -> None:
        self.assertEqual(compat.classify(2, ""), "exit2")


class ReportTest(unittest.TestCase):
    def classify_quietly(self, rows):
        with contextlib.redirect_stdout(io.StringIO()):
            return compat.report(rows)

    def test_matches_cpython_outcomes(self) -> None:
        self.assertEqual(self.classify_quietly([("test_a", "ok", "ok")]), 0)

    def test_fails_on_a_regression(self) -> None:
        self.assertEqual(self.classify_quietly([("test_a", "ok", "panic")]), 1)

    def test_accepts_a_listed_expected_difference(self) -> None:
        original = dict(compat.EXPECTED_DIFFERENCES)
        compat.EXPECTED_DIFFERENCES["test_a"] = "fail"
        try:
            self.assertEqual(self.classify_quietly([("test_a", "ok", "fail")]), 0)
        finally:
            compat.EXPECTED_DIFFERENCES.clear()
            compat.EXPECTED_DIFFERENCES.update(original)

    def test_fails_when_an_expected_difference_heals(self) -> None:
        original = dict(compat.EXPECTED_DIFFERENCES)
        compat.EXPECTED_DIFFERENCES["test_a"] = "fail"
        try:
            self.assertEqual(self.classify_quietly([("test_a", "ok", "ok")]), 1)
        finally:
            compat.EXPECTED_DIFFERENCES.clear()
            compat.EXPECTED_DIFFERENCES.update(original)


if __name__ == "__main__":
    unittest.main()
