import pathlib
import unittest

from scripts import verify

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

    def test_runs_the_source_structure_checks(self) -> None:
        self.assertIn("check_source_layout()", self.text)
        self.assertIn("check_source_size()", self.text)
        self.assertIn("check_helper_boundaries()", self.text)


class SourceLayoutGateTest(unittest.TestCase):
    def test_accepts_nested_source_files(self) -> None:
        names = ["lib.rs", "main.rs", "rx.rs", "helpers/cache/python.rs", "engine/native/ir.rs"]
        self.assertEqual(verify.flat_source_files(names), [])

    def test_rejects_a_flat_source_file(self) -> None:
        names = ["lib.rs", "helpers.rs", "helpers/cache/python.rs"]
        self.assertEqual(verify.flat_source_files(names), ["helpers.rs"])

    def test_rejects_a_single_level_directory(self) -> None:
        self.assertEqual(verify.flat_source_files(["helpers/cache.rs"]), ["helpers/cache.rs"])

    def test_accepts_a_file_at_the_line_limit(self) -> None:
        sources = {"engine/interp/value.rs": "\n" * 1000}
        self.assertEqual(verify.oversized_source_files(sources, 1000), [])

    def test_rejects_a_file_over_the_line_limit(self) -> None:
        sources = {"engine/interp/value.rs": "\n" * 1001}
        self.assertEqual(
            verify.oversized_source_files(sources, 1000), ["engine/interp/value.rs"]
        )

    def test_accepts_a_helper_using_std_and_helpers(self) -> None:
        sources = {"helpers/cache/python.rs": "use std::path::PathBuf;\nuse crate::helpers::cache::user_cache_dir;\n"}
        self.assertEqual(verify.leaking_helper_files(sources), [])

    def test_rejects_a_helper_importing_a_domain(self) -> None:
        sources = {"helpers/paths/mod.rs": "use crate::project::manifest::load_scripts;\n"}
        self.assertEqual(verify.leaking_helper_files(sources), ["helpers/paths/mod.rs"])


if __name__ == "__main__":
    unittest.main()
