"""Validate maintained documentation links, anchors, workflow structure, and invariants."""

from __future__ import annotations

import re
import tomllib
from pathlib import Path

from . import (
    ROOT,
    Violation,
    check_relative_links_and_anchors,
    check_single_line_prose,
    extract_anchors,
    iter_markdown_lines,
)

REQUIRED_WORKFLOW_ANCHORS: dict[str, tuple[str, ...]] = {
    "AGENTS.md": ("independent-review", "required-checks", "git-workflow"),
    "docs/README.md": (),
    "docs/workflows/DEVELOPMENT.md": (
        "workflow-tiers",
        "high-risk",
        "dispatch",
        "ownership",
        "regression",
        "review",
        "escalation",
    ),
    "docs/workflows/GIT.md": ("git-checkpoint", "test-conflicts", "checkpoint-cleanup"),
    "docs/workflows/SPEC_KIT.md": ("phase03-09", "phase02", "setup", "use"),
    "docs/workflows/TEST_STRATEGY.md": (),
    "docs/workflows/CHAT_STARTERS.md": (),
    "docs/workflows/templates/HANDOFF.md": (),
    "docs/workflows/templates/REVIEW.md": (),
    ".specify/memory/constitution.md": (),
    "docs/roadmap/ROADMAP.md": ("decision-schedule", "go-retirement-plan"),
    "docs/roadmap/PARALLEL_TASKS.json": (),
}

SINGLE_LINE_PROSE_PATHS = frozenset(
    {
        "AGENTS.md",
        "docs/README.md",
        "docs/workflows/DEVELOPMENT.md",
        "docs/workflows/GIT.md",
        "docs/workflows/SPEC_KIT.md",
        "docs/workflows/CHAT_STARTERS.md",
        "docs/workflows/templates/HANDOFF.md",
        "docs/workflows/templates/REVIEW.md",
        ".specify/memory/constitution.md",
    }
)

HARDCODED_MODEL_RULE_PATHS = frozenset(
    {
        "AGENTS.md",
        "docs/README.md",
        "docs/workflows/DEVELOPMENT.md",
        "docs/workflows/GIT.md",
        "docs/workflows/SPEC_KIT.md",
        "docs/workflows/CHAT_STARTERS.md",
        "docs/workflows/templates/HANDOFF.md",
        "docs/workflows/templates/REVIEW.md",
        ".specify/memory/constitution.md",
    }
)

HARDCODED_MODEL_RE = re.compile(
    r"\b(?:gpt-[0-9]+(?:\.[0-9]+)?(?:-[a-z0-9]+)*|claude-[0-9]+(?:\.[0-9]+)?(?:-[a-z0-9]+)*|gemini-[0-9]+(?:\.[0-9]+)?(?:-[a-z0-9]+)*|o[134]-(?:mini|pro|preview))\b",
    re.I,
)


def _iter_maintained_markdown(root: Path) -> list[str]:
    candidates: list[str] = []
    for fixed in ("AGENTS.md", "README.md", ".specify/memory/constitution.md"):
        if (root / fixed).is_file():
            candidates.append(fixed)
    for base_rel in ("docs", ".specify/templates"):
        base_dir = root / base_rel
        if not base_dir.is_dir():
            continue
        for path in sorted(base_dir.rglob("*.md")):
            rel = path.relative_to(root).as_posix()
            if rel.startswith("docs/roadmap/evidence/"):
                continue
            candidates.append(rel)
    return sorted(set(candidates))


