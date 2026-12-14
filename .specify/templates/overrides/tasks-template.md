---
description: "Task list template for feature implementation aligned with novel-translate-cli single-writer and mandatory AC/TC testing rules"
---

# Tasks: [FEATURE NAME]

**Input**: Design documents from `SPECIFY_FEATURE_DIRECTORY`

**Prerequisites**: `plan.md` (required), `spec.md` (required), optional `research.md`, `data-model.md`, `contracts/` when created

**Tests**: **MANDATORY** — always include AC/TC tests, regression tests, and required workspace checks (`cargo fmt`, `cargo clippy`, `cargo test`, `cargo build`, or `python3 -m scripts.quality` as applicable).

**Single-Writer Discipline**: `[P]` marks tasks with independent scope for planning or parallel read-only analysis only. At the repository root, file modifications execute sequentially under the active writer turn (`A` or assigned `A` under `O`). Never auto-commit after individual tasks; commits follow checkpoint/review gates in `docs/workflows/GIT.md`.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Independent unit / no dependency on incomplete tasks (sequential write turn at root)
- **[Story]**: User story label (e.g., `[US1]`, `[US2]`) for story phases
- Include exact workspace crate/module file paths and AC/TC references

## Phase 1: Setup & Dependencies

- [ ] T001 Verify prerequisites, dependencies, and affected consumers in [exact crate paths]

## Phase 2: User Story 1 - [Title] (Priority: P1)

**Goal**: [Outcome and AC coverage]

**Independent Test**: [Deterministic offline test verifying AC/TC]

### Mandatory Tests for User Story 1

- [ ] T002 [US1] Add deterministic offline tests covering [AC/TC IDs] in [exact test path]

### Implementation for User Story 1

- [ ] T003 [US1] Implement [component/behavior] in [exact crate/module path]

## Phase N: Verification & Handoff Preparation

- [ ] T004 Run mandatory Rust checks (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`, `cargo test --workspace --all-features --locked`, `cargo build --workspace --release --locked`) and `python3 -m scripts.quality` as scoped
- [ ] T005 Prepare integrated `HANDOFF.md` (or draft PR summary if B-exempt) and record checkpoint resources for post-publish cleanup
