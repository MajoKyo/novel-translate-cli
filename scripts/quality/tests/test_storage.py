"""Offline tests for scripts.quality.storage (CL-01 through CL-12)."""

from __future__ import annotations

import io
import json
import os
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

from scripts.quality.__main__ import main as quality_main
from scripts.quality.storage import scan_storage


def _write_bytes(path: Path, size: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"x" * size)


class StorageInventoryTests(unittest.TestCase):
    def test_classifies_build_temp_retained_and_unknown_owner_targets(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cp = root / "scratch/checkpoints/P03-CP01/exec-01"
            _write_bytes(cp / "target/debug/app.bin", 1024)
            _write_bytes(cp / "target-msrv/debug/app.bin", 512)
            _write_bytes(cp / "fixtures/sample.zip", 256)
            _write_bytes(cp / "test-db/test.sqlite", 128)
            _write_bytes(cp / "probes/run.txt", 64)
            _write_bytes(cp / "retained/acceptance.bin", 2048)
            _write_bytes(cp / "P03-CP01.review-r01.md", 128)
            _write_bytes(root / "target/debug/existing.bin", 4096)

            report = scan_storage(root=root, checkpoint="P03-CP01")
            self.assertEqual(1536, report.build_outputs.logical_bytes)
            self.assertEqual(448, report.temporary_data.logical_bytes)
            self.assertEqual(2176, report.retained_artifacts.logical_bytes)
            self.assertEqual(1984, report.cleanup_candidates.logical_bytes)
            self.assertEqual(4096, report.unknown_owner_targets.logical_bytes)
            self.assertEqual("Ready for verification", report.status)
            self.assertEqual(
                [
                    "scratch/checkpoints/P03-CP01/exec-01/fixtures",
                    "scratch/checkpoints/P03-CP01/exec-01/probes",
                    "scratch/checkpoints/P03-CP01/exec-01/target",
                    "scratch/checkpoints/P03-CP01/exec-01/target-msrv",
                    "scratch/checkpoints/P03-CP01/exec-01/test-db",
                ],
                sorted(report.cleanup_candidates.paths),
            )
            self.assertEqual(["target"], report.unknown_owner_targets.paths)

    def test_readonly_and_idempotent_on_repeated_runs(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cp = root / "scratch/checkpoints/P03-CP01/exec-01"
            _write_bytes(cp / "target/out.bin", 2048)
            _write_bytes(cp / "fixtures/data.txt", 128)

            before = sorted(p.relative_to(root).as_posix() for p in root.rglob("*"))
            first = scan_storage(root=root, checkpoint="P03-CP01")
            second = scan_storage(root=root, checkpoint="P03-CP01")
            after = sorted(p.relative_to(root).as_posix() for p in root.rglob("*"))

            self.assertEqual(before, after)
            first_data = first.to_dict()
            second_data = second.to_dict()
            first_data.pop("disk", None)
            second_data.pop("disk", None)
            self.assertEqual(first_data, second_data)

    def test_hardlink_not_double_counted(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target_dir = root / "scratch/checkpoints/P03-CP01/exec-01/target"
            first = target_dir / "obj1.bin"
            second = target_dir / "obj2.bin"
            _write_bytes(first, 4096)
            try:
                os.link(first, second)
            except OSError as exc:
                self.skipTest(f"filesystem does not support hardlinks: {exc}")

            report = scan_storage(root=root, checkpoint="P03-CP01")
            self.assertEqual(1, report.build_outputs.file_count)
            self.assertEqual(4096, report.build_outputs.logical_bytes)
            self.assertEqual(1, report.deduplicated_hardlinks)
            self.assertEqual(4096, report.deduplicated_logical_bytes)

    def test_symlink_and_nested_checkout_marked_ineligible(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            outside = root / "outside_secret.txt"
            _write_bytes(outside, 512)

            exec_dir = root / "scratch/checkpoints/P03-CP01/exec-01"
            _write_bytes(exec_dir / "target/ok.bin", 1024)
            nested_wt = exec_dir / "target-wt"
            nested_wt.mkdir(parents=True)
            subprocess.run(["git", "init", "-q"], cwd=nested_wt, check=True)
            _write_bytes(nested_wt / "work.txt", 256)

            link_path = exec_dir / "probes"
            try:
                os.symlink(outside, link_path)
            except (OSError, NotImplementedError) as exc:
                self.skipTest(f"symlinks unavailable on this platform/user: {exc}")

            report = scan_storage(root=root, checkpoint="P03-CP01")
            reasons = {item.path: item.reason for item in report.ineligible_paths}
            self.assertEqual("nested_checkout", reasons.get("scratch/checkpoints/P03-CP01/exec-01/target-wt"))
            self.assertEqual("symlink", reasons.get("scratch/checkpoints/P03-CP01/exec-01/probes"))
            self.assertEqual(
                ["scratch/checkpoints/P03-CP01/exec-01/target"],
                report.cleanup_candidates.paths,
            )
            self.assertEqual("Attention required", report.status)

    def test_permission_error_reported_without_crashing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target_dir = root / "scratch/checkpoints/P03-CP01/exec-01/target"
            _write_bytes(target_dir / "locked.bin", 1024)

            real_scandir = os.scandir

            def fake_scandir(path):
                if Path(path) == target_dir:
                    raise PermissionError("simulated file lock / access denied")
                return real_scandir(path)

            with mock.patch("scripts.quality.storage.os.scandir", side_effect=fake_scandir):
                report = scan_storage(root=root, checkpoint="P03-CP01")

            self.assertEqual(1, len(report.errors))
            self.assertEqual("scratch/checkpoints/P03-CP01/exec-01/target", report.errors[0].path)
            self.assertEqual([], report.cleanup_candidates.paths)
            self.assertEqual("Attention required", report.status)

    def test_checkpoint_filter_and_cli_json(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_bytes(root / "scratch/checkpoints/P03-CP01/exec-01/target/a.bin", 100)
            _write_bytes(root / "scratch/checkpoints/P03-CP02/exec-01/target/b.bin", 900)

            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = quality_main(
                    ["storage", "--root", str(root), "--checkpoint", "P03-CP01", "--json"]
                )
            self.assertEqual(0, rc)
            payload = json.loads(buf.getvalue())
            self.assertEqual("P03-CP01", payload["checkpoint"])
            self.assertEqual(100, payload["cleanup_candidates"]["logical_bytes"])
            self.assertIn("free_bytes", payload["disk_usage"])

    def test_invalid_checkpoint_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(ValueError):
                scan_storage(root=Path(tmp), checkpoint="../escape")


if __name__ == "__main__":
    unittest.main()
