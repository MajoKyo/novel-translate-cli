"""Cross-platform Spec Kit scenario runner and Linux/Windows parity verifier."""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from scripts.quality import ROOT

TEMPLATES_TO_CHECK = (
    "spec-template",
    "plan-template",
    "tasks-template",
    "checklist-template",
    "compact-task-template",
    "constitution-template",
)

UNICODE_FEATURE_DIR = "docs/roadmap/evidence/phase-03/phiếu thử nghiệm/r01"
NOPERSIST_FEATURE_DIR = "docs/roadmap/evidence/phase-03/không ghi/r01"


def _copy_specify_project(dest: Path) -> None:
    shutil.copytree(ROOT / ".specify", dest / ".specify")
    feature_json = dest / ".specify/feature.json"
    if feature_json.exists():
        feature_json.unlink()


def _normalize_text(text: str) -> str:
    return text.replace("\r\n", "\n")


def _normalize_rel(path_str: str, repo_root: Path) -> str:
    p = Path(path_str)
    try:
        rel = p.resolve(strict=False).relative_to(repo_root.resolve(strict=False))
        return rel.as_posix()
    except ValueError:
        return path_str.replace("\\", "/")


def _run_script(
    platform: str,
    repo_root: Path,
    script_stem: str,
    args: list[str],
    extra_env: dict[str, str] | None = None,
) -> subprocess.CompletedProcess[str]:
    env = os.environ.copy()
    env["SPECIFY_INIT_DIR"] = str(repo_root)
    if extra_env:
        env.update(extra_env)

    if platform == "linux":
        script_path = repo_root / f".specify/scripts/bash/{script_stem}.sh"
        cmd = ["bash", str(script_path), *args]
    elif platform == "windows":
        script_path = repo_root / f".specify/scripts/powershell/{script_stem}.ps1"
        shell_bin = "pwsh" if shutil.which("pwsh") else "powershell"
        cmd = [shell_bin, "-NoProfile", "-File", str(script_path), *args]
    else:
        raise ValueError(f"unsupported platform {platform!r}")

    return subprocess.run(
        cmd,
        cwd=repo_root,
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    )


