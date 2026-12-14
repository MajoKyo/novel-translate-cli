"""CLI entrypoint for novel-translate-cli workflow quality and storage checks."""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

from . import ROOT, docs, ignore, roadmap, skills, storage

STATIC_CHECKS = (
    ("docs", "Documentation", docs.scan_docs),
    ("skills", "Skills", skills.scan_skills),
    ("roadmap", "Roadmap", roadmap.scan_roadmap),
    ("ignore", "Git ignore", ignore.scan_ignore),
)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="python3 -m scripts.quality",
        description="Run static repository workflow checks or read-only storage inventory.",
    )
    parser.add_argument(
        "target",
        nargs="?",
        choices=("all", "docs", "skills", "roadmap", "ignore", "storage"),
        default="all",
        help="Check suite to run (default: static checks without storage)",
    )
    parser.add_argument("--root", type=Path, default=ROOT, help="Repository root path")
    parser.add_argument("--checkpoint", help="Checkpoint ID filter (storage only)")
    parser.add_argument("--json", action="store_true", help="Emit JSON output (storage only)")
    args = parser.parse_args(argv)
    root = args.root.resolve()

    if args.target == "storage":
        return storage.run_storage_cli(root=root, checkpoint=args.checkpoint, as_json=args.json)

    if args.checkpoint or args.json:
        parser.error("--checkpoint and --json are only supported with the 'storage' target")

    failed = False
    for key, label, check_fn in STATIC_CHECKS:
        if args.target not in ("all", key):
            continue
        violations = check_fn(root)
        for violation in violations:
            print(violation.render())
        if violations:
            print(f"{label} check failed: {len(violations)} issue(s).", file=sys.stderr)
            failed = True
        else:
            print(f"{label} check passed.")
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main())