def _check_cargo_architecture_alignment(root: Path, agents_source: str) -> list[Violation]:
    cargo_toml = root / "Cargo.toml"
    if not cargo_toml.is_file():
        return []
    try:
        data = tomllib.loads(cargo_toml.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        return [Violation("Cargo.toml", 1, "cargo-toml", f"failed to parse Cargo.toml: {exc}")]

    members = data.get("workspace", {}).get("members", [])
    violations: list[Violation] = []
    for member in members:
        crate_name = member.rsplit("/", 1)[-1]
        if member not in agents_source and crate_name not in agents_source:
            violations.append(
                Violation(
                    "AGENTS.md",
                    1,
                    "architecture-map",
                    f"workspace member {member!r} missing from AGENTS.md responsibility map",
                )
            )
    return violations


def _check_workflow_structure(root: Path, anchors_cache: dict[str, set[str]]) -> list[Violation]:
    violations: list[Violation] = []
    for rel_path, required_anchors in REQUIRED_WORKFLOW_ANCHORS.items():
        full_path = root / rel_path
        if not full_path.is_file():
            violations.append(
                Violation(rel_path, 1, "required-doc", f"missing required workflow document {rel_path!r}")
            )
            continue
        if rel_path.endswith(".md"):
            anchors = anchors_cache.setdefault(
                rel_path, extract_anchors(full_path.read_text(encoding="utf-8"))
            )
            for anchor in required_anchors:
                if anchor not in anchors:
                    violations.append(
                        Violation(
                            rel_path,
                            1,
                            "required-anchor",
                            f"missing required anchor #{anchor} in {rel_path}",
                        )
                    )

    agents_path = root / "AGENTS.md"
    if agents_path.is_file():
        agents_text = agents_path.read_text(encoding="utf-8")
        for token in ("A/B", "O/A/B", "cargo fmt --all -- --check", "scripts.quality"):
            if token not in agents_text:
                violations.append(
                    Violation("AGENTS.md", 1, "workflow-content", f"missing expected policy reference {token!r}")
                )
        violations.extend(_check_cargo_architecture_alignment(root, agents_text))

    dev_path = root / "docs/workflows/DEVELOPMENT.md"
    if dev_path.is_file():
        dev_text = dev_path.read_text(encoding="utf-8")
        for token in ("A/B", "O/A/B", "Đạt", "Cần sửa", "Chưa đủ bằng chứng"):
            if token not in dev_text:
                violations.append(
                    Violation("docs/workflows/DEVELOPMENT.md", 1, "workflow-content", f"missing required element {token!r}")
                )

    sk_path = root / "docs/workflows/SPEC_KIT.md"
    if sk_path.is_file():
        sk_text = sk_path.read_text(encoding="utf-8")
        for token in ("Không sử dụng", "Rút gọn", "Đầy đủ", ".specify/scripts/bash/", ".specify/scripts/powershell/"):
            if token not in sk_text:
                violations.append(
                    Violation("docs/workflows/SPEC_KIT.md", 1, "workflow-content", f"missing required Spec Kit rule {token!r}")
                )

    git_path = root / "docs/workflows/GIT.md"
    if git_path.is_file():
        git_text = git_path.read_text(encoding="utf-8")
        for token in ("feat/", "fix/", "refactor/", "docs/", "test/", "ci/", "scripts.quality storage"):
            if token not in git_text:
                violations.append(
                    Violation("docs/workflows/GIT.md", 1, "workflow-content", f"missing required Git/cleanup rule {token!r}")
                )
    return violations


def check_no_hardcoded_models(source: str, rel_path: str) -> list[Violation]:
    """Flag hardcoded model names or versions in workflow/agent rules."""
    violations: list[Violation] = []
    for line_number, line, in_fence in iter_markdown_lines(source):
        if in_fence:
            continue
        match = HARDCODED_MODEL_RE.search(line)
        if match:
            violations.append(
                Violation(
                    path=rel_path,
                    line=line_number,
                    check="hardcoded-model",
                    detail=f"hardcoded model identifier {match.group(0)!r} forbidden in workflow rules",
                )
            )
    return violations


def scan_docs(root: Path = ROOT) -> list[Violation]:
    """Run documentation link, anchor, structure, formatting, and model-policy checks."""
    anchors_cache: dict[str, set[str]] = {}
    violations: list[Violation] = []

    for rel_path in _iter_maintained_markdown(root):
        source = (root / rel_path).read_text(encoding="utf-8")
        anchors_cache[rel_path] = extract_anchors(source)
        violations.extend(check_relative_links_and_anchors(source, rel_path, root, anchors_cache))
        if rel_path in SINGLE_LINE_PROSE_PATHS:
            violations.extend(check_single_line_prose(source, rel_path))
        if rel_path in HARDCODED_MODEL_RULE_PATHS:
            violations.extend(check_no_hardcoded_models(source, rel_path))

    violations.extend(_check_workflow_structure(root, anchors_cache))
    return sorted(violations, key=lambda v: (v.path, v.line, v.check, v.detail))
