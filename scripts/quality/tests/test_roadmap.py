"""Tests for scripts.quality.roadmap."""

from __future__ import annotations

import json
import shutil
import tempfile
import unittest
from pathlib import Path

from scripts.quality import ROOT
from scripts.quality.roadmap import scan_roadmap


class RoadmapCheckTests(unittest.TestCase):
    def test_real_repository_roadmap_passes_structural_integrity(self) -> None:
        graph = json.loads((ROOT / "docs/roadmap/PARALLEL_TASKS.json").read_text(encoding="utf-8"))
        self.assertGreater(len(graph["tasks"]), 0)
        self.assertGreater(len(graph["checkpoints"]), 0)
        cp_ids = {cp["id"] for cp in graph["checkpoints"]}
        self.assertIn("P02-GO-CP01", cp_ids)

        violations = scan_roadmap(ROOT)
        self.assertEqual([], violations, [v.render() for v in violations])

    def test_task_and_checkpoint_cycles_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            phases_dir = root / "docs/roadmap/phases"
            phases_dir.mkdir(parents=True)
            (phases_dir / "PHASE-03.md").write_text(
                "<a id=\"p03-t01\"></a>\n<a id=\"p03-t02\"></a>\n", encoding="utf-8"
            )
            graph = {
                "completedRoots": ["M2"],
                "tasks": [
                    {"id": "P03-T01", "checkpoint": "P03-CP01", "dependencies": ["P03-T02"]},
                    {"id": "P03-T02", "checkpoint": "P03-CP02", "dependencies": ["P03-T01"]},
                ],
                "checkpoints": [
                    {"id": "P03-CP01", "tasks": ["P03-T01"], "dependencies": ["P03-CP02"]},
                    {"id": "P03-CP02", "tasks": ["P03-T02"], "dependencies": ["P03-CP01"]},
                ],
            }
            (root / "docs/roadmap/PARALLEL_TASKS.json").write_text(
                json.dumps(graph), encoding="utf-8"
            )

            violations = scan_roadmap(root, strict_counts=False)
            checks = {v.check for v in violations}
            self.assertIn("roadmap-task-cycle", checks)
            self.assertIn("roadmap-cp-cycle", checks)

    def test_premature_blocker_and_legacy_wording_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shutil.copytree(
                ROOT / "docs/roadmap",
                root / "docs/roadmap",
                ignore=shutil.ignore_patterns("evidence"),
            )
            phase3 = root / "docs/roadmap/phases/PHASE-03.md"
            text = phase3.read_text(encoding="utf-8")
            text += (
                "\n**Sáu trường giao việc**\n"
                "| Đầu vào bắt buộc | [P03-T01](#p03-t01). Ghim candidate/report B Đạt, commit checkpoint, contract và hash tài liệu. |\n"
                "Áp dụng quy trình hai model.\n"
            )
            phase3.write_text(text, encoding="utf-8")

            violations = scan_roadmap(root, strict_counts=True)
            checks = {v.check for v in violations}
            self.assertIn("roadmap-heading", checks)
            self.assertIn("roadmap-premature-blocker", checks)
            self.assertIn("roadmap-role-model", checks)


if __name__ == "__main__":
    unittest.main()
