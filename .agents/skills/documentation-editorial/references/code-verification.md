# Code and Workspace Verification Protocol

## Stable Guidance vs Dynamic Repository State

Never copy volatile numbers (test counts, dependency versions, CLI flags, migration numbers, or commit SHAs) from memory. Always verify live repository files before writing or confirming technical claims.

| Information category | Authoritative source to inspect |
|---|---|
| Workspace crates and versions | `Cargo.toml`, `crates/*/Cargo.toml`, `apps/novel-translate/Cargo.toml`, `Cargo.lock` |
| Crate dependency allowlist and rules | `apps/novel-translate/tests/architecture_boundaries.rs` |
| Domain entities, revision axes, draft sync | `crates/nt-domain/src/` |
| Application use cases and ports | `crates/nt-application/src/` |
| SQLite schema, migrations, immutable store, outbox | `crates/nt-storage/src/` (`migration*.rs`, `generation.rs`, `immutable_store.rs`, `markdown_sync.rs`, `outbox.rs`) |
| EPUB container, inventory, navigation, source mapping | `crates/nt-epub/src/` |
| TUI screens, editor, book browser, image viewer, input | `crates/nt-tui/src/` |
| CLI arguments, bootstrap, services | `apps/novel-translate/src/cli.rs`, `apps/novel-translate/src/main.rs`, `apps/novel-translate/src/bootstrap.rs` |
| CI and automation workflows | `.github/workflows/rust-ci.yml`, `.github/workflows/agent-workflow.yml` |
| Quality, roadmap, ignore, and storage checks | `scripts/quality/` and `.gitignore` |

## Read-Only Verification Commands

Run only the checks relevant to the documents under edit:

```bash
# Documentation, skills, roadmap, and .gitignore validation
python3 -m scripts.quality

# Individual checks when iterating
python3 -m scripts.quality docs
python3 -m scripts.quality skills
python3 -m scripts.quality roadmap
python3 -m scripts.quality ignore

# Rust workspace verification (for docs claiming Rust build/test/CLI status)
cargo test -p novel-translate --test architecture_boundaries --locked
cargo fmt --all -- --check
cargo test --workspace --all-features --locked
```

On Windows, replace `python3` with `py -3`. Confirm observed output directly before citing commands, counts, flags, or crate behavior in documentation.
