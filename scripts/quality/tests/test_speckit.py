"""Tests for cross-platform Spec Kit scripts and compatibility harness."""

from __future__ import annotations

import os
import shutil
import unittest

from scripts.quality.tests.speckit_scenarios import compare_results, run_scenarios


class SpecKitCrossPlatformTests(unittest.TestCase):
    @unittest.skipUnless(os.name == "posix" and shutil.which("bash"), "POSIX bash required")
    def test_linux_bash_scenarios_and_no_persist(self) -> None:
        results = run_scenarios("linux")
        self.assertIn("compact-task-template", results["templates"])
        self.assertIn("MANDATORY", results["templates"]["tasks-template"])
        self.assertIn("Required", results["templates"]["checklist-template"])
        self.assertTrue(results["no_persist"]["absent_after_paths_only"])
        self.assertTrue(results["no_persist"]["absent_after_no_persist"])
        self.assertTrue(results["no_persist"]["preserved_existing"])
        self.assertEqual("r01", results["unicode_workflow"]["setup_plan"]["BRANCH"])
        self.assertEqual("001-agent-workflow-test", results["dry_run"]["BRANCH_NAME"])
        self.assertEqual([], compare_results(results, results))

    @unittest.skipUnless(
        os.name == "nt" or shutil.which("pwsh") is not None,
        "Windows or PowerShell (pwsh) required",
    )
    def test_windows_powershell_scenarios_and_parity(self) -> None:
        win_results = run_scenarios("windows")
        self.assertTrue(win_results["no_persist"]["absent_after_paths_only"])
        self.assertTrue(win_results["no_persist"]["absent_after_no_persist"])
        self.assertTrue(win_results["no_persist"]["preserved_existing"])
        if os.name == "posix" and shutil.which("bash"):
            linux_results = run_scenarios("linux")
            self.assertEqual([], compare_results(linux_results, win_results))


if __name__ == "__main__":
    unittest.main()
