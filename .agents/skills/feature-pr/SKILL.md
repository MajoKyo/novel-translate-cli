---
name: "feature-pr"
description: "Plan, implement, verify, prepare commits and pull requests, integrate updates, and run post-merge checkpoint cleanup for features, bug fixes, and refactors on rewrite/rust. Supports both A/B and O/A/B coordination models. Do not create branches, Spec Kit files, commits, or PRs when the user only requests read-only research, inspection, or planning."
metadata:
  author: "novel-translate-cli"
  source: "Tsuru-chan/Automated-Web-Vulnerability@6e77a41c618760b6aa51c4c644c2419947a53c1"
  license: "MIT"
---

# Feature PR Skill

## Purpose

Use this workflow when implementing features, fixing bugs, refactoring, preparing commits/PRs, resolving integration conflicts, or completing post-merge verification and checkpoint cleanup in `novel-translate-cli`.

Repository rules in [AGENTS.md](../../../AGENTS.md), [DEVELOPMENT.md](../../../docs/workflows/DEVELOPMENT.md), and [GIT.md](../../../docs/workflows/GIT.md) govern all execution. **Never execute state-changing Git operations or create Spec Kit tickets when the user explicitly asks only for research, inspection, analysis, or planning.**

## Ten-Step Workflow

### Step 1 — Inspect Checkout, Branch, Base, and Working State

