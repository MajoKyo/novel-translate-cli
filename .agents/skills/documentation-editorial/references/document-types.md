# Document Types and Ownership Boundaries

## Responsibility Matrix

Each maintained document owns a specific slice of project knowledge. Check this matrix before adding sections or duplicating rules across files.

| Document or group | Audience | Primary role | Out of scope (link instead) |
|---|---|---|---|
| `README.md` (and banners) | Users, evaluators | Project overview, supported platforms, install/run summary (requires exact Owner approval before editing) | Internal crate details, workflow diaries, unapproved roadmap claims |
| `AGENTS.md` | All agents (A, O, B) | Core operating rules, A/B and O/A/B overview, crate responsibility map, review/check/Git gates | Multi-paragraph workflow procedures and detailed phase task tables |
| `docs/README.md` | Contributors, agents | Documentation map routing questions to authoritative sources | Duplicating policy prose from workflows or specs |
| `docs/workflows/*.md` and `templates/` | Contributors, agents | Role matrix, dependency dispatch, tiers, Git/cleanup, Spec Kit tiers, test strategy, handoff/review templates | Product feature requirements and application schemas |
| `docs/spec/*.md` | Implementers, reviewers | Approved product behavior, 36 design decisions, domain specifications | Temporary implementation campaigns or spike notes |
| `docs/decisions/ADR-*.md` | Maintainers, implementers | Effective technical decisions with explicit scope, version, and open follow-ups | General product requirements outside the ADR scope |
| `docs/design/*.md`, `*.sql` | Architects, implementers | Detailed design proposals and draft SQL schemas (proposals until adopted by ADR/task) | Treating draft SQL or examples as approved production contracts |
| `docs/roadmap/ROADMAP.md`, `phases/`, `PARALLEL_TASKS.json` | Planners, implementers, B | Phase sequencing, checkpoint graph, task cards, AC/TC, exit gates, GO-FINAL gate, and merged milestone/batch progress (`ROADMAP.md` §2 and §8) | Temporary scratch notes, raw review logs, per-checkpoint docs-only PR churn, or bypassing dependency rules |
| `.agents/skills/*` | Agents | Operational procedures and checklists aligned with `AGENTS.md` and `docs/workflows/` | Conflicting rules that override `AGENTS.md` or Owner approvals |
| `PLAN.md`, `PLAN.history.md`, `.docs/`, `docs/roadmap/evidence/` | Optional private local scratch | In-progress turn scratchpads, temporary Spec Kit tickets, detailed local handoffs/B reviews before commit, and local manual test guides (never committed/published; cross-machine progress lives in `ROADMAP.md` and merged GitHub PRs) | Acting as the sole source of truth for merged project progress or permanent product specifications |

## One Authoritative Home

Keep detailed policies in their owning document (`DEVELOPMENT.md`, `GIT.md`, `SPEC_KIT.md`, `TEST_STRATEGY.md`) and link to the anchor instead of copying full tables into `AGENTS.md`, skills, or every `PHASE-*.md` file.

Keep permanent documentation organized around system behavior, architecture, contracts, and milestones rather than temporary PR narratives or implementation diaries.
