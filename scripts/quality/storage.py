"""Read-only Rust build and checkpoint storage inventory tool.

This module only inspects and classifies storage under the repository root.
It must never delete, rename, or modify files or directories.
"""

from __future__ import annotations

import ctypes
import json
import os
import shutil
import stat
import sys
from dataclasses import asdict, dataclass, field
from pathlib import Path

from . import ROOT

BUILD_DIR_NAMES = frozenset({"target"})
BUILD_DIR_PREFIXES = ("target-",)
TEMP_DIR_NAMES = frozenset({"fixtures", "test-db", "probes", "logs"})
TEMP_FILE_SUFFIXES = (".log", ".tmp")
RETAINED_NAMES = frozenset(
    {
        "retained",
        "acceptance",
        "pending-acceptance",
        "recovery",
        "evidence",
        "reports",
    }
)
RETAINED_SUBSTRINGS = ("handoff", "review", "receipt")


@dataclass
class InventoryGroup:
    logical_bytes: int = 0
    allocated_bytes: int | None = 0
    file_count: int = 0
    paths: list[str] = field(default_factory=list)


@dataclass
class IneligibleEntry:
    path: str
    reason: str


@dataclass
class ScanErrorEntry:
    path: str
    error: str


@dataclass
class StorageReport:
    root: str
    checkpoint: str | None
    build_outputs: InventoryGroup
    temporary_data: InventoryGroup
    retained_artifacts: InventoryGroup
    cleanup_candidates: InventoryGroup
    unknown_owner_targets: InventoryGroup
    ineligible_paths: list[IneligibleEntry]
    errors: list[ScanErrorEntry]
    deduplicated_hardlinks: int
    deduplicated_logical_bytes: int
    disk_usage: dict[str, int]
    status: str

    def to_dict(self) -> dict:
        return asdict(self)


def _validate_checkpoint_id(checkpoint: str) -> str:
    cleaned = checkpoint.strip()
    if (
        not cleaned
        or cleaned in {".", ".."}
        or "/" in cleaned
        or "\\" in cleaned
        or ".." in cleaned
    ):
        raise ValueError(f"invalid checkpoint identifier {checkpoint!r}")
    return cleaned


def _is_reparse_point(st: os.stat_result) -> bool:
    attrs = getattr(st, "st_file_attributes", 0)
    reparse_flag = getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0x0400)
    return bool(attrs & reparse_flag)


def _allocated_bytes_for_file(path: Path, st: os.stat_result) -> int | None:
    if hasattr(st, "st_blocks"):
        return int(st.st_blocks) * 512
    if os.name == "nt":
        try:
            high = ctypes.c_ulong(0)
            low = ctypes.windll.kernel32.GetCompressedFileSizeW(str(path), ctypes.byref(high))
            if low == 0xFFFFFFFF and ctypes.GetLastError() != 0:
                return None
            return (int(high.value) << 32) | int(low)
        except Exception:
            return None
    return None


def _check_entry_safety(path: Path, root_resolved: Path, root_dev: int | None) -> str | None:
    try:
        st = os.lstat(path)
    except OSError as exc:
        return f"lstat_failed:{exc}"

    if stat.S_ISLNK(st.st_mode):
        return "symlink"
    if _is_reparse_point(st):
        return "reparse_point"
    if stat.S_ISDIR(st.st_mode):
        try:
            if os.path.ismount(path):
                return "mount_point"
        except OSError:
            return "mount_check_failed"
        if root_dev is not None and st.st_dev != root_dev:
            return "cross_device_mount"
        try:
            if (path / ".git").exists():
                return "nested_checkout"
        except OSError as exc:
            return f"git_probe_failed:{exc}"

    try:
        resolved = path.resolve(strict=False)
        resolved.relative_to(root_resolved)
    except (OSError, ValueError):
        return "escapes_root"

    return None


def _accumulate_group(
    group: InventoryGroup,
    rel_path: str,
    logical: int,
    allocated: int | None,
    file_count: int,
) -> None:
    group.paths.append(rel_path)
    group.logical_bytes += logical
    group.file_count += file_count
    if allocated is None:
        group.allocated_bytes = None
    elif group.allocated_bytes is not None:
        group.allocated_bytes += allocated


