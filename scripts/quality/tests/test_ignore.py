"""Tests for scripts.quality.ignore."""

from __future__ import annotations

import subprocess
import tempfile
import unittest
from pathlib import Path

from scripts.quality import ROOT
from scripts.quality.ignore import scan_ignore


def _init_temp_git_repo(root: Path, gitignore_text: str) -> None:
    subprocess.run(["git", "init", "-q"], cwd=root, check=True)
    (root / ".gitignore").write_text(gitignore_text, encoding="utf-8")
    spec_dir = root / ".specify"
    spec_dir.mkdir(parents=True, exist_ok=True)
    (spec_dir / ".gitignore").write_text("feature.json\n", encoding="utf-8")


class IgnoreCheckTests(unittest.TestCase):
    def test_real_repository_ignore_passes(self) -> None:
        violations = scan_ignore(ROOT)
        self.assertEqual([], violations, [v.render() for v in violations])

    def test_unanchored_vol_or_glossary_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            real_gi = (ROOT / ".gitignore").read_text(encoding="utf-8")
            broken_gi = real_gi.replace("/[Vv]ol*", "[Vv]ol*").replace("/*glossary*", "*glossary*")
            _init_temp_git_repo(root, broken_gi)

            violations = scan_ignore(root)
            checks = {v.check for v in violations}
            self.assertIn("ignore-broad-pattern", checks)
            self.assertIn("ignore-false-positive", checks)

    def test_missing_private_protection_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            real_gi = (ROOT / ".gitignore").read_text(encoding="utf-8")
            broken_gi = real_gi.replace("/PLAN.md", "# removed").replace("*.epub", "# removed")
            _init_temp_git_repo(root, broken_gi)

            violations = scan_ignore(root)
            checks = {v.check for v in violations}
            self.assertIn("ignore-missing-protection", checks)


if __name__ == "__main__":
    unittest.main()
