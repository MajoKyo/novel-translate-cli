"""Tests for scripts.quality.docs."""

from __future__ import annotations

import shutil
import tempfile
import unittest
from pathlib import Path

from scripts.quality import ROOT
from scripts.quality.docs import check_no_hardcoded_models, scan_docs


def _copy_minimal_workflow_tree(dest: Path) -> None:
    for rel in (
        "AGENTS.md",
        "Cargo.toml",
        "docs/README.md",
        "docs/workflows/DEVELOPMENT.md",
        "docs/workflows/GIT.md",
        "docs/workflows/SPEC_KIT.md",
        "docs/workflows/TEST_STRATEGY.md",
        "docs/workflows/CHAT_STARTERS.md",
        "docs/workflows/templates/HANDOFF.md",
        "docs/workflows/templates/REVIEW.md",
        ".specify/memory/constitution.md",
        "docs/roadmap/ROADMAP.md",
        "docs/roadmap/PARALLEL_TASKS.json",
        "apps/novel-translate/tests/architecture_boundaries.rs",
        ".github/workflows/rust-ci.yml",
        ".github/workflows/agent-workflow.yml",
    ):
        src = ROOT / rel
        if src.exists():
            dst = dest / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)
    for rel_dir in ("docs/spec", "docs/design", "docs/decisions", "docs/roadmap/phases", ".agents/skills"):
        src_dir = ROOT / rel_dir
        if src_dir.is_dir():
            shutil.copytree(src_dir, dest / rel_dir)
    for extra in (
        "docs/roadmap/CHAT_STARTERS.md",
        "docs/roadmap/MERGE_WORKFLOW.md",
        "docs/roadmap/PARALLEL_EXECUTION.md",
        "docs/roadmap/REVIEW_WORKFLOW.md",
        "docs/roadmap/SPEC_KIT.md",
    ):
        src = ROOT / extra
        if src.exists():
            dst = dest / extra
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)


class DocsCheckTests(unittest.TestCase):
    def test_real_repository_docs_pass(self) -> None:
        violations = scan_docs(ROOT)
        self.assertEqual([], violations, [v.render() for v in violations])

    def test_broken_link_and_missing_anchor_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _copy_minimal_workflow_tree(root)
            dev_doc = root / "docs/workflows/DEVELOPMENT.md"
            text = dev_doc.read_text(encoding="utf-8")
            text += "\nSee [missing](no-such-file.md) and [bad anchor](GIT.md#missing-anchor).\n"
            dev_doc.write_text(text, encoding="utf-8")

            violations = scan_docs(root)
            checks = {v.check for v in violations}
            self.assertIn("relative-link", checks)
            self.assertIn("relative-anchor", checks)

    def test_hardcoded_model_and_multiline_prose_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _copy_minimal_workflow_tree(root)
            dev_doc = root / "docs/workflows/DEVELOPMENT.md"
            text = dev_doc.read_text(encoding="utf-8")
            text += "\nUse gpt-6.1-sol for reviews.\nSecond wrapped line in same paragraph.\n"
            dev_doc.write_text(text, encoding="utf-8")

            violations = scan_docs(root)
            checks = {v.check for v in violations}
            self.assertIn("hardcoded-model", checks)
            self.assertIn("single-line-prose", checks)

    def test_check_no_hardcoded_models_ignores_code_fences(self) -> None:
        sample = "```text\ngpt-6.1-sol\n```\nNormal text without model IDs.\n"
        self.assertEqual([], check_no_hardcoded_models(sample, "AGENTS.md"))


if __name__ == "__main__":
    unittest.main()
