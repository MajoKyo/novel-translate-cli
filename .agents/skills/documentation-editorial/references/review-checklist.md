# Documentation Review Checklist

Complete editorial review before running automated checks, and run automated checks before handoff or commit.

## 1. Editorial Acceptance Review

- **Document responsibility:** Changes fit the file's owning role in [document-types.md](document-types.md) without duplicating policies that live elsewhere.
- **Owner gates respected:** Top-level `README.md` and banner assets were not edited without exact Owner approval.
- **Fact verification:** Crate names, commands, file paths, flags, and counts match current source files and verified tool output.
- **Evidence integrity:** Historical evidence, receipts, commit SHAs, AC/TC contracts, `PARALLEL_TASKS.json`, and GO-FINAL rules remain intact.
- **Terminology and style:** Natural Vietnamese/English prose without AI-style filler, mechanical calques, or multi-line prose wrapping in newly edited paragraphs.
- **Role alignment:** Workflow wording supports both `A/B` and `O/A/B` without hardcoding specific model names or versions.

## 2. Automated Validation

Run from repository root:

```bash
python3 -m scripts.quality
```

On Windows, run `py -3 -m scripts.quality`. Confirm zero violations across `docs`, `skills`, `roadmap`, and `ignore`.

## 3. Diff and Private Scope Audit

Inspect `git status` and `git diff` to confirm:

- Only authorized files in the task scope were modified or added.
- No private files (`PLAN.md`, `PLAN.history.md`, `.docs/`, `docs/roadmap/evidence/`, secrets, EPUBs, workspaces, `scratch/`, `target/`) are staged or accidentally un-ignored.
- Line endings match `.gitattributes` (`LF`).
