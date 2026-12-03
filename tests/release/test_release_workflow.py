import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / ".github" / "workflows" / "release.yml"


class ReleaseWorkflowTest(unittest.TestCase):
    def setUp(self) -> None:
        self.text = WORKFLOW.read_text(encoding="utf-8")

    def test_sets_up_python(self) -> None:
        self.assertIn("actions/setup-python", self.text)

    def test_does_not_require_python3(self) -> None:
        self.assertNotIn("python3 -m", self.text)

    def test_triggers_on_version_tags(self) -> None:
        self.assertIn("tags:\n      - 'v*'", self.text)

    def test_builds_linux_target(self) -> None:
        self.assertIn("x86_64-unknown-linux-gnu", self.text)

    def test_builds_macos_arm64_target(self) -> None:
        self.assertIn("aarch64-apple-darwin", self.text)

    def test_builds_macos_x86_64_target(self) -> None:
        self.assertIn("x86_64-apple-darwin", self.text)

    def test_builds_macos_x86_64_on_an_intel_runner(self) -> None:
        self.assertIn("os: macos-15-intel\n            target: x86_64-apple-darwin", self.text)

    def test_builds_windows_target(self) -> None:
        self.assertIn("x86_64-pc-windows-msvc", self.text)

    def test_calls_the_build_script(self) -> None:
        self.assertIn("-m scripts.release.build", self.text)

    def test_calls_the_packaging_generator(self) -> None:
        self.assertIn("-m scripts.generate_packaging", self.text)

    def test_publishes_checksums(self) -> None:
        self.assertIn("sha256", self.text)

    def test_publishes_the_installers(self) -> None:
        self.assertIn("-m scripts.release.installer_assets", self.text)

    def test_creates_a_github_release(self) -> None:
        self.assertIn("softprops/action-gh-release", self.text)

    def test_does_not_duplicate_sha256_globs(self) -> None:
        self.assertNotIn("dist/*.deb.sha256", self.text)


if __name__ == "__main__":
    unittest.main()
