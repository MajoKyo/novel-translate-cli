# Agent instructions

Work at the repository root. Use one writer and multiple readers. Model A implements and normally coordinates. A different Model B reviews in a fresh session. Use the existing checkout for every new assignment.

## Start here

- Read the current row of the private `PLAN.md`, the [documentation map](docs/README.md) and the relevant task, dependencies, specifications, design and ADRs. Get missing internal inputs before relying on them. Preserve the user's working, staged, untracked and ignored changes.
- Within the approved objective and plan, select the next eligible task, implement, review, fix, verify, publish, clean up and update PLAN. Continue until the assigned scope ends or no eligible work can proceed.
- Follow [development and review](docs/workflows/DEVELOPMENT.md) for root ownership, regression protection, independent findings and decisions reserved for the Owner. A may change previously merged implementations within scope. Preserve approved behavior, contracts, data compatibility and architecture.
- Use [Spec Kit](docs/workflows/SPEC_KIT.md) for every Phase 03–09 assignment, open Phase 02 work and requested fixes during or after acceptance. Use one private feature directory per task or registered group and revision. Adopt at the next editable handoff for a frozen candidate.
- Use [the roadmap](docs/roadmap/ROADMAP.md), [dependency graph](docs/roadmap/PARALLEL_TASKS.json) and the phase's acceptance criteria, tests and exit gates. Separate approved requirements, effective technical decisions, proposals and assumptions. Existing code, prototypes, draft SQL and sample APIs are evidence of possibilities only.
- Keep the change focused. Add libraries, APIs or abstractions with a concrete consumer. Preserve workspace compatibility and migration history. Keep `Cargo.lock` tracked.

## Independent review

The Owner chooses the models for A and B and any reasoning settings. B uses a different model from A in a fresh session. A can call the reviewer selected by the Owner for this assignment, including re-review. If no reviewer has been selected or the selected model is unavailable, keep `Chờ review` until the Owner assigns a reviewer. Record the requested and observed identities when available.

After testing the integrated checkpoint, A freezes it and hands exclusive use of the root to B for one independent review covering every included task. A stops writing. B checks requirements, identity and results independently, writes a separate verdict and returns control. Only B can close findings. Completion requires all mandatory checks and a valid independent `Đạt` on the relevant candidate, including integrated and human checks at their gates.

## Required checks

Run focused checks during implementation as needed for diagnosis. At the checkpoint, run the required tests for all included tasks and their integration on the exact candidate before handing it to B. For documentation, verify links, anchors, meaning, consumers, ignore rules and publication scope. Report only checks actually performed. Keep automated tests deterministic and offline. Use synthetic data and avoid paid providers in CI.

From the root, before a Rust PR, verify the exact proposed contents with all four commands.

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo build --workspace --release --locked
```

Use the [test strategy](docs/workflows/TEST_STRATEGY.md) and the task matrix for additional integration, platform and manual checks. Record actual cases, assertions, failures and omissions.

## Git workflow

Follow [Git, publication and cleanup](docs/workflows/GIT.md). Base Rust work on `rewrite/rust`. Use a descriptive `feature/` branch per open PR. Publish eligible checkpoints promptly. A, as the sole Git operator, may merge each eligible reviewed PR into `rewrite/rust` under branch protection. Verify the resulting merge before admitting downstream consumers and automatically cleaning checkpoint outputs.

Keep `PLAN.md`, `PLAN.history.md`, `.docs/`, `docs/roadmap/evidence/`, secrets, EPUBs, workspaces, machine state and generated output private. Publish only authorized files after inspecting the staged diff. Local tooling has its own distribution scope.

The top-level README, including text, examples, commands, images and banner assets, requires the Owner's approval of the exact change. Present the proposed text and asset changes before editing. Reuse existing approval for identical content and synchronization. Preserve approved bytes when synchronizing. Continue other eligible work.

Leave `main`, the default branch, user data and official releases under their existing authorization. Track the outstanding [GO-FINAL gate](docs/roadmap/ROADMAP.md#go-retirement-plan) separately from M9.
