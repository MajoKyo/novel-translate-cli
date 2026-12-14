"""Validate .gitignore rules against workspace source paths and private files."""

from __future__ import annotations

import subprocess
from pathlib import Path

from . import ROOT, Violation

MUST_NOT_IGNORE: tuple[str, ...] = (
    "crates/nt-application/src/volume_editor.rs",
    "crates/nt-domain/src/glossary.rs",
    "crates/nt-storage/src/volume_store.rs",
    "crates/nt-application/tests/volume_regression.rs",
    "crates/nt-domain/src/volume_import.rs",
    "crates/nt-domain/src/glossary/mod.rs",
    "apps/novel-translate/src/volume_command.rs",
    ".agents/skills/documentation-editorial/SKILL.md",
    ".agents/skills/documentation-editorial/references/glossary_notes.md",
    ".agents/skills/feature-pr/SKILL.md",
    ".specify/scripts/bash/common.sh",
    ".github/workflows/agent-workflow.yml",
    "docs/workflows/DEVELOPMENT.md",
    "docs/spec/glossary_reference.md",
)

MUST_IGNORE: tuple[str, ...] = (
    "PLAN.md",
    "PLAN.history.md",
    ".docs/notes.md",
    "docs/roadmap/evidence/phase-03/P03-CP01.handoff-r01.md",
    "sample.epub",
    "novels/Vol01/chapter1.epub",
    "workspace/state.db",
    "workspace-laptop/state.db",
    ".novel-translate/db.sqlite",
    ".translation_work/draft.md",
    "skills/personal/SKILL.md",
    "Skills/personal/SKILL.md",
    "scratch/checkpoints/P03-CP01/exec-01/target/debug/app",
    "target/debug/novel-translate-cli",
    ".env",
    ".env.local",
    ".specify/feature.json",
    "Vol01.txt",
    "my_glossary.md",
    "quy_uoc.md",
    "xung_ho.md",
    "rezero_notes.txt",
)

BROAD_UNANCHORED_LINES = frozenset(
    {
        "[Vv]ol*",
        "*glossary*",
        "*Glossary*",
        "*quy_uoc*",
        "*xung_ho*",
        "*rezero*",
        "*ReZero*",
        "*re_zero*",
        "*Re_Zero*",
        "*re-zero*",
        "*Re-Zero*",
    }
)


def _git_check_ignore(root: Path, paths: tuple[str, ...]) -> tuple[dict[str, str], str | None]:
    payload = "\0".join(paths) + "\0"
    try:
        proc = subprocess.run(
            ["git", "check-ignore", "--no-index", "-v", "-z", "--stdin"],
            cwd=root,
            input=payload.encode("utf-8"),
            capture_output=True,
            check=False,
        )
    except OSError as exc:
        return {}, str(exc)

    if proc.returncode not in (0, 1):
        stderr = proc.stderr.decode("utf-8", errors="replace").strip()
        return {}, stderr or f"git check-ignore failed with code {proc.returncode}"

    tokens = proc.stdout.decode("utf-8", errors="replace").split("\0")
    matched: dict[str, str] = {}
    idx = 0
    # -v -z outputs tuples of 4 NUL-separated fields: source, linenum, pattern, pathname
    while idx + 3 < len(tokens):
        source = tokens[idx]
        linenum = tokens[idx + 1]
        pattern = tokens[idx + 2]
        pathname = tokens[idx + 3]
        idx += 4
        if pathname:
            matched[pathname] = f"{source}:{linenum} ({pattern})"
    return matched, None


def scan_ignore(root: Path = ROOT) -> list[Violation]:
    """Verify .gitignore allows valid workspace/skill/doc files while ignoring private data."""
    gitignore_path = root / ".gitignore"
    if not gitignore_path.is_file():
        return [Violation(".gitignore", 1, "ignore-missing", "missing .gitignore")]

    violations: list[Violation] = []
    for line_number, line in enumerate(gitignore_path.read_text(encoding="utf-8").splitlines(), 1):
        stripped = line.strip()
        if stripped in BROAD_UNANCHORED_LINES:
            violations.append(
                Violation(
                    ".gitignore",
                    line_number,
                    "ignore-broad-pattern",
                    f"unanchored personal pattern {stripped!r} risks hiding valid Rust/doc/skill files",
                )
            )

    all_paths = MUST_NOT_IGNORE + MUST_IGNORE
    matched, error = _git_check_ignore(root, all_paths)
    if error is not None:
        violations.append(Violation(".gitignore", 1, "ignore-git-error", error))
        return violations

    for path in MUST_NOT_IGNORE:
        if path in matched:
            violations.append(
                Violation(
                    ".gitignore",
                    1,
                    "ignore-false-positive",
                    f"valid project path {path!r} is ignored by {matched[path]}",
                )
            )

    for path in MUST_IGNORE:
        if path not in matched:
            violations.append(
                Violation(
                    ".gitignore",
                    1,
                    "ignore-missing-protection",
                    f"private/generated path {path!r} is NOT ignored",
                )
            )

    return sorted(violations, key=lambda v: (v.path, v.line, v.check, v.detail))
