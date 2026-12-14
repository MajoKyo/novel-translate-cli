"""Repository workflow, documentation, skill, roadmap, ignore, and storage checks."""

from __future__ import annotations

import os
import re
import unicodedata
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable

ROOT = Path(__file__).resolve().parents[2]

FENCE_OPEN_RE = re.compile(r"^\s*(`{3,}|~{3,})(.*)$")
HEADING_RE = re.compile(r"^(#{1,6})\s+(.*)$")
HTML_ANCHOR_RE = re.compile(r"<a\s+[^>]*(?:id|name)\s*=\s*[\"']([^\"']+)[\"']", re.I)
MARKDOWN_LINK_RE = re.compile(r"(?<!!)\[([^\]]+)\]\(([^)]+)\)")
INLINE_CODE_RE = re.compile(r"`[^`]+`")
ORDERED_LIST_RE = re.compile(r"^\d+[.)]\s")
LINK_DEF_RE = re.compile(r"^\[[^\]]+\]:\s")
LINK_TITLE_RE = re.compile(r'\s+(["\']).*\1$')

EXTERNAL_LINK_PREFIXES = ("http://", "https://", "mailto:", "file://", "data:")
MARKDOWN_SUFFIXES = frozenset({".md", ".markdown"})


@dataclass(frozen=True)
class Violation:
    """Single validation violation reported by scripts.quality."""

    path: str
    line: int
    check: str
    detail: str

    def render(self) -> str:
        """Render a concise single-line diagnostic."""
        return f"{self.path}:{self.line} [{self.check}]: {self.detail}"


def frontmatter_end_line(lines: list[str]) -> int:
    """Return 1-based closing line of YAML frontmatter, or 0 if absent."""
    if not lines or lines[0].strip() != "---":
        return 0
    for idx in range(2, len(lines) + 1):
        if lines[idx - 1].strip() == "---":
            return idx
    return 0


def iter_markdown_lines(source: str) -> Iterable[tuple[int, str, bool]]:
    """Yield (line_number, line_text, in_non_prose_block) for Markdown content."""
    lines = source.splitlines()
    fm_end = frontmatter_end_line(lines)
    in_fence = False
    fence_char = ""
    fence_len = 0
    for line_number, line in enumerate(lines, 1):
        if line_number <= fm_end:
            yield line_number, line, True
            continue
        match = FENCE_OPEN_RE.match(line)
        if not in_fence and match:
            marker = match.group(1)
            in_fence = True
            fence_char = marker[0]
            fence_len = len(marker)
            yield line_number, line, True
            continue
        if in_fence and match:
            marker, trailing = match.group(1), match.group(2)
            if marker[0] == fence_char and len(marker) >= fence_len and not trailing.strip():
                yield line_number, line, True
                in_fence = False
                fence_char = ""
                fence_len = 0
                continue
        yield line_number, line, in_fence


def github_slug(text: str) -> str:
    """Convert heading text to a GitHub-compatible anchor slug."""
    cleaned = re.sub(r"<[^>]+>", "", text)
    cleaned = re.sub(r"`([^`]*)`", r"\1", cleaned)
    cleaned = re.sub(r"\[([^\]]+)\]\([^\)]+\)", r"\1", cleaned)
    cleaned = cleaned.strip().lower()
    chars: list[str] = []
    for char in cleaned:
        if char in {" ", "-"}:
            chars.append("-")
        elif char == "_" or unicodedata.category(char).startswith(("L", "N", "M")):
            chars.append(char)
    return "".join(chars)


def extract_anchors(source: str) -> set[str]:
    """Collect heading slugs and explicit HTML <a id/name> anchors outside fences."""
    anchors: set[str] = set()
    seen_counts: dict[str, int] = {}
    for _, line, in_fence in iter_markdown_lines(source):
        if in_fence:
            continue
        for anchor_match in HTML_ANCHOR_RE.finditer(line):
            anchors.add(anchor_match.group(1))
        heading_match = HEADING_RE.match(line.lstrip())
        if heading_match:
            base = github_slug(heading_match.group(2).strip())
            count = seen_counts.get(base, 0)
            seen_counts[base] = count + 1
            anchors.add(base if count == 0 else f"{base}-{count}")
    return anchors


