"""Validate project skills, metadata, references, and cross-platform Spec Kit scripts."""

from __future__ import annotations

import os
import re
from pathlib import Path

from . import (
    ROOT,
    Violation,
    check_relative_links_and_anchors,
    check_single_line_prose,
    extract_anchors,
    iter_markdown_lines,
)
from .docs import check_no_hardcoded_models

EXPECTED_PROJECT_SKILLS: tuple[str, ...] = (
    "documentation-editorial",
    "feature-pr",
    "speckit-analyze",
    "speckit-checklist",
    "speckit-clarify",
    "speckit-constitution",
    "speckit-converge",
    "speckit-implement",
    "speckit-plan",
    "speckit-specify",
    "speckit-tasks",
)

SPECKIT_SCRIPT_NAMES: tuple[str, ...] = (
    "common",
    "check-prerequisites",
    "create-new-feature",
    "resolve-template",
    "setup-plan",
    "setup-tasks",
)

SPECIFY_SCRIPT_REF_RE = re.compile(r"\.specify/scripts/(?:bash|powershell)/[A-Za-z0-9_.-]+\.(?:sh|ps1)")


def parse_frontmatter(source: str) -> dict[str, str] | None:
    """Parse simple top-level YAML frontmatter key/value pairs without external packages."""
    lines = source.splitlines()
    if not lines or lines[0].strip() != "---":
        return None
    end_idx = None
    for idx in range(1, len(lines)):
        if lines[idx].strip() == "---":
            end_idx = idx
            break
    if end_idx is None:
        return None

    fields: dict[str, str] = {}
    for line in lines[1:end_idx]:
        if not line.strip() or line.lstrip().startswith("#") or line[0].isspace():
            continue
        if ":" not in line:
            continue
        key, raw_val = line.split(":", 1)
        val = raw_val.strip()
        if len(val) >= 2 and val[0] == val[-1] and val[0] in ("'", '"'):
            val = val[1:-1]
        fields[key.strip()] = val
    return fields


def _check_skill_dir(
    skill_dir: Path,
    root: Path,
    anchors_cache: dict[str, set[str]],
) -> list[Violation]:
    violations: list[Violation] = []
    skill_name = skill_dir.name
    skill_md = skill_dir / "SKILL.md"
    if not skill_md.is_file():
        return [
            Violation(
                skill_dir.relative_to(root).as_posix(),
                1,
                "skill-missing-file",
                f"skill directory {skill_name!r} missing SKILL.md",
            )
        ]

    rel_skill_md = skill_md.relative_to(root).as_posix()
    source = skill_md.read_text(encoding="utf-8")
    anchors_cache[rel_skill_md] = extract_anchors(source)

    fm = parse_frontmatter(source)
    if fm is None:
        violations.append(
            Violation(rel_skill_md, 1, "skill-metadata", "missing YAML frontmatter block")
        )
    else:
        fm_name = fm.get("name", "").strip()
        fm_desc = fm.get("description", "").strip()
        if not fm_name:
            violations.append(
                Violation(rel_skill_md, 1, "skill-metadata", "frontmatter missing non-empty 'name'")
            )
        elif fm_name != skill_name:
            violations.append(
                Violation(
                    rel_skill_md,
                    1,
                    "skill-name-mismatch",
                    f"frontmatter name {fm_name!r} does not match directory {skill_name!r}",
                )
            )
        if not fm_desc:
            violations.append(
                Violation(rel_skill_md, 1, "skill-metadata", "frontmatter missing non-empty 'description'")
            )

    violations.extend(check_relative_links_and_anchors(source, rel_skill_md, root, anchors_cache))
    violations.extend(check_no_hardcoded_models(source, rel_skill_md))
    if skill_name in ("documentation-editorial", "feature-pr"):
        violations.extend(check_single_line_prose(source, rel_skill_md))
        if "Automated-Web-Vulnerability" not in source or "MIT" not in source:
            violations.append(
                Violation(
                    rel_skill_md,
                    1,
                    "skill-attribution",
                    "adapted skill must preserve source attribution and MIT license notice",
                )
            )

    refs_dir = skill_dir / "references"
    if refs_dir.is_dir():
        for ref_file in sorted(refs_dir.rglob("*.md")):
            rel_from_skill = ref_file.relative_to(skill_dir).as_posix()
            rel_ref = ref_file.relative_to(root).as_posix()
            if rel_from_skill not in source:
                violations.append(
                    Violation(
                        rel_skill_md,
                        1,
                        "skill-unlinked-reference",
                        f"reference file {rel_from_skill!r} is not linked from SKILL.md",
                    )
                )
            ref_src = ref_file.read_text(encoding="utf-8")
            anchors_cache[rel_ref] = extract_anchors(ref_src)
            violations.extend(check_relative_links_and_anchors(ref_src, rel_ref, root, anchors_cache))
            violations.extend(check_no_hardcoded_models(ref_src, rel_ref))
            if skill_name == "documentation-editorial":
                violations.extend(check_single_line_prose(ref_src, rel_ref))

    has_bash = False
    has_ps = False
    for line_number, line, in_fence in iter_markdown_lines(source):
        if in_fence:
            continue
        for match in SPECIFY_SCRIPT_REF_RE.finditer(line):
            script_rel = match.group(0)
            if script_rel.endswith(".sh"):
                has_bash = True
            elif script_rel.endswith(".ps1"):
                has_ps = True
            if not (root / script_rel).is_file():
                violations.append(
                    Violation(
                        rel_skill_md,
                        line_number,
                        "skill-script-path",
                        f"referenced Spec Kit script {script_rel!r} does not exist",
                    )
                )

    if skill_name.startswith("speckit-") and (has_bash != has_ps):
        violations.append(
            Violation(
                rel_skill_md,
                1,
                "skill-cross-platform",
                "speckit skill must document both bash (.sh) and PowerShell (.ps1) script invocations",
            )
        )

    return violations