def _scan_subtree(
    entry_path: Path,
    root: Path,
    root_resolved: Path,
    root_dev: int | None,
    seen_inodes: set[tuple[int, int]],
    ineligible: list[IneligibleEntry],
    errors: list[ScanErrorEntry],
) -> tuple[int, int | None, int, int, int, bool]:
    """Walk entry_path safely without following symlinks or crossing mounts/checkouts.

    Returns (logical, allocated, file_count, dedup_count, dedup_bytes, had_ineligible_or_error).
    """
    logical_total = 0
    allocated_total: int | None = 0
    file_count = 0
    dedup_count = 0
    dedup_bytes = 0
    blocked = False

    def visit(current: Path, check_root_entry: bool) -> None:
        nonlocal logical_total, allocated_total, file_count, dedup_count, dedup_bytes, blocked
        if check_root_entry:
            reason = _check_entry_safety(current, root_resolved, root_dev)
            if reason is not None:
                blocked = True
                ineligible.append(IneligibleEntry(current.relative_to(root).as_posix(), reason))
                return

        try:
            st = os.lstat(current)
        except OSError as exc:
            blocked = True
            errors.append(ScanErrorEntry(current.relative_to(root).as_posix(), str(exc)))
            return

        if stat.S_ISREG(st.st_mode):
            if st.st_nlink > 1 and st.st_ino != 0:
                inode_key = (st.st_dev, st.st_ino)
                if inode_key in seen_inodes:
                    dedup_count += 1
                    dedup_bytes += st.st_size
                    return
                seen_inodes.add(inode_key)
            file_count += 1
            logical_total += st.st_size
            alloc = _allocated_bytes_for_file(current, st)
            if alloc is None:
                allocated_total = None
            elif allocated_total is not None:
                allocated_total += alloc
            return

        if not stat.S_ISDIR(st.st_mode):
            return

        try:
            with os.scandir(current) as it:
                entries = sorted(it, key=lambda e: e.name)
        except OSError as exc:
            blocked = True
            errors.append(ScanErrorEntry(current.relative_to(root).as_posix(), str(exc)))
            return

        for child in entries:
            child_path = Path(child.path)
            reason = _check_entry_safety(child_path, root_resolved, root_dev)
            if reason is not None:
                blocked = True
                ineligible.append(IneligibleEntry(child_path.relative_to(root).as_posix(), reason))
                continue
            visit(child_path, False)

    visit(entry_path, True)
    return logical_total, allocated_total, file_count, dedup_count, dedup_bytes, blocked


def _classify_exec_child(name: str, is_dir: bool) -> str:
    lower = name.lower()
    if lower in RETAINED_NAMES or any(tok in lower for tok in RETAINED_SUBSTRINGS):
        return "retained"
    if is_dir and (lower in BUILD_DIR_NAMES or lower.startswith(BUILD_DIR_PREFIXES)):
        return "build"
    if is_dir and lower in TEMP_DIR_NAMES:
        return "temp"
    if not is_dir and lower.endswith(TEMP_FILE_SUFFIXES):
        return "temp"
    return "retained"


def scan_storage(root: Path = ROOT, checkpoint: str | None = None) -> StorageReport:
    """Inventory checkpoint build/temp storage and unknown-owner targets read-only."""
    resolved_root = root.resolve()
    try:
        root_dev: int | None = os.lstat(resolved_root).st_dev
    except OSError:
        root_dev = None

    cp_filter = _validate_checkpoint_id(checkpoint) if checkpoint is not None else None

    build_outputs = InventoryGroup()
    temporary_data = InventoryGroup()
    retained_artifacts = InventoryGroup()
    cleanup_candidates = InventoryGroup()
    unknown_owner_targets = InventoryGroup()
    ineligible_paths: list[IneligibleEntry] = []
    errors: list[ScanErrorEntry] = []
    seen_inodes: set[tuple[int, int]] = set()
    dedup_count = 0
    dedup_bytes = 0

    # Existing root target/ has no verified checkpoint ownership and must be retained.
    root_target = root / "target"
    if root_target.exists() or root_target.is_symlink():
        l_b, a_b, fc, dc, db, _ = _scan_subtree(
            root_target, root, resolved_root, root_dev, seen_inodes, ineligible_paths, errors
        )
        dedup_count += dc
        dedup_bytes += db
        _accumulate_group(unknown_owner_targets, "target", l_b, a_b, fc)

    checkpoints_root = root / "scratch/checkpoints"
    if checkpoints_root.is_dir():
        cp_safety = _check_entry_safety(checkpoints_root, resolved_root, root_dev)
        if cp_safety is not None:
            ineligible_paths.append(IneligibleEntry("scratch/checkpoints", cp_safety))
        else:
            cp_dirs = (
                [checkpoints_root / cp_filter]
                if cp_filter is not None
                else [p for p in sorted(checkpoints_root.iterdir()) if p.is_dir() or p.is_symlink()]
            )
            for cp_dir in cp_dirs:
                if not cp_dir.exists() and not cp_dir.is_symlink():
                    continue
                cp_rel = cp_dir.relative_to(root).as_posix()
                cp_dir_safety = _check_entry_safety(cp_dir, resolved_root, root_dev)
                if cp_dir_safety is not None:
                    ineligible_paths.append(IneligibleEntry(cp_rel, cp_dir_safety))
                    continue
                if not cp_dir.is_dir():
                    continue
                try:
                    exec_dirs = sorted(cp_dir.iterdir())
                except OSError as exc:
                    errors.append(ScanErrorEntry(cp_rel, str(exc)))
                    continue

                for exec_dir in exec_dirs:
                    exec_rel = exec_dir.relative_to(root).as_posix()
                    exec_safety = _check_entry_safety(exec_dir, resolved_root, root_dev)
                    if exec_safety is not None:
                        ineligible_paths.append(IneligibleEntry(exec_rel, exec_safety))
                        continue
                    if not exec_dir.is_dir():
                        l_b, a_b, fc, dc, db, _ = _scan_subtree(
                            exec_dir, root, resolved_root, root_dev, seen_inodes, ineligible_paths, errors
                        )
                        dedup_count += dc
                        dedup_bytes += db
                        _accumulate_group(retained_artifacts, exec_rel, l_b, a_b, fc)
                        continue
                    try:
                        children = sorted(exec_dir.iterdir())
                    except OSError as exc:
                        errors.append(ScanErrorEntry(exec_rel, str(exc)))
                        continue

                    for child in children:
                        child_rel = child.relative_to(root).as_posix()
                        child_safety = _check_entry_safety(child, resolved_root, root_dev)
                        if child_safety is not None:
                            ineligible_paths.append(IneligibleEntry(child_rel, child_safety))
                            continue

                        kind = _classify_exec_child(child.name, child.is_dir())
                        l_b, a_b, fc, dc, db, blocked = _scan_subtree(
                            child, root, resolved_root, root_dev, seen_inodes, ineligible_paths, errors
                        )
                        dedup_count += dc
                        dedup_bytes += db

                        if kind == "build":
                            _accumulate_group(build_outputs, child_rel, l_b, a_b, fc)
                            if not blocked:
                                _accumulate_group(cleanup_candidates, child_rel, l_b, a_b, fc)
                        elif kind == "temp":
                            _accumulate_group(temporary_data, child_rel, l_b, a_b, fc)
                            if not blocked:
                                _accumulate_group(cleanup_candidates, child_rel, l_b, a_b, fc)
                        else:
                            _accumulate_group(retained_artifacts, child_rel, l_b, a_b, fc)

    usage = shutil.disk_usage(resolved_root)
    disk_usage = {"total_bytes": usage.total, "used_bytes": usage.used, "free_bytes": usage.free}

    if errors or ineligible_paths:
        status = "Attention required"
    elif cleanup_candidates.paths:
        status = "Ready for verification"
    else:
        status = "Nothing to clean"

    return StorageReport(
        root=str(root),
        checkpoint=cp_filter,
        build_outputs=build_outputs,
        temporary_data=temporary_data,
        retained_artifacts=retained_artifacts,
        cleanup_candidates=cleanup_candidates,
        unknown_owner_targets=unknown_owner_targets,
        ineligible_paths=ineligible_paths,
        errors=errors,
        deduplicated_hardlinks=dedup_count,
        deduplicated_logical_bytes=dedup_bytes,
        disk_usage=disk_usage,
        status=status,
    )


