import pathlib
import subprocess
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
HOOKS = ROOT / ".githooks"
WORKFLOW = ROOT / ".github" / "workflows" / "autofix.yml"


def git_mode(name: str) -> str:
    result = subprocess.run(
        ["git", "ls-files", "--stage", name],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    return result.stdout.split()[0]


class HookTest(unittest.TestCase):
    def test_pre_commit_hook_exists(self) -> None:
        self.assertTrue((HOOKS / "pre-commit").is_file())

    def test_pre_commit_hook_is_tracked_as_executable(self) -> None:
        self.assertEqual(git_mode(".githooks/pre-commit"), "100755")

    def test_pre_commit_hook_formats_rust(self) -> None:
        text = (HOOKS / "pre-commit").read_text(encoding="utf-8")
        self.assertIn("cargo fmt --all", text)

    def test_pre_push_hook_exists(self) -> None:
        self.assertTrue((HOOKS / "pre-push").is_file())

    def test_pre_push_hook_is_tracked_as_executable(self) -> None:
        self.assertEqual(git_mode(".githooks/pre-push"), "100755")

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
