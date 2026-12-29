# Agent instructions

Work at the repository root under a single-writer, multiple-reader discipline. Support both the default **A/B** model (Model A implements and coordinates; Model B reviews independently) and the **O/A/B** model (Orchestrator O coordinates and manages state; delegated Model A implements in granted write turns; Model B reviews independently). Use the existing checkout and preserve the user's working, staged, untracked, and ignored changes. Explicit Owner scope limits (such as read-only analysis or inspection) take precedence over default publishing workflows.

## Start here

- Read [the roadmap status](docs/roadmap/ROADMAP.md#phase-status), [completed milestones](docs/roadmap/ROADMAP.md#current-progress), merged PRs/commits on `rewrite/rust`, the [documentation map](docs/README.md), and the relevant task, dependencies, specifications, design, and ADRs; read local private `PLAN.md` only when present for an active turn. Verify missing internal inputs before relying on them.
- Classify the task and follow [development and review](docs/workflows/DEVELOPMENT.md) for [workflow tiers](docs/workflows/DEVELOPMENT.md#workflow-tiers), [dependency dispatch](docs/workflows/DEVELOPMENT.md#dispatch), [root ownership](docs/workflows/DEVELOPMENT.md#ownership), [regression protection](docs/workflows/DEVELOPMENT.md#regression), and [Owner-reserved decisions](docs/workflows/DEVELOPMENT.md#escalation).
- Use [Spec Kit](docs/workflows/SPEC_KIT.md) according to its three tiers (`None`, `Compact`, `Full`) inside private feature directories, invoking `.specify/scripts/bash/` on Linux/POSIX or `.specify/scripts/powershell/` on Windows (`SPECIFY_FEATURE_NO_PERSIST=1` for read-only inspection).
- Use [the roadmap](docs/roadmap/ROADMAP.md), [dependency graph](docs/roadmap/PARALLEL_TASKS.json), and phase acceptance criteria and exit gates. Keep approved requirements, effective ADRs, proposals, and historical evidence separate.

## Architecture and engineering rules

| Component | Responsibility |
|---|---|
| `nt-domain` | Pure business entities, value objects, and domain rules |
| `nt-application` | Use cases, business orchestration, and application contracts |
| `nt-storage` | SQLite, immutable object persistence, transactions, and migrations |
| `nt-epub` | EPUB reading, parsing, inventory, and source mapping |
| `nt-tui` | UI state, rendering, interaction, and terminal lifecycle |
| `apps/novel-translate` | CLI, bootstrap, composition root, and wiring |

- Check dependencies against Cargo workspace manifests, effective ADRs, and [architecture boundaries](apps/novel-translate/tests/architecture_boundaries.rs). Add dependencies or abstractions only for a concrete consumer, verify dependency direction and compatibility, update boundary tests when an approved boundary changes, keep `Cargo.lock` tracked, and preserve migration history.
- Do not change shared contracts solely for local convenience; trace all callers, consumers, and persisted data, grouping compatible consumer updates in one checkpoint or separating a PR when unblocking multiple tasks.
- Never silently ignore critical errors; handle errors only at the layer with sufficient context and authority, never convert implementation or contract failures into success, distinguish recoverable failures from consistency-breaking errors, and redact sensitive data in diagnostics.
- Name types, functions, modules, and tests by purpose, responsibility, and domain difference rather than temporary work suffixes (`EditorV2`, `NewTranslationService`, `FinalParser`, `CP03Handler`, `RevisedStorageManager`); prefer semantic names (`TranslationEditor`, `TranslationService`, `EpubParser`, `RevisionHandler`, `WorkspaceStorage`) while preserving behavioral version identifiers (`migrate_v5_to_v6`, `SchemaVersion`, `ProtocolVersion`). Keep cohesive logic together, split only on clear responsibility boundaries, and place tests near components or in matching integration suites.
- Keep one authoritative home per fact, maintain permanent docs around current behavior, architecture, and limits without work diaries or altering historical evidence, write new Markdown prose paragraphs on one physical line, and use [documentation-editorial](.agents/skills/documentation-editorial/SKILL.md) when editing documentation.

## Independent review

Roadmap checkpoints, milestone gates, and [high-risk changes](docs/workflows/DEVELOPMENT.md#high-risk) require an independent Model B review. Prefer the Model B and reasoning configuration specified by the Owner; when unspecified, A or O selects a suitable available reviewer and records requested and observed identities when available. Model B must run in a fresh session and use a different model from every A that implemented in the candidate; B may use the same model family as Orchestrator O only in a fresh session when that model did not implement code or tests in the candidate. Self-checks by O never count as B review. If no valid B is available, keep `Chờ review` and continue eligible independent work.

Freeze one integrated candidate and local [handoff](docs/workflows/templates/HANDOFF.md) per checkpoint or reviewable PR (in session or private `docs/roadmap/evidence/`), then grant exclusive root access to B until verdict (`Đạt`, `Cần sửa`, or `Chưa đủ bằng chứng`). Resolve `P0–P2` findings before acceptance; `P3` items are optional. Only B can close or reopen findings independently. Reuse valid checks and verdicts when candidate, inputs, and scope remain unchanged. On the public GitHub PR description, record the covered checkpoint/task IDs and a minimal `B review: Đạt` line rather than raw internal review logs, while keeping branch names and commit/PR/merge titles free of internal roadmap IDs.

## Required checks

Run focused checks during implementation for diagnosis. Before freezing a checkpoint or reviewable PR, run all required checks for included tasks and integration on the exact candidate. Keep automated tests deterministic, offline, and free of paid providers in CI. Use the [test strategy](docs/workflows/TEST_STRATEGY.md) and phase matrices for integration, platform, and manual evidence, recording actual cases, assertions, failures, and omissions.

From the root before a Rust PR, verify the exact proposed contents with all four Rust commands, and verify documentation, skills, roadmap, and ignore rules with the workflow quality check (`py -3` on Windows):

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build --workspace --release --locked
python3 -m scripts.quality
```

<a id="git-workflow"></a>

## Git workflow

Follow [Git, publication, and cleanup](docs/workflows/GIT.md): base Rust work on `rewrite/rust`, use purpose-prefixed reader-facing branches (`feat/`, `fix/`, `refactor/`, `docs/`, `test/`, `ci/`, preserving open `feature/` branches), write plain English Conventional Commits (`type(scope): summary`) starting with a verb using real domain scopes (`project`, `tui`, `cli`, `epub`, `workspace`, `linux`, `docs`, `ci`, `build`), never put internal roadmap IDs (`phase02`, `P02`, `CP13`, `T22`, `r01`, `-plan`) in branch names or commit/PR/merge titles, and inspect the staged diff before committing. Routine B-exempt work may auto-publish up to a draft PR (never auto-merged); B-reviewed checkpoints and authorized PRs follow [integration and merge rules](docs/workflows/GIT.md#test-conflicts). Once the CodeRabbit check passes, do not make extra edits or hold the merge for CodeRabbit comments unless the check fails or the Owner explicitly requests a change.

Every [PR merge commit](docs/workflows/GIT.md#merge-commit-title) must use `type(scope): summary`. Reuse the PR title when it meets this rule. Reject the default `Merge pull request #...`. For direct merges with `gh pr merge`, pass `--subject` explicitly. After merging, verify the subject on the resulting merge SHA.

Keep optional local private notes (`PLAN.md`, `PLAN.history.md`, `.docs/`, `docs/roadmap/evidence/`), secrets, EPUBs, workspaces, machine state, and generated build outputs ignored and uncommitted. Synchronize milestone and batch progress in [the roadmap](docs/roadmap/ROADMAP.md#current-progress) (tracking individual mid-phase checkpoints via merged PRs and commits on `rewrite/rust`) so Windows and Linux checkouts stay aligned through Git, and complete mandatory per-checkpoint build and scratch cleanup ([checkpoint cleanup](docs/workflows/GIT.md#checkpoint-cleanup)) using read-only `python3 -m scripts.quality storage` inventory before verifying, deleting eligible outputs, and posting a one-line post-merge/cleanup summary on the PR comment.

The top-level `README.md` (including text, examples, commands, images, and banner assets) requires exact Owner approval before editing; reuse prior approval for identical synchronized bytes while continuing other eligible work. Leave `main`, the default branch, user data, official releases, approved goals, core contracts, major UX, budgets, and milestone human acceptance under Owner authority, and track the [GO-FINAL gate](docs/roadmap/ROADMAP.md#go-retirement-plan) separately from M9.
