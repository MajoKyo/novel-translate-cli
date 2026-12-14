"""Validate roadmap graph, cycles, checkpoint membership, and phase task cards."""

from __future__ import annotations

import json
import re
from pathlib import Path

from . import ROOT, Violation, extract_anchors

EXPECTED_TASK_COUNT = 122
EXPECTED_CHECKPOINT_COUNT = 70
VALID_EXTERNAL_ROOTS = frozenset({"M0-01", "M0-02", "M1", "M2", "M3", "M4", "M5", "M6", "M7", "M8", "M9"})
PHASE_FILE_RE = re.compile(r"^P(\d{2})-(?:T|CP)")


def _find_cycle(adj: dict[str, list[str]]) -> list[str] | None:
    state: dict[str, int] = {}

    def dfs(node: str, trail: list[str]) -> list[str] | None:
        state[node] = 1
        for dep in adj.get(node, []):
            if dep not in adj:
                continue
            dep_state = state.get(dep, 0)
            if dep_state == 1:
                idx = trail.index(dep)
                return [*trail[idx:], dep]
            if dep_state == 0:
                found = dfs(dep, [*trail, dep])
                if found:
                    return found
        state[node] = 2
        return None

    for node in adj:
        if state.get(node, 0) == 0:
            found = dfs(node, [node])
            if found:
                return found
    return None