Check `git status`, `git branch`, current `HEAD`, [ROADMAP.md](../../../docs/roadmap/ROADMAP.md#current-progress), and merged PRs/commits on `rewrite/rust` (plus local `PLAN.md` only when present for an active turn). Preserve the user's working, staged, untracked, and ignored changes. Verify base `rewrite/rust` and ensure any new branch follows purpose prefixes (`feat/`, `fix/`, `refactor/`, `docs/`, `test/`, `ci/`), while preserving existing `feature/` branches until their tasks complete.

### Step 2 — Identify Role and Root Turn

Confirm whether the session operates under **A/B** (`A` implements and coordinates; `B` reviews) or **O/A/B** (`O` coordinates, manages roadmap progress/Git/candidate/B-selection/cleanup; assigned `A` implements in granted write turns; `B` reviews). Maintain single-writer root ownership and stop background writers/watchers before yielding turns.

### Step 3 — Classify Task Tier and Risk Level

Classify the task under [DEVELOPMENT.md](../../../docs/workflows/DEVELOPMENT.md#workflow-tiers) (`None`, `Compact`, or `Full` Spec Kit; `B`-exempt vs `B`-required). Check [high-risk criteria](../../../docs/workflows/DEVELOPMENT.md#high-risk) (crate boundaries, public API/CLI/JSON/storage format, DB/migrations/recovery, EPUB/translation/revision integrity, security/credentials, provider/budget/execution, acceptance criteria/test quality, agent/CI governance, or data loss risk). When multiple categories apply, use the highest control level.

### Step 4 — Prepare Spec Kit, Dependencies, and Consumers

- Apply the appropriate Spec Kit tier (`SPECIFY_FEATURE_DIRECTORY` pointing to a private directory; `.specify/scripts/bash/` on Linux/POSIX or `.specify/scripts/powershell/` on Windows). Use `SPECIFY_FEATURE_NO_PERSIST=1` for read-only analysis/inspection.
- Verify dependency readiness per [DEVELOPMENT.md](../../../docs/workflows/DEVELOPMENT.md#dispatch) (same-checkpoint tasks share tested technical outputs directly without waiting for separate per-task commits or B verdicts).
- Identify owned files, shared contracts, callers, and consumers before editing; never modify shared contracts merely for local convenience.

### Step 5 — Implement Minimal Coherent Changes

Follow [AGENTS.md](../../../AGENTS.md#architecture-and-engineering-rules): respect the six-crate dependency boundaries, add dependencies/abstractions only for concrete consumers, handle errors only at the owning layer without swallowing failures, and name symbols semantically. Reuse the checkpoint's compatible build target via process-scoped `CARGO_TARGET_DIR` under `scratch/checkpoints/<CP-ID>/<execution-id>/target` without changing global Cargo settings.

### Step 6 — Run Targeted and Required Checks

Run focused tests while iterating, then run full required checks on the exact candidate before freeze/handoff:

```bash
# Rust candidate checks before Rust PR
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build --workspace --release --locked

# Workflow, docs, skills, roadmap, and ignore checks
python3 -m scripts.quality
```

Keep automated tests deterministic and offline using synthetic fixtures (no real EPUBs, user workspaces, or paid providers).

### Step 7 — Audit Documentation, Diff, and Private Scope

Verify documentation edits with [documentation-editorial](../documentation-editorial/SKILL.md). Inspect `git status` and `git diff` (and staged diff before commit) to verify no debug prints, unrelated edits, unapproved `README.md`/banner changes, or private files (`PLAN.md`, `PLAN.history.md`, `.docs/`, `docs/roadmap/evidence/`, secrets, EPUBs, workspaces, `scratch/`, `target/`) are included.

### Step 8 — Freeze Candidate and Hand Off to Independent Model B (When Required)

For roadmap checkpoints and high-risk changes, freeze one integrated candidate (baseline commit, `git write-tree`, staged diff, selective non-Git hashes), complete one integrated local [HANDOFF.md](../../../docs/workflows/templates/HANDOFF.md) (in session or private `docs/roadmap/evidence/`) before committing, select a valid Model B (Owner choice first, else A/O choice; fresh session and different model from every implementing A; O self-checks never count as B review), and yield root exclusively to B. Resolve any `P0–P2` findings and let only B close findings independently.

### Step 9 — Publish According to Git Authority

Follow [GIT.md](../../../docs/workflows/GIT.md#git-checkpoint):

- Commit coherent checkpoints using English Conventional Commits (`type(scope): summary` + body bullets), never per-edit commits.
- On the public PR description, record the covered checkpoint/task IDs and minimal `B review: Đạt` line (while keeping branch names and commit/PR/merge titles free of internal roadmap IDs) rather than raw internal review logs.
- Routine `B`-exempt tasks may auto-publish up to a **draft PR** (never auto-merged).
- `B`-`Đạt` checkpoints and authorized PRs may be transitioned to ready and merged into `rewrite/rust` only after required Windows/Linux CI passes on the exact head, with semantic conflict checks and branch protection intact (never force-push or bypass protection).
- Before creating a PR merge commit, [check its subject](../../../docs/workflows/GIT.md#merge-commit-title) against `type(scope): summary`. Reuse the PR title if it meets the rule. Otherwise, write a subject that describes the change. Reject the default `Merge pull request #...`. For direct CLI merges, pass `--subject` and `--match-head-commit` explicitly.

### Step 10 — Verify Post-Merge and Run Mandatory Checkpoint Cleanup

Confirm merge SHA, ancestry, and post-merge CI before admitting downstream consumers. For a merge commit, compare `git show -s --format=%s <merge-sha>` with the chosen subject and report any mismatch without rewriting published history. Record a concise post-merge verification line on the PR comment; update [ROADMAP.md](../../../docs/roadmap/ROADMAP.md#current-progress) at milestone or batch boundaries rather than opening an extra docs PR after each individual checkpoint.

Stop active build/test/watcher processes, run read-only `python3 -m scripts.quality storage --checkpoint <ID>` (`py -3` on Windows) to inventory checkpoint outputs, verify path ownership and safety (symlinks, junctions, mounts, nested checkouts, locks), remove only eligible build/temp outputs while preserving retained artifacts and unique evidence, re-run inventory to verify, and post one mandatory cleanup summary line on the PR comment (optionally copying it to local `PLAN.md` if used).

## Attribution and License

Adapted from `skills/feature-pr` in `Tsuru-chan/Automated-Web-Vulnerability` at commit `6e77a41c618760b6aa51c4c644c2419947a53c1` under the MIT License (`Copyright (c) 2026 Tsuru-chan`).
