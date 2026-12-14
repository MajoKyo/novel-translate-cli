# Style, Markdown Formatting, and Bilingual Conventions

## Prose Tone and Precision

- Write concise, objective technical prose anchored in verified facts, contracts, and explicit limits.
- Avoid promotional adjectives, conversational filler, forced triads, repeated em-dashes, and implementation diaries inside permanent documentation.
- State clearly which layer, crate, or role owns each responsibility (`nt-domain`, `nt-application`, `nt-storage`, `nt-epub`, `nt-tui`, `novel-translate`; `O`, `A`, `B`, `Owner`).

## Markdown Formatting Rules

- **Single-line prose paragraphs:** When authoring or editing Markdown prose paragraphs, keep each paragraph on one physical line separated by blank lines. Preserve normal multi-line formatting for headings, lists, blockquotes, Markdown tables, and fenced code blocks.
- **Stable anchors:** Preserve existing `<a id="...">` anchors and heading slugs when editing linked documents so roadmap, spec, and workflow cross-references remain valid.
- **Descriptive links:** Use meaningful link text rather than raw URLs or generic click labels, and verify every relative file link and `#anchor` resolves.

## Language and Terminology Consistency

- Keep `AGENTS.md` in English and maintain `docs/README.md`, `docs/workflows/*`, `docs/roadmap/*`, and existing Vietnamese guides in natural Vietnamese.
- When bilingual pairs exist, keep headings, scope, caveats, and meaning aligned without mechanical word-by-word translation.
- Preserve exact identifiers, commands, paths, crate names, CLI flags, schema versions, task/checkpoint/AC/TC IDs, and recorded output literals untranslated so readers can reproduce commands and search code accurately.
- Prefer natural Vietnamese phrasing over mechanical calques, and translate context-sensitive words by technical meaning (for example `terminal` as `thiết bị đầu cuối (terminal)` vs `trạng thái kết thúc`; `candidate` as `bản ứng viên (candidate)` vs `ứng viên thuật ngữ`; `workspace` as `không gian làm việc (workspace)`; `banner` as `ảnh bìa/banner dự án` vs `tiêu đề mở đầu`).