def _check_graph(
    graph_path: Path,
    root: Path,
    *,
    strict_counts: bool,
) -> tuple[list[Violation], dict]:
    rel = graph_path.relative_to(root).as_posix()
    if not graph_path.is_file():
        return [Violation(rel, 1, "roadmap-missing", "missing PARALLEL_TASKS.json")], {}

    try:
        data = json.loads(graph_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        return [Violation(rel, 1, "roadmap-json", f"invalid JSON in {rel}: {exc}")], {}

    violations: list[Violation] = []
    tasks = data.get("tasks", [])
    checkpoints = data.get("checkpoints", [])
    completed_roots = set(data.get("completedRoots", [])) | VALID_EXTERNAL_ROOTS

    if not isinstance(tasks, list) or not isinstance(checkpoints, list):
        return [Violation(rel, 1, "roadmap-schema", "'tasks' and 'checkpoints' must be lists")], data

    if strict_counts:
        if len(tasks) != EXPECTED_TASK_COUNT:
            violations.append(
                Violation(
                    rel,
                    1,
                    "roadmap-count",
                    f"expected {EXPECTED_TASK_COUNT} tasks, found {len(tasks)}",
                )
            )
        if len(checkpoints) != EXPECTED_CHECKPOINT_COUNT:
            violations.append(
                Violation(
                    rel,
                    1,
                    "roadmap-count",
                    f"expected {EXPECTED_CHECKPOINT_COUNT} checkpoints, found {len(checkpoints)}",
                )
            )

    task_map: dict[str, dict] = {}
    for task in tasks:
        tid = task.get("id")
        if not tid:
            violations.append(Violation(rel, 1, "roadmap-task-id", "task entry missing 'id'"))
            continue
        if tid in task_map:
            violations.append(Violation(rel, 1, "roadmap-duplicate-task", f"duplicate task id {tid!r}"))
        task_map[tid] = task

    cp_map: dict[str, dict] = {}
    for cp in checkpoints:
        cid = cp.get("id")
        if not cid:
            violations.append(Violation(rel, 1, "roadmap-cp-id", "checkpoint entry missing 'id'"))
            continue
        if cid in cp_map:
            violations.append(Violation(rel, 1, "roadmap-duplicate-cp", f"duplicate checkpoint id {cid!r}"))
        cp_map[cid] = cp

    tasks_by_cp: dict[str, set[str]] = {}
    task_adj: dict[str, list[str]] = {}
    for tid, task in task_map.items():
        cp_id = task.get("checkpoint")
        if cp_id not in cp_map:
            violations.append(
                Violation(rel, 1, "roadmap-missing-cp", f"task {tid} references unknown checkpoint {cp_id!r}")
            )
        else:
            tasks_by_cp.setdefault(cp_id, set()).add(tid)

        deps = task.get("dependencies", [])
        task_adj[tid] = [d for d in deps if d in task_map]
        for dep in deps:
            if dep not in task_map and dep not in completed_roots:
                violations.append(
                    Violation(rel, 1, "roadmap-missing-dep", f"task {tid} depends on unknown target {dep!r}")
                )

    cp_adj: dict[str, list[str]] = {}
    for cid, cp in cp_map.items():
        declared_tasks = set(cp.get("tasks", []))
        actual_tasks = tasks_by_cp.get(cid, set())
        if declared_tasks != actual_tasks:
            violations.append(
                Violation(
                    rel,
                    1,
                    "roadmap-cp-membership",
                    f"checkpoint {cid} tasks mismatch: declared={sorted(declared_tasks)}, actual={sorted(actual_tasks)}",
                )
            )
        deps = cp.get("dependencies", [])
        cp_adj[cid] = [d for d in deps if d in cp_map]
        for dep in deps:
            if dep not in cp_map and dep not in completed_roots:
                violations.append(
                    Violation(rel, 1, "roadmap-missing-cp-dep", f"checkpoint {cid} depends on unknown target {dep!r}")
                )

    task_cycle = _find_cycle(task_adj)
    if task_cycle:
        violations.append(
            Violation(rel, 1, "roadmap-task-cycle", f"dependency cycle in tasks: {' -> '.join(task_cycle)}")
        )
    cp_cycle = _find_cycle(cp_adj)
    if cp_cycle:
        violations.append(
            Violation(rel, 1, "roadmap-cp-cycle", f"dependency cycle in checkpoints: {' -> '.join(cp_cycle)}")
        )

    return violations, data


def _check_phase_files(root: Path, graph_data: dict) -> list[Violation]:
    violations: list[Violation] = []
    phases_dir = root / "docs/roadmap/phases"
    if not phases_dir.is_dir():
        return [Violation("docs/roadmap/phases", 1, "roadmap-phases-dir", "missing docs/roadmap/phases directory")]

    anchors_by_phase: dict[str, set[str]] = {}
    for phase_file in sorted(phases_dir.glob("PHASE-*.md")):
        rel = phase_file.relative_to(root).as_posix()
        text = phase_file.read_text(encoding="utf-8")
        anchors_by_phase[phase_file.name] = extract_anchors(text)

        phase_match = re.search(r"PHASE-(\d{2})\.md$", phase_file.name)
        if not phase_match:
            continue
        phase_num = int(phase_match.group(1))
        if phase_num < 2:
            continue

        for line_number, line in enumerate(text.splitlines(), 1):
            if "Sáu trường giao việc" in line:
                violations.append(
                    Violation(
                        rel,
                        line_number,
                        "roadmap-heading",
                        "replace 'Sáu trường giao việc' with 'Thông tin giao việc'",
                    )
                )
            if line.startswith("| Đầu vào bắt buộc |") and "Ghim candidate/report B Đạt, commit checkpoint" in line:
                violations.append(
                    Violation(
                        rel,
                        line_number,
                        "roadmap-premature-blocker",
                        "task card retains premature B verdict/commit requirement; link to DEVELOPMENT.md#dispatch instead",
                    )
                )
            if "quy trình hai model" in line.lower():
                violations.append(
                    Violation(
                        rel,
                        line_number,
                        "roadmap-role-model",
                        "update legacy 'quy trình hai model' wording to support A/B and O/A/B",
                    )
                )

    for task in graph_data.get("tasks", []):
        tid = task.get("id", "")
        if tid.startswith("GO-"):
            continue
        m = PHASE_FILE_RE.match(tid)
        if not m:
            continue
        phase_name = f"PHASE-{m.group(1)}.md"
        if phase_name in anchors_by_phase and tid.lower() not in anchors_by_phase[phase_name]:
            violations.append(
                Violation(
                    f"docs/roadmap/phases/{phase_name}",
                    1,
                    "roadmap-missing-anchor",
                    f"task anchor #{tid.lower()} missing in {phase_name}",
                )
            )

    return violations


def scan_roadmap(root: Path = ROOT, *, strict_counts: bool = True) -> list[Violation]:
    """Validate roadmap graph integrity, cycles, and normalized Phase 02-09 rules."""
    graph_path = root / "docs/roadmap/PARALLEL_TASKS.json"
    violations, graph_data = _check_graph(graph_path, root, strict_counts=strict_counts)
    if graph_data:
        violations.extend(_check_phase_files(root, graph_data))
    return sorted(violations, key=lambda v: (v.path, v.line, v.check, v.detail))
