# Evidence Integrity and Approval Boundaries

## Distinguishing Specification, Decision, Implementation, and Acceptance

Never collapse distinct evidence stages when updating specifications, ADRs, roadmap files, or test documentation:

| Stage | What it establishes | What it does NOT establish |
|---|---|---|
| Approved spec (`docs/spec/`) | User-approved product behavior and constraints | That code or tests already implement the behavior |
| Effective ADR (`docs/decisions/`) | Accepted technical choice within its stated scope and version | Approval of items explicitly marked open or deferred (`TD-*`, `DB-*`, `W7-*`) |
| Design doc / draft SQL (`docs/design/`) | Proposed architecture or illustrative schema | Binding contract unless adopted by an ADR or task decision |
| Implementation and unit/integration tests | Behavior verified under controlled synthetic offline fixtures | Real-terminal manual UX, real EPUB reader rendering, or live model quality |
| Independent B review (`Đạt`) | Technical verification on a frozen candidate within its exact scope | Owner milestone acceptance or permission to skip later integration gates |
| Owner milestone acceptance | Human sign-off on milestone usability and release readiness | Authorization for unrelated phases or changing `main`/release rules |

## Immutable Records and Frozen Zones

- Do not alter historical benchmark metrics, commit SHAs, tree hashes, manifest digests, review dates, or findings inside historical receipts or completed Phase 00/01 records to make them match later changes.
- Preserve existing historical exceptions and Owner decisions recorded in phase plans (such as Phase 02 Go-cleanup dependencies or approved merge exceptions).
- Never delete, relax, or reinterpret AC/TC requirements or test assertions to match incomplete implementation.
- Never infer phase or task completion from directory presence, draft files, or test counts alone; report exact commands, cases run, platform, and omissions.