def _format_gib(num_bytes: int) -> str:
    return f"{num_bytes / (1024 ** 3):.2f} GiB"


def format_report_text(report: StorageReport) -> str:
    lines = [
        f"{'Checkpoint':<24} {report.checkpoint or 'ALL'}",
        "",
        f"{'Build outputs':<24} {_format_gib(report.build_outputs.logical_bytes)} ({report.build_outputs.logical_bytes} bytes, {report.build_outputs.file_count} files)",
        f"{'Temporary data':<24} {_format_gib(report.temporary_data.logical_bytes)} ({report.temporary_data.logical_bytes} bytes, {report.temporary_data.file_count} files)",
        f"{'Retained artifacts':<24} {_format_gib(report.retained_artifacts.logical_bytes)} ({report.retained_artifacts.logical_bytes} bytes, {report.retained_artifacts.file_count} files)",
        f"{'Unknown-owner targets':<24} {_format_gib(report.unknown_owner_targets.logical_bytes)} ({report.unknown_owner_targets.logical_bytes} bytes, {report.unknown_owner_targets.file_count} files)",
        f"{'Cleanup candidates':<24} {_format_gib(report.cleanup_candidates.logical_bytes)} ({report.cleanup_candidates.logical_bytes} bytes, {len(report.cleanup_candidates.paths)} entries)",
        f"{'Hardlinks deduplicated':<24} {report.deduplicated_hardlinks} ({report.deduplicated_logical_bytes} logical bytes skipped)",
        f"{'Disk free space':<24} {_format_gib(report.disk_usage['free_bytes'])} ({report.disk_usage['free_bytes']} bytes)",
        "",
        f"{'Status':<24} {report.status}",
    ]
    if report.ineligible_paths:
        lines.append("")
        lines.append("Ineligible paths:")
        for item in report.ineligible_paths:
            lines.append(f"  - {item.path} ({item.reason})")
    if report.errors:
        lines.append("")
        lines.append("Access errors:")
        for err in report.errors:
            lines.append(f"  - {err.path}: {err.error}")
    return "\n".join(lines)


def run_storage_cli(
    *,
    root: Path = ROOT,
    checkpoint: str | None = None,
    as_json: bool = False,
) -> int:
    try:
        report = scan_storage(root=root, checkpoint=checkpoint)
    except ValueError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2

    if as_json:
        print(json.dumps(report.to_dict(), indent=2, ensure_ascii=False))
    else:
        print(format_report_text(report))
    return 0
