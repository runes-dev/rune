import pathlib
import stat
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
HOOKS = ROOT / ".githooks"
WORKFLOW = ROOT / ".github" / "workflows" / "autofix.yml"


class HookTest(unittest.TestCase):
    def test_pre_commit_hook_exists(self) -> None:
        self.assertTrue((HOOKS / "pre-commit").is_file())

    def test_pre_commit_hook_is_executable(self) -> None:
        mode = (HOOKS / "pre-commit").stat().st_mode
        self.assertTrue(mode & stat.S_IXUSR)

    def test_pre_commit_hook_formats_rust(self) -> None:
        text = (HOOKS / "pre-commit").read_text(encoding="utf-8")
        self.assertIn("cargo fmt --all", text)

    def test_pre_push_hook_exists(self) -> None:
        self.assertTrue((HOOKS / "pre-push").is_file())

    def test_pre_push_hook_is_executable(self) -> None:
        mode = (HOOKS / "pre-push").stat().st_mode
        self.assertTrue(mode & stat.S_IXUSR)

    def test_pre_push_hook_runs_the_full_gate(self) -> None:
        text = (HOOKS / "pre-push").read_text(encoding="utf-8")
        self.assertIn("python3 scripts/verify.py", text)


class AutofixWorkflowTest(unittest.TestCase):
    def setUp(self) -> None:
        self.text = WORKFLOW.read_text(encoding="utf-8")

    def test_workflow_runs_on_pull_requests(self) -> None:
        self.assertIn("pull_request:", self.text)

    def test_workflow_formats_rust(self) -> None:
        self.assertIn("cargo fmt --all", self.text)

    def test_workflow_commits_formatting(self) -> None:
        self.assertIn('git commit -m "chore: apply cargo fmt"', self.text)


if __name__ == "__main__":
    unittest.main()