def _clean_link_target(raw_target: str) -> str:
    target = raw_target.strip()
    if target.startswith("<") and ">" in target:
        return target[1 : target.index(">")].strip()
    return LINK_TITLE_RE.sub("", target).strip()


def _anchors_for_path(
    rel_path: str,
    root: Path,
    anchors_cache: dict[str, set[str]],
) -> set[str]:
    if rel_path not in anchors_cache:
        full_path = root / rel_path
        if full_path.is_file():
            anchors_cache[rel_path] = extract_anchors(full_path.read_text(encoding="utf-8"))
        else:
            anchors_cache[rel_path] = set()
    return anchors_cache[rel_path]


def check_relative_links_and_anchors(
    source: str,
    rel_path: str,
    root: Path,
    anchors_cache: dict[str, set[str]],
) -> list[Violation]:
    """Verify relative file links exist and Markdown heading/HTML anchors resolve."""
    if rel_path not in anchors_cache:
        anchors_cache[rel_path] = extract_anchors(source)

    violations: list[Violation] = []
    current_dir = os.path.dirname(rel_path)
    for line_number, line, in_fence in iter_markdown_lines(source):
        if in_fence:
            continue
        for match in MARKDOWN_LINK_RE.finditer(INLINE_CODE_RE.sub("", line)):
            target = _clean_link_target(match.group(2))
            if not target or target.startswith(EXTERNAL_LINK_PREFIXES):
                continue
            path_part, has_hash, anchor = target.partition("#")
            if not path_part:
                if anchor and anchor not in _anchors_for_path(rel_path, root, anchors_cache):
                    violations.append(
                        Violation(
                            path=rel_path,
                            line=line_number,
                            check="relative-anchor",
                            detail=f"missing same-file anchor #{anchor}",
                        )
                    )
                continue

            resolved = os.path.normpath(os.path.join(current_dir, path_part)).replace("\\", "/")
            if resolved.startswith("../") or resolved == "..":
                violations.append(
                    Violation(
                        path=rel_path,
                        line=line_number,
                        check="relative-link",
                        detail=f"link escapes repository root: {target}",
                    )
                )
                continue

            target_path = root / resolved
            if not target_path.exists():
                violations.append(
                    Violation(
                        path=rel_path,
                        line=line_number,
                        check="relative-link",
                        detail=f"missing target {resolved!r} referenced by {target!r}",
                    )
                )
                continue

            if has_hash and anchor and target_path.is_file() and target_path.suffix.lower() in MARKDOWN_SUFFIXES:
                if anchor not in _anchors_for_path(resolved, root, anchors_cache):
                    violations.append(
                        Violation(
                            path=rel_path,
                            line=line_number,
                            check="relative-anchor",
                            detail=f"missing anchor #{anchor} in {resolved}",
                        )
                    )
    return violations


def _is_non_prose_line(line: str) -> bool:
    stripped = line.strip()
    if not stripped:
        return True
    if stripped.startswith(("#", "|", "-", "*", ">", "---", "===", "<!--", "<a ")):
        return True
    if ORDERED_LIST_RE.match(stripped) is not None:
        return True
    if LINK_DEF_RE.match(stripped) is not None:
        return True
    return False


def check_single_line_prose(source: str, rel_path: str) -> list[Violation]:
    """Ensure every Markdown prose paragraph sits on one physical line."""
    violations: list[Violation] = []
    previous_was_prose = False
    for line_number, line, in_fence in iter_markdown_lines(source):
        if in_fence or _is_non_prose_line(line):
            previous_was_prose = False
            continue
        if previous_was_prose:
            violations.append(
                Violation(
                    path=rel_path,
                    line=line_number,
                    check="single-line-prose",
                    detail="prose paragraph spans multiple physical lines; keep each paragraph on one line",
                )
            )
        previous_was_prose = True
    return violations