def _check_speckit_scripts(root: Path) -> list[Violation]:
    violations: list[Violation] = []
    bash_dir = root / ".specify/scripts/bash"
    ps_dir = root / ".specify/scripts/powershell"

    for base in SPECKIT_SCRIPT_NAMES:
        sh_path = bash_dir / f"{base}.sh"
        ps_path = ps_dir / f"{base}.ps1"
        if not sh_path.is_file():
            violations.append(
                Violation(
                    sh_path.relative_to(root).as_posix(),
                    1,
                    "speckit-script-missing",
                    f"missing Linux/POSIX Bash script {sh_path.name}",
                )
            )
        else:
            first_line = sh_path.read_text(encoding="utf-8").splitlines()[:1]
            if not first_line or not first_line[0].startswith("#!/usr/bin/env bash"):
                violations.append(
                    Violation(
                        sh_path.relative_to(root).as_posix(),
                        1,
                        "speckit-script-shebang",
                        "Bash script must begin with '#!/usr/bin/env bash'",
                    )
                )
            if os.name == "posix" and not os.access(sh_path, os.X_OK):
                violations.append(
                    Violation(
                        sh_path.relative_to(root).as_posix(),
                        1,
                        "speckit-script-mode",
                        "Bash script must be executable (+x)",
                    )
                )
        if not ps_path.is_file():
            violations.append(
                Violation(
                    ps_path.relative_to(root).as_posix(),
                    1,
                    "speckit-script-missing",
                    f"missing Windows PowerShell script {ps_path.name}",
                )
            )
    return violations


def scan_skills(
    root: Path = ROOT,
    required_skills: tuple[str, ...] = EXPECTED_PROJECT_SKILLS,
) -> list[Violation]:
    """Validate project skills under .agents/skills/ and Spec Kit cross-platform scripts."""
    skills_root = root / ".agents/skills"
    if not skills_root.is_dir():
        return [Violation(".agents/skills", 1, "skills-dir-missing", "missing .agents/skills directory")]

    anchors_cache: dict[str, set[str]] = {}
    violations: list[Violation] = []

    present_dirs = {p.name: p for p in sorted(skills_root.iterdir()) if p.is_dir()}
    for required in required_skills:
        if required not in present_dirs:
            violations.append(
                Violation(
                    f".agents/skills/{required}",
                    1,
                    "skill-missing",
                    f"expected project skill {required!r} is missing",
                )
            )

    for skill_dir in present_dirs.values():
        violations.extend(_check_skill_dir(skill_dir, root, anchors_cache))

    violations.extend(_check_speckit_scripts(root))
    return sorted(violations, key=lambda v: (v.path, v.line, v.check, v.detail))
