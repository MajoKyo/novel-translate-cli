# Implementation Plan: [FEATURE]

**Feature Directory**: `[docs/roadmap/evidence/phase-XX/speckit/<task-or-group>/rXX]` | **Date**: [DATE] | **Spec**: [link to spec.md]

**Branch**: `[purpose-prefixed branch from rewrite/rust]`

**Note**: Filled in by `$speckit-plan`. Create optional artifacts (`research.md`, `data-model.md`, `contracts/`, `quickstart.md`) **only when genuinely needed** by unknowns, new schemas, or external contracts.

## Summary

[Primary requirement + minimal technical approach aligned with approved ADRs and architecture boundaries.]

## Technical Context

**Language/Version**: Rust (workspace edition / MSRV per `Cargo.toml` and `rust-toolchain.toml`)
**Affected Crates**: [e.g., `nt-domain`, `nt-application`, `nt-storage`, `nt-epub`, `nt-tui`, `novel-translate`]
**Storage / Migrations**: [N/A or SQLite/immutable object impact; preserve released migrations]
**Testing**: Deterministic offline Cargo tests (`cargo test`), architecture boundaries, AC/TC checks
**Target Platform**: Windows x64 MSVC & Linux x86_64 GNU (as scoped by task)
**Constraints**: [Data preservation, redaction, offline CI, single-writer root, checkpoint target reuse]

## Constitution Check

- [ ] Private directory under `docs/roadmap/evidence/` via `SPECIFY_FEATURE_DIRECTORY` (not tracked `specs/`)
- [ ] Crate dependency direction matches `AGENTS.md` and `architecture_boundaries.rs`
- [ ] Shared contracts, error handling, and naming rules respected
- [ ] Mandatory AC/TC and Rust verification checks included

## Project Structure

### Documentation (this private feature directory)

```text
docs/roadmap/evidence/phase-XX/speckit/<task-or-group>/rXX/
├── spec.md
├── plan.md              # This file ($speckit-plan)
├── tasks.md             # Task breakdown ($speckit-tasks)
├── research.md          # Optional — only if technical unknowns require investigation
├── data-model.md        # Optional — only if entities or schemas change
├── quickstart.md        # Optional — only if end-to-end validation steps need a dedicated runbook
└── contracts/           # Optional — only if public/IPC/CLI/storage contracts change
```

### Source Code (repository root)

[List only the exact workspace crates, modules, and test paths in scope.]