def run_scenarios(platform: str) -> dict:
    """Execute cross-platform Spec Kit scenarios and return normalized results."""
    json_flag = "--json" if platform == "linux" else "-Json"
    paths_only_flag = "--paths-only" if platform == "linux" else "-PathsOnly"
    require_spec_flag = "--require-spec" if platform == "linux" else "-RequireSpec"
    require_tasks_flag = "--require-tasks" if platform == "linux" else "-RequireTasks"
    include_tasks_flag = "--include-tasks" if platform == "linux" else "-IncludeTasks"
    template_flag = "--template" if platform == "linux" else "-Template"
    dry_run_flag = "--dry-run" if platform == "linux" else "-DryRun"
    short_name_flag = "--short-name" if platform == "linux" else "-ShortName"

    results: dict[str, object] = {"templates": {}, "unicode_workflow": {}, "no_persist": {}, "dry_run": {}}

    # 1. Template resolution (including project overrides)
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp).resolve() / "project with spaces"
        _copy_specify_project(repo)
        templates_out: dict[str, str] = {}
        for tmpl in TEMPLATES_TO_CHECK:
            proc = _run_script(platform, repo, "resolve-template", [tmpl, json_flag])
            payload = json.loads(proc.stdout)
            assert payload["TEMPLATE_NAME"] == tmpl
            templates_out[tmpl] = _normalize_text(payload["TEMPLATE_CONTENT"])
        results["templates"] = templates_out

    # 2. Unicode + spaces feature directory workflow (SK-03)
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp).resolve() / "không gian làm việc"
        _copy_specify_project(repo)
        env = {"SPECIFY_FEATURE_DIRECTORY": UNICODE_FEATURE_DIR}

        setup_plan = json.loads(
            _run_script(platform, repo, "setup-plan", [json_flag], env).stdout
        )
        feature_dir = Path(setup_plan["FEATURE_DIR"])
        (feature_dir / "spec.md").write_text("# Spec\n", encoding="utf-8")
        (feature_dir / "tasks.md").write_text("- [ ] T001 Test\n", encoding="utf-8")
        (feature_dir / "research.md").write_text("# Research\n", encoding="utf-8")

        setup_tasks = json.loads(
            _run_script(platform, repo, "setup-tasks", [json_flag], env).stdout
        )
        prereq = json.loads(
            _run_script(
                platform,
                repo,
                "check-prerequisites",
                [json_flag, require_spec_flag, require_tasks_flag, include_tasks_flag],
                env,
            ).stdout
        )
        prereq_tmpl = json.loads(
            _run_script(
                platform,
                repo,
                "check-prerequisites",
                [json_flag, template_flag, "checklist-template"],
                env,
            ).stdout
        )

        results["unicode_workflow"] = {
            "setup_plan": {
                "BRANCH": setup_plan["BRANCH"],
                "FEATURE_DIR": _normalize_rel(setup_plan["FEATURE_DIR"], repo),
                "FEATURE_SPEC": _normalize_rel(setup_plan["FEATURE_SPEC"], repo),
                "IMPL_PLAN": _normalize_rel(setup_plan["IMPL_PLAN"], repo),
            },
            "setup_tasks": {
                "FEATURE_DIR": _normalize_rel(setup_tasks["FEATURE_DIR"], repo),
                "AVAILABLE_DOCS": sorted(setup_tasks["AVAILABLE_DOCS"]),
                "TASKS_TEMPLATE": _normalize_rel(setup_tasks["TASKS_TEMPLATE"], repo),
                "TASKS_TEMPLATE_CONTENT": _normalize_text(setup_tasks["TASKS_TEMPLATE_CONTENT"]),
            },
            "prereq": {
                "FEATURE_DIR": _normalize_rel(prereq["FEATURE_DIR"], repo),
                "AVAILABLE_DOCS": sorted(prereq["AVAILABLE_DOCS"]),
            },
            "prereq_template": {
                "FEATURE_DIR": _normalize_rel(prereq_tmpl["FEATURE_DIR"], repo),
                "AVAILABLE_DOCS": sorted(prereq_tmpl["AVAILABLE_DOCS"]),
                "TEMPLATE_CONTENT": _normalize_text(prereq_tmpl["TEMPLATE_CONTENT"]),
            },
        }

    # 3. Read-only SPECIFY_FEATURE_NO_PERSIST=1 and --paths-only (SK-04)
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp).resolve() / "no persist test"
        _copy_specify_project(repo)
        target_dir = repo / NOPERSIST_FEATURE_DIR
        target_dir.mkdir(parents=True)
        (target_dir / "spec.md").write_text("# Spec\n", encoding="utf-8")
        (target_dir / "plan.md").write_text("# Plan\n", encoding="utf-8")
        (target_dir / "tasks.md").write_text("- [ ] T001\n", encoding="utf-8")

        fj = repo / ".specify/feature.json"
        self_env = {
            "SPECIFY_FEATURE_DIRECTORY": NOPERSIST_FEATURE_DIR,
            "SPECIFY_FEATURE_NO_PERSIST": "1",
        }
        paths_only_out = json.loads(
            _run_script(platform, repo, "check-prerequisites", [json_flag, paths_only_flag], {"SPECIFY_FEATURE_DIRECTORY": NOPERSIST_FEATURE_DIR}).stdout
        )
        absent_after_paths_only = not fj.exists()

        analyze_out = json.loads(
            _run_script(
                platform,
                repo,
                "check-prerequisites",
                [json_flag, require_spec_flag, require_tasks_flag, include_tasks_flag],
                self_env,
            ).stdout
        )
        absent_after_no_persist = not fj.exists()

        pinned_bytes = '{"feature_directory":"pinned/existing"}\n'
        fj.write_text(pinned_bytes, encoding="utf-8")
        _run_script(
            platform,
            repo,
            "check-prerequisites",
            [json_flag, require_spec_flag, require_tasks_flag, include_tasks_flag],
            self_env,
        )
        preserved_existing = fj.read_text(encoding="utf-8") == pinned_bytes

        results["no_persist"] = {
            "paths_only_branch": paths_only_out["BRANCH"],
            "paths_only_feature_dir": _normalize_rel(paths_only_out["FEATURE_DIR"], repo),
            "analyze_feature_dir": _normalize_rel(analyze_out["FEATURE_DIR"], repo),
            "absent_after_paths_only": absent_after_paths_only,
            "absent_after_no_persist": absent_after_no_persist,
            "preserved_existing": preserved_existing,
        }

    # 4. Dry-run create-new-feature parity
    with tempfile.TemporaryDirectory() as tmp:
        repo = Path(tmp).resolve() / "dry run repo"
        _copy_specify_project(repo)
        proc = _run_script(
            platform,
            repo,
            "create-new-feature",
            [json_flag, dry_run_flag, short_name_flag, "agent-workflow-test", "Test spec feature"],
        )
        payload = json.loads(proc.stdout)
        results["dry_run"] = {
            "BRANCH_NAME": payload["BRANCH_NAME"],
            "FEATURE_NUM": payload["FEATURE_NUM"],
            "SPEC_FILE": _normalize_rel(payload["SPEC_FILE"], repo),
            "DRY_RUN": bool(payload.get("DRY_RUN")),
        }

    return results


def compare_results(left: dict, right: dict) -> list[str]:
    """Compare normalized scenario payloads from two platforms."""
    diffs: list[str] = []
    for key in ("templates", "unicode_workflow", "no_persist", "dry_run"):
        if left.get(key) != right.get(key):
            diffs.append(f"mismatch in section {key!r}:\n  left={left.get(key)}\n  right={right.get(key)}")
    return diffs


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run or compare Spec Kit cross-platform scenarios.")
    sub = parser.add_subparsers(dest="cmd", required=True)

    run_p = sub.add_parser("run")
    run_p.add_argument("--platform", choices=("linux", "windows"), required=True)
    run_p.add_argument("--output", type=Path, required=True)

    cmp_p = sub.add_parser("compare")
    cmp_p.add_argument("left", type=Path)
    cmp_p.add_argument("right", type=Path)

    args = parser.parse_args(argv)
    if args.cmd == "run":
        data = run_scenarios(args.platform)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(data, indent=2, ensure_ascii=False), encoding="utf-8")
        print(f"Wrote {args.platform} Spec Kit results to {args.output}")
        return 0

    left = json.loads(args.left.read_text(encoding="utf-8"))
    right = json.loads(args.right.read_text(encoding="utf-8"))
    diffs = compare_results(left, right)
    if diffs:
        for diff in diffs:
            print(diff, file=sys.stderr)
        return 1
    print("Linux and Windows Spec Kit compatibility check passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
