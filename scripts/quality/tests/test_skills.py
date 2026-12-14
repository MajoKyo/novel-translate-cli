"""Tests for scripts.quality.skills."""

from __future__ import annotations

import shutil
import tempfile
import unittest
from pathlib import Path

from scripts.quality import ROOT
from scripts.quality.skills import EXPECTED_PROJECT_SKILLS, scan_skills


class SkillsCheckTests(unittest.TestCase):
    def test_real_repository_detects_all_11_skills_and_passes(self) -> None:
        skill_dirs = sorted(
            p.name for p in (ROOT / ".agents/skills").iterdir() if p.is_dir()
        )
        self.assertEqual(list(EXPECTED_PROJECT_SKILLS), skill_dirs)
        self.assertEqual(11, len(skill_dirs))
        violations = scan_skills(ROOT)
        self.assertEqual([], violations, [v.render() for v in violations])

    def test_feature_pr_guards_against_git_writes_on_readonly_requests(self) -> None:
        text = (ROOT / ".agents/skills/feature-pr/SKILL.md").read_text(encoding="utf-8")
        self.assertIn("research, inspection, analysis, or planning", text)

    def test_missing_metadata_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shutil.copytree(ROOT / ".agents", root / ".agents")
            shutil.copytree(ROOT / ".specify", root / ".specify")
            shutil.copytree(ROOT / "docs/workflows", root / "docs/workflows")
            shutil.copy2(ROOT / "AGENTS.md", root / "AGENTS.md")

            bad_skill = root / ".agents/skills/speckit-plan/SKILL.md"
            bad_skill.write_text("---\nname: \"wrong-name\"\n---\n\n# Broken\n", encoding="utf-8")

            violations = scan_skills(root)
            checks = {v.check for v in violations}
            self.assertIn("skill-name-mismatch", checks)
            self.assertIn("skill-metadata", checks)

    def test_broken_script_and_missing_cross_platform_parity_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shutil.copytree(ROOT / ".agents", root / ".agents")
            shutil.copytree(ROOT / ".specify", root / ".specify")
            shutil.copytree(ROOT / "docs/workflows", root / "docs/workflows")
            shutil.copy2(ROOT / "AGENTS.md", root / "AGENTS.md")

            ps_only = root / ".agents/skills/speckit-plan/SKILL.md"
            ps_only.write_text(
                "---\nname: \"speckit-plan\"\ndescription: \"desc\"\n---\n\nRun `.specify/scripts/powershell/does-not-exist.ps1`.\n",
                encoding="utf-8",
            )

            violations = scan_skills(root)
            checks = {v.check for v in violations}
            self.assertIn("skill-script-path", checks)
            self.assertIn("skill-cross-platform", checks)

    def test_unlinked_reference_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shutil.copytree(ROOT / ".agents", root / ".agents")
            shutil.copytree(ROOT / ".specify", root / ".specify")
            shutil.copytree(ROOT / "docs/workflows", root / "docs/workflows")
            shutil.copy2(ROOT / "AGENTS.md", root / "AGENTS.md")

            orphan = root / ".agents/skills/documentation-editorial/references/orphan.md"
            orphan.write_text("# Orphan\n", encoding="utf-8")

            violations = scan_skills(root)
            checks = {v.check for v in violations}
            self.assertIn("skill-unlinked-reference", checks)


if __name__ == "__main__":
    unittest.main()
