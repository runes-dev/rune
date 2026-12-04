import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
CHECKS = ROOT / ".github" / "workflows" / "install-checks.yml"
RELEASE = ROOT / ".github" / "workflows" / "release.yml"


class InstallChecksTest(unittest.TestCase):
    def setUp(self) -> None:
        self.checks = CHECKS.read_text(encoding="utf-8")
        self.release = RELEASE.read_text(encoding="utf-8")

    def test_checks_run_after_a_release(self) -> None:
        self.assertIn("workflow_run:", self.checks)

    def test_checks_can_be_started_by_hand(self) -> None:
        self.assertIn("workflow_dispatch:", self.checks)

    def test_curl_installer_runs_on_linux_and_macos(self) -> None:
        self.assertIn("os: [ubuntu-latest, macos-latest]", self.checks)
        self.assertIn("scripts/install.sh", self.checks)

    def test_checksum_is_verified_by_the_curl_installer(self) -> None:
        self.assertIn("sha256", self.checks)

    def test_uses_the_version_of_the_downloaded_artifact(self) -> None:
        self.assertNotIn("9.9.9", self.checks)

    def test_apt_installs_the_deb(self) -> None:
        self.assertIn("apt-get install", self.checks)

    def test_apt_runs_the_packaged_runtime(self) -> None:
        self.assertIn("rune python --version", self.checks)

    def test_windows_installer_runs_on_windows(self) -> None:
        self.assertIn("windows-latest", self.checks)
        self.assertIn("scripts/install.ps1", self.checks)

    def test_manifests_are_validated(self) -> None:
        self.assertIn("validate_manifests", self.checks)

    def test_winget_installs_the_generated_manifest(self) -> None:
        self.assertIn("winget-install:", self.checks)
        self.assertIn("winget install", self.checks)
        self.assertIn("--manifest", self.checks)

    def test_winget_enables_local_manifests(self) -> None:
        self.assertIn("winget settings --enable LocalManifestFiles", self.checks)

    def test_scoop_installs_the_generated_manifest(self) -> None:
        self.assertIn("scoop-install:", self.checks)
        self.assertIn("scoop install", self.checks)

    def test_scoop_uses_a_local_bucket(self) -> None:
        self.assertIn("buckets/rune-local", self.checks)

    def test_homebrew_installs_the_generated_formula(self) -> None:
        self.assertIn("homebrew-install:", self.checks)
        self.assertIn("brew install", self.checks)

    def test_homebrew_uses_a_local_tap(self) -> None:
        self.assertIn("brew tap-new runes-dev/rune", self.checks)
        self.assertIn("brew install --formula runes-dev/rune/rune", self.checks)

    def test_homebrew_copies_the_formula_into_the_tap(self) -> None:
        self.assertIn('tap="$(brew --prefix)/Library/Taps/runes-dev/homebrew-rune/Formula"', self.checks)

    def test_homebrew_allows_a_local_formula(self) -> None:
        self.assertIn("unset HOMEBREW_FORBID_PACKAGES_FROM_PATHS", self.checks)

    def test_release_builds_the_deb(self) -> None:
        self.assertIn("scripts.release.debian", self.release)

    def test_release_publishes_the_deb_and_its_hash(self) -> None:
        self.assertIn("dist/*.deb", self.release)
        self.assertIn("dist/*.sha256", self.release)


if __name__ == "__main__":
    unittest.main()
