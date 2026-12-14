---
name: "documentation-editorial"
description: "Author, selectively edit, review, and synchronize maintained project documentation (workflows, specs, ADRs, roadmap, and project skills) against the Cargo workspace, CLI/TUI, SQLite/EPUB contracts, and evidence integrity rules. Use when creating, updating, or reviewing docs/ or .agents/skills/. Do not use for product code generation or unapproved edits to top-level README.md/banners."
metadata:
  author: "novel-translate-cli"
  source: "Tsuru-chan/Automated-Web-Vulnerability@6e77a41c618760b6aa51c4c644c2419947a53c1"
  license: "MIT"
---

# Documentation Editorial Skill

## Purpose

Use this skill when creating, selectively editing, reviewing, or synchronizing maintained repository documentation (`AGENTS.md`, `docs/README.md`, `docs/workflows/`, `docs/spec/`, `docs/design/`, `docs/decisions/`, `docs/roadmap/`, and `.agents/skills/`), or when preparing an Owner-approved update to `README.md`.

Repository rules in [AGENTS.md](../../../AGENTS.md) and [DEVELOPMENT.md](../../../docs/workflows/DEVELOPMENT.md) remain authoritative. Respect the Owner approval gate on `README.md` and banner assets before making edits to those files.

## Core Invariants

1. **Verify from the repository before writing.** Confirm workspace crates, dependencies, CLI flags, SQLite schema/migrations, EPUB logic, and tests against actual source files rather than memory.
2. **One authoritative home per fact.** Keep detailed rules and specifications in their owning document (`AGENTS.md`, `DEVELOPMENT.md`, `GIT.md`, `SPEC_KIT.md`, `TEST_STRATEGY.md`, `docs/spec/`, `docs/decisions/`) and cross-link instead of repeating multi-paragraph policies.
3. **Edit selectively, not mechanically.** Preserve accurate prose, approved requirements, historical receipts, and table structures; change only passages with factual, structural, terminological, or workflow defects.
4. **Keep evidence boundaries honest.** Never change historical numbers, commit SHAs, digests, review verdicts, or acceptance gates to fit newer edits, and never infer completion from directory layout or test counts alone.
5. **Preserve traceability identifiers.** Retain task IDs (`P03-T01`), checkpoint IDs (`P03-CP01`), AC/TC IDs, ADR IDs, and `Q01–Q36` decision IDs wherever traceability requires them.
6. **Respect private vs publishable boundaries.** Never copy or stage private `PLAN.md`, `PLAN.history.md`, `.docs/`, or `docs/roadmap/evidence/` content into published documents.

## Reference Loading Guide

Load **only** the reference file(s) needed for the active task; do not load all references for small targeted fixes:

| Reference file | Responsibility | When to load |
|---|---|---|
| [references/document-types.md](references/document-types.md) | Document roles, reader audiences, authority boundaries, anti-duplication | Changing document scope, creating/reorganizing docs, or checking `README.md` vs `docs/` ownership |
| [references/code-verification.md](references/code-verification.md) | Verifying Cargo workspace, CLI, TUI, SQLite, EPUB, and tests | Documenting or checking implemented behavior, flags, boundaries, or commands |
| [references/evidence-integrity.md](references/evidence-integrity.md) | Evidence boundaries, specs vs drafts vs implementation vs acceptance | Editing `spec/`, `decisions/`, `roadmap/`, or test/acceptance claims |
| [references/style-and-bilingual.md](references/style-and-bilingual.md) | Natural Vietnamese phrasing, EN–VI parity, Markdown single-line prose | Drafting or refining prose, terminology, or bilingual synchronization |
| [references/review-checklist.md](references/review-checklist.md) | Editorial review, `scripts.quality` checks, links, and diff scope | Auditing completed documentation changes before handoff or commit |

## Six-Step Workflow

### Step 1 — Identify Document Type, Purpose, and Audience

Read [AGENTS.md](../../../AGENTS.md) and [docs/README.md](../../../docs/README.md). Check [references/document-types.md](references/document-types.md) if changing scope or structure, and verify whether the target file is Owner-gated (`README.md`, banners) or private (`PLAN.md`, `docs/roadmap/evidence/`).

### Step 2 — Identify Authoritative Sources

Determine the primary source of truth for the topic: approved specifications (`docs/spec/`), effective ADRs (`docs/decisions/`), roadmap and graph (`docs/roadmap/ROADMAP.md`, `docs/roadmap/PARALLEL_TASKS.json`), or workflow guides (`docs/workflows/`). Keep proposals and draft SQL distinct from approved decisions.

### Step 3 — Verify Implementation, Tests, CLI, and Config

When the task references implemented system behavior, crate boundaries, CLI options, or quality tooling, follow [references/code-verification.md](references/code-verification.md) to verify the exact current source and command output.

### Step 4 — Edit Selectively

Apply focused edits within the document's assigned role. Follow [references/evidence-integrity.md](references/evidence-integrity.md) to protect historical records and acceptance claims, and [references/style-and-bilingual.md](references/style-and-bilingual.md) to write natural Vietnamese/English prose with each new Markdown prose paragraph on one physical line (preserving tables and code blocks).

### Step 5 — Synchronize Related Documents

Update cross-referenced documents whose statements are directly affected (for example `AGENTS.md` ↔ `docs/workflows/*`, `docs/README.md`, or paired sections in `ROADMAP.md` and `phases/`), keeping `PARALLEL_TASKS.json` and AC/TC contracts untouched unless explicitly in scope.

### Step 6 — Validate Meaning, Links, and Publication Scope

Follow [references/review-checklist.md](references/review-checklist.md), run `python3 -m scripts.quality` (`py -3 -m scripts.quality` on Windows), inspect `git status` and `git diff`, and confirm no broken links, missing anchors, `.gitignore` leaks, or unapproved `README.md`/banner changes remain.

## Attribution and License

Adapted from `skills/documentation-editorial` in `Tsuru-chan/Automated-Web-Vulnerability` at commit `6e77a41c618760b6aa51c4c644c2419947a53c1` under the MIT License (`Copyright (c) 2026 Tsuru-chan`).
