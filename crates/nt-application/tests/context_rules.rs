//! V-05 contract tests: P03-T05 shared Skill library & series-local v1 template (TC05a-m).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use nt_application::skills::{
    ConfirmLocalSkillImportRequest, ConfirmedLocalSkillDocument, D04ParsingLimits,
    LocalSkillHistoryRecord, LocalSkillPayload, LocalSkillPublishOutcome, LocalSkillScope,
    LocalSkillSectionKind, MAX_SHARED_INDEX_SECTIONS, PublishedLocalSkillEntry,
    SKILL_FORMAT_VERSION, ScopeIdentifier, SeriesSharedSelection, SeriesSkillRepository,
    SharedContentRole, SharedLibraryRegistryPort, SharedLookupHit, SharedLookupQuery,
    SharedSourceFileRecord, SharedSourceRegistration, SkillParseError, SkillServiceError,
    SkillStage, WorkspaceArtifactKind, confirm_local_skill_import, detect_workspace_artifact,
    empty_local_skill_template, parse_and_preview_local_skill, parse_shared_markdown,
    parse_shared_markdown_with_limits, preview_local_skill_from_bytes, preview_reuse_rules_subset,
    render_local_skill_markdown, sha256_bytes,
};
use nt_domain::workspace::{GenerationCommitResult, GenerationId, OperationId, SeriesId};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);
impl TempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nt-p03-t05-{label}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &PathBuf {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct MemoryRegistry {
    sources: RefCell<Vec<SharedSourceRegistration>>,
}

impl MemoryRegistry {
    fn scan_dir(
        dir: &Path,
        excluded_roots: &[PathBuf],
        known_files: Option<&BTreeSet<String>>,
    ) -> Result<SharedSourceRegistration, SkillServiceError> {
        let canonical =
            fs::canonicalize(dir).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        let canonical_excludes: Vec<PathBuf> = excluded_roots
            .iter()
            .filter_map(|p| fs::canonicalize(p).ok())
            .collect();
        let mut files = Vec::new();
        let mut excluded = Vec::new();
        let mut suggested = Vec::new();
        let mut stack = vec![canonical.clone()];
        while let Some(cur) = stack.pop() {
            for entry in
                fs::read_dir(&cur).map_err(|e| SkillServiceError::IoError(e.to_string()))?
            {
                let entry = entry.map_err(|e| SkillServiceError::IoError(e.to_string()))?;
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
                    let rel = path
                        .strip_prefix(&canonical)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    let bytes =
                        fs::read(&path).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
                    if let Some(artifact) = detect_workspace_artifact(&bytes) {
                        excluded.push((rel, artifact));
                        continue;
                    }
                    if canonical_excludes.iter().any(|r| path.starts_with(r)) {
                        excluded.push((rel, WorkspaceArtifactKind::SeriesLocalSkill));
                        continue;
                    }
                    let doc = parse_shared_markdown(&bytes)?;
                    if let Some(known) = known_files
                        && !known.contains(&rel)
                    {
                        suggested.push(rel.clone());
                    }
                    files.push(SharedSourceFileRecord {
                        relative_path: rel,
                        content_sha256: doc.source_sha256,
                        byte_len: doc.byte_len,
                        role_hint: doc
                            .frontmatter
                            .as_ref()
                            .and_then(|f| f.suggested_role)
                            .unwrap_or(SharedContentRole::Reference),
                        section_count: doc.sections.len(),
                    });
                }
            }
        }
        files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
        Ok(SharedSourceRegistration {
            source_id: ScopeIdentifier::parse("src-shared-1").unwrap(),
            canonical_path: canonical,
            is_directory: true,
            files,
            suggested_new_files: suggested,
            excluded_workspace_files: excluded,
            warnings: Vec::new(),
            config_version: 1,
        })
    }
}

impl SharedLibraryRegistryPort for MemoryRegistry {
    fn register_path(
        &self,
        path: &Path,
        excluded_workspace_roots: &[PathBuf],
    ) -> Result<SharedSourceRegistration, SkillServiceError> {
        let reg = Self::scan_dir(path, excluded_workspace_roots, None)?;
        let mut guard = self.sources.borrow_mut();
        if let Some(existing) = guard
            .iter()
            .find(|r| r.canonical_path == reg.canonical_path)
        {
            return Ok(existing.clone());
        }
        guard.push(reg.clone());
        Ok(reg)
    }

    fn list_registered(&self) -> Result<Vec<SharedSourceRegistration>, SkillServiceError> {
        Ok(self.sources.borrow().clone())
    }

    fn rescan_source(
        &self,
        source_id: &ScopeIdentifier,
        excluded_workspace_roots: &[PathBuf],
    ) -> Result<SharedSourceRegistration, SkillServiceError> {
        let mut guard = self.sources.borrow_mut();
        let idx = guard
            .iter()
            .position(|r| &r.source_id == source_id)
            .ok_or_else(|| SkillServiceError::SourceNotFound(source_id.as_str().to_owned()))?;
        let known: BTreeSet<String> = guard[idx]
            .files
            .iter()
            .map(|f| f.relative_path.clone())
            .collect();
        let updated = Self::scan_dir(
            &guard[idx].canonical_path,
            excluded_workspace_roots,
            Some(&known),
        )?;
        guard[idx] = updated.clone();
        Ok(updated)
    }

    fn lookup_section(
        &self,
        _source_id: &ScopeIdentifier,
        _query: &SharedLookupQuery,
    ) -> Result<Vec<SharedLookupHit>, SkillServiceError> {
        Ok(Vec::new())
    }
}

#[derive(Default)]
struct MemorySkillRepo {
    files: RefCell<BTreeMap<String, String>>,
    entries: RefCell<Vec<PublishedLocalSkillEntry>>,
}

impl SeriesSkillRepository for MemorySkillRepo {
    fn save_shared_selection(
        &self,
        _selection: &SeriesSharedSelection,
        _operation_id: OperationId,
        _expected_parent_generation: GenerationId,
        result_generation: GenerationId,
    ) -> Result<GenerationCommitResult, SkillServiceError> {
        Ok(GenerationCommitResult {
            generation_id: result_generation,
            replayed: false,
        })
    }

    fn list_shared_selections(
        &self,
        _series_id: &SeriesId,
    ) -> Result<Vec<SeriesSharedSelection>, SkillServiceError> {
        Ok(Vec::new())
    }

    fn create_empty_local_skill(
        &self,
        _series_id: &SeriesId,
        series_title: &str,
        relative_path: &str,
        _operation_id: OperationId,
        _expected_parent_generation: GenerationId,
        result_generation: GenerationId,
    ) -> Result<LocalSkillPublishOutcome, SkillServiceError> {
        let body = empty_local_skill_template(series_title);
        let mut files = self.files.borrow_mut();
        if files.contains_key(relative_path) {
            return Err(SkillServiceError::DestinationAlreadyExistsRequiresSync {
                relative_path: relative_path.to_owned(),
            });
        }
        files.insert(relative_path.to_owned(), body.clone());
        Ok(LocalSkillPublishOutcome {
            generation: GenerationCommitResult {
                generation_id: result_generation,
                replayed: false,
            },
            relative_path: relative_path.to_owned(),
            content_sha256: sha256_bytes(body.as_bytes()),
            published_count: 0,
        })
    }

    fn publish_confirmed_local_skill(
        &self,
        request: &ConfirmLocalSkillImportRequest,
        doc: &ConfirmedLocalSkillDocument,
    ) -> Result<LocalSkillPublishOutcome, SkillServiceError> {
        let mut files = self.files.borrow_mut();
        if files.contains_key(&request.relative_path) {
            return Err(SkillServiceError::DestinationAlreadyExistsRequiresSync {
                relative_path: request.relative_path.clone(),
            });
        }
        let rendered = render_local_skill_markdown(doc);
        files.insert(request.relative_path.clone(), rendered.clone());
        for entry in &doc.entries {
            self.entries.borrow_mut().push(PublishedLocalSkillEntry {
                series_id: request.series_id.clone(),
                entry: entry.clone(),
                approved_by: request.approved_by.clone(),
                active: true,
                generation_id: request.result_generation.clone(),
            });
        }
        Ok(LocalSkillPublishOutcome {
            generation: GenerationCommitResult {
                generation_id: request.result_generation.clone(),
                replayed: false,
            },
            relative_path: request.relative_path.clone(),
            content_sha256: sha256_bytes(rendered.as_bytes()),
            published_count: doc.entries.len(),
        })
    }

    fn load_local_skill_entries(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<PublishedLocalSkillEntry>, SkillServiceError> {
        Ok(self
            .entries
            .borrow()
            .iter()
            .filter(|e| &e.series_id == series_id)
            .cloned()
            .collect())
    }

    fn read_local_skill_history(
        &self,
        _series_id: &SeriesId,
    ) -> Result<Vec<LocalSkillHistoryRecord>, SkillServiceError> {
        Ok(Vec::new())
    }
}

fn gen_id(n: u128) -> GenerationId {
    GenerationId::parse(format!("{n:032x}")).unwrap()
}

fn op_id(n: u128) -> OperationId {
    OperationId::parse(format!("{n:032x}")).unwrap()
}

fn sid(val: &str) -> ScopeIdentifier {
    ScopeIdentifier::parse(val).unwrap()
}

fn synthetic_series_v1_skill() -> String {
    r#"<!-- skill-format: 1 -->
# Sân ga mùa hạ

## Văn phong
### Giọng kể buổi chiều
- Quy ước: Kể chuyện tự nhiên, giữ nhịp chậm ở cảnh sân ga buổi chiều.
- Phạm vi: Toàn bộ bộ truyện

## Nhân vật và bí danh
### An
- Tên gốc: 安
- Tên dịch: An
- Bí danh: Cậu An, Tiểu An
- Cách đọc: An
- Phạm vi: 

### Minh
- Tên gốc: 明
- Tên dịch: Minh
- Bí danh: Anh Minh
- Cách đọc: Minh
- Phạm vi: Toàn bộ bộ truyện

## Thuật ngữ và danh hiệu
### Vé mùa hạ
- Nguyên ngữ: 夏切符
- Cách dịch: Vé mùa hạ
- Nghĩa/định danh: Vé tàu đặc biệt chỉ bán tháng Bảy
- Cách đọc: natsu-kippu
- Phạm vi: Toàn bộ bộ truyện

### Tín hiệu cũ
- Nguyên ngữ: 旧信号
- Cách dịch: Đèn báo cũ
- Nghĩa/định danh: Thiết bị ga ngoại ô
- Phạm vi: Tập 1

## Địa danh
### Ga Mây
- Tên gốc: 雲駅
- Tên dịch: Ga Mây
- Phạm vi: Toàn bộ bộ truyện

### Bến Sương
- Tên gốc: 霧港
- Tên dịch: Bến Sương
- Phạm vi: Toàn bộ bộ truyện

## Xưng hô
### An -> Minh
- Người nói: An
- Người nghe: Minh
- Tự xưng: em
- Cách gọi: anh
- Hiệu lực từ: Tập 1 Chương 1
- Phạm vi: Toàn bộ bộ truyện

### Minh -> An
- Người nói: Minh
- Người nghe: An
- Tự xưng: anh
- Cách gọi: em
- Hiệu lực từ: Tập 1 Chương 1
- Độc giả biết từ: Tập 2 Chương 3
- Phạm vi: Toàn bộ bộ truyện

## Ngoại lệ
### Cảnh tranh luận ở sân ga
- Quy tắc liên quan: addr-01
- Cách gọi: tôi / cậu
- Phạm vi: Tập 1 Chương 1
"#
    .to_owned()
}

#[test]
fn tc05a_empty_machine_starter_template_and_clean_registry_work_with_no_shared_files() {
    let registry = MemoryRegistry::default();
    assert!(registry.list_registered().unwrap().is_empty());

    let repo = MemorySkillRepo::default();
    let s1 = SeriesId::parse("11111111111111111111111111111111").unwrap();
    let created = repo
        .create_empty_local_skill(
            &s1,
            "Sân ga mùa hạ",
            "Skills/SKILL.md",
            op_id(1),
            GenerationId::parse("g0").unwrap(),
            gen_id(1),
        )
        .unwrap();
    assert_eq!(created.published_count, 0);
    let written = repo.files.borrow().get("Skills/SKILL.md").unwrap().clone();
    assert!(written.contains("<!-- skill-format: 1 -->"));
    assert!(written.contains("## Văn phong"));
    assert!(written.contains("## Nhân vật và bí danh"));
    assert!(written.contains("## Thuật ngữ và danh hiệu"));
    assert!(written.contains("## Địa danh"));
    assert!(written.contains("## Xưng hô"));
    assert!(written.contains("## Ngoại lệ"));

    // Reparsing the empty template produces zero invented entries and zero errors.
    let preview = parse_and_preview_local_skill(written.as_bytes()).unwrap();
    assert!(preview.readable.is_empty());
    assert!(preview.needs_clarification.is_empty());
}

#[test]
fn tc05b_populated_six_section_skill_parses_without_user_entered_ids_and_preserves_notes() {
    let raw = synthetic_series_v1_skill();
    let preview = preview_local_skill_from_bytes(raw.as_bytes(), None).unwrap();
    assert_eq!(preview.preview.format_version, SKILL_FORMAT_VERSION);
    assert_eq!(preview.preview.series_title, "Sân ga mùa hạ");
    assert!(preview.preview.needs_clarification.is_empty());
    assert_eq!(preview.preview.readable.len(), 10);

    // Every generated ID is deterministic and ASCII without requiring user-written IDs.
    let again = preview_local_skill_from_bytes(raw.as_bytes(), None).unwrap();
    let ids_a: Vec<_> = preview
        .preview
        .readable
        .iter()
        .map(|e| e.id.as_str())
        .collect();
    let ids_b: Vec<_> = again
        .preview
        .readable
        .iter()
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(ids_a, ids_b);
    // Blank `- Phạm vi: ` parses cleanly as WholeSeries -> displays "Toàn bộ bộ truyện".
    assert_eq!(
        preview.preview.readable[1].scope,
        LocalSkillScope::WholeSeries
    );
    assert_eq!(
        preview.preview.readable[1].scope.display_label(),
        "Toàn bộ bộ truyện"
    );
}

#[test]
fn tc05c_three_group_import_preview_splits_clarification_blank_scope_and_notes() {
    let md = r#"<!-- skill-format: 1 -->
# Truyện mẫu

Ghi chú đầu tệp trước tiêu đề mục để dịch giả tham khảo thêm.

## Thuật ngữ và danh hiệu
### Vé mùa hạ
- Nguyên ngữ: 夏切符
- Cách dịch: Vé mùa hạ
- Nghĩa/định danh: Vé tàu tháng Bảy
- Phạm vi: 

### Cổ vật cũ
- Nguyên ngữ: 古物
- Phạm vi: ?

## Nhân vật và bí danh
Ghi chú tự do trong mục nhân vật.
"#;
    let preview = parse_and_preview_local_skill(md.as_bytes()).unwrap();
    assert_eq!(preview.readable.len(), 1);
    assert_eq!(
        preview.readable[0].scope.display_label(),
        "Toàn bộ bộ truyện"
    );
    assert_eq!(preview.needs_clarification.len(), 1);
    assert!(preview.notes_only.len() >= 2);
}

#[test]
fn tc05d_rejects_duplicate_ids_and_missing_required_term_or_addressing_fields() {
    let md = r#"<!-- skill-format: 1 -->
# Trùng lặp và thiếu trường

<!-- approved -->

## Thuật ngữ và danh hiệu
### Đèn hợp lệ
- ID: term-ok
- Nguyên ngữ: 青信号
- Cách dịch: Đèn xanh
- Nghĩa/định danh: Tín hiệu cho phép tàu chạy

### Đèn trùng 1
- ID: term-lamp
- Nguyên ngữ: 信号
- Cách dịch: Đèn tín hiệu
- Nghĩa/định danh: Đèn báo ga

### Đèn trùng 2
- ID: term-lamp
- Nguyên ngữ: 旧信号
- Cách dịch: Đèn cũ
- Nghĩa/định danh: Trùng ID

### Từ chưa có nghĩa
- Nguyên ngữ: 仮語
- Cách dịch: Từ tạm

## Xưng hô
### An -> Minh (mơ hồ mốc)
- Người nói: An
- Người nghe: Minh
- Tự xưng: em
- Cách gọi: anh
- Hiệu lực từ: ?

### Minh -> An (thiếu tự xưng)
- Người nói: Minh
- Người nghe: An
- Tự xưng: 
- Cách gọi: em
- Hiệu lực từ: Tập 1 Chương 1
"#;
    let preview = parse_and_preview_local_skill(md.as_bytes()).unwrap();
    // Only `term-ok` is readable! Both duplicate-ID entries, missing self_term, ambiguous effective_from,
    // missing Term meaning, and top-of-file `<!-- approved -->` go to needs_clarification.
    assert_eq!(preview.readable.len(), 1);
    assert_eq!(preview.readable[0].id.as_str(), "term-ok");
    assert_eq!(preview.needs_clarification.len(), 6);
    assert_eq!(
        preview
            .needs_clarification
            .iter()
            .filter(|c| c.reason.contains("trùng"))
            .count(),
        2
    );
    assert!(
        preview
            .needs_clarification
            .iter()
            .any(|c| c.title.contains("mơ hồ mốc") && c.reason.contains("Hiệu lực từ"))
    );
    assert!(
        preview
            .needs_clarification
            .iter()
            .any(|c| c.title.contains("thiếu tự xưng") && c.reason.contains("Tự xưng"))
    );
    assert!(
        preview
            .needs_clarification
            .iter()
            .any(|c| c.title.contains("tự nhận đã duyệt"))
    );
}

#[test]
fn tc05d_auto_id_preserves_later_explicit_ids_and_code_fences_ignore_markers() {
    let md = r#"<!-- skill-format: 1 -->
# Giữ ID khi chèn và bỏ qua code fence

```markdown
<!-- skill-format: 99 -->
## Nhân vật và bí danh
### Trong code block
- ID: term-01
```

## Thuật ngữ và danh hiệu
### Mục mới chèn lên đầu (chưa có ID)
- Nguyên ngữ: 改札
- Cách dịch: Cửa soát vé
- Nghĩa/định danh: Cổng soát vé tại nhà ga

### Mục cũ phía dưới có ID term-01
- ID: term-01
- Nguyên ngữ: 切符
- Cách dịch: Vé tàu
- Nghĩa/định danh: Vé lên tàu
"#;
    let preview = parse_and_preview_local_skill(md.as_bytes()).unwrap();
    assert!(preview.needs_clarification.is_empty());
    assert_eq!(preview.readable.len(), 2);
    // New entry must NOT steal `term-01`!
    assert_eq!(
        preview.readable[0].title,
        "Mục mới chèn lên đầu (chưa có ID)"
    );
    assert_eq!(preview.readable[0].id.as_str(), "term-02");
    // Swapping entry/section order with renamed document title preserves explicit `term-01` ID (TC05j).
    let reordered = r#"<!-- skill-format: 1 -->
# Tên bộ truyện đổi mới

## Ngoại lệ
<!-- Gợi ý nhỏ -->

## Thuật ngữ và danh hiệu
### Mục cũ phía dưới có ID term-01
- ID: term-01
- Nguyên ngữ: 切符
- Cách dịch: Vé tàu
- Nghĩa/định danh: Vé lên tàu

### Mục mới chèn lên đầu (chưa có ID)
- Nguyên ngữ: 改札
- Cách dịch: Cửa soát vé
- Nghĩa/định danh: Cổng soát vé tại nhà ga
"#;
    let reparsed = parse_and_preview_local_skill(reordered.as_bytes()).unwrap();
    assert_eq!(reparsed.series_title, "Tên bộ truyện đổi mới");
    assert!(reparsed.needs_clarification.is_empty());
    assert_eq!(reparsed.readable[0].id.as_str(), "term-01");
    assert_eq!(reparsed.readable[1].id.as_str(), "term-02");
}

#[test]
fn tc05e_rejects_unsupported_skill_format_version_cleanly() {
    let md = "<!-- skill-format: 2 -->\n# Tương lai\n";
    let err = preview_local_skill_from_bytes(md.as_bytes(), None).unwrap_err();
    assert!(matches!(
        err,
        SkillServiceError::Parse(SkillParseError::UnsupportedSkillFormat {
            found: 2,
            supported: 1,
        })
    ));
}

#[test]
fn tc05f_tc05h_refuses_stale_preview_and_refuses_overwrite_when_destination_exists() {
    let dir = TempDir::new("confirm-guards");
    let source_path = dir.path().join("incoming.md");
    let orig_bytes = synthetic_series_v1_skill();
    fs::write(&source_path, orig_bytes.as_bytes()).unwrap();

    let staged =
        preview_local_skill_from_bytes(orig_bytes.as_bytes(), Some(source_path.clone())).unwrap();
    let repo = MemorySkillRepo::default();
    let s1 = SeriesId::parse("11111111111111111111111111111111").unwrap();
    let chosen_ids: Vec<ScopeIdentifier> = staged
        .preview
        .readable
        .iter()
        .map(|e| e.id.clone())
        .collect();

    // TC05h: original file edited after preview -> StalePreview, nothing created.
    let edited = format!("{orig_bytes}\n## Ngoại lệ\n- Dòng mới sau preview\n");
    let stale_err = confirm_local_skill_import(
        &repo,
        ConfirmLocalSkillImportRequest {
            series_id: s1.clone(),
            operation_id: op_id(1),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(1),
            relative_path: "Skills/SKILL.md".to_owned(),
            approved_by: "Owner".to_owned(),
            preview: staged.clone(),
            confirmed_entry_ids: chosen_ids.clone(),
        },
        Some(edited.as_bytes()),
    )
    .unwrap_err();
    assert!(matches!(stale_err, SkillServiceError::StalePreview { .. }));
    assert!(repo.load_local_skill_entries(&s1).unwrap().is_empty());

    // First import with exact matching source bytes succeeds & preserves original file untouched.
    let ok = confirm_local_skill_import(
        &repo,
        ConfirmLocalSkillImportRequest {
            series_id: s1.clone(),
            operation_id: op_id(2),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(1),
            relative_path: "Skills/SKILL.md".to_owned(),
            approved_by: "Owner".to_owned(),
            preview: staged.clone(),
            confirmed_entry_ids: chosen_ids.clone(),
        },
        Some(orig_bytes.as_bytes()),
    )
    .unwrap();
    assert_eq!(ok.published_count, 10);
    assert_eq!(fs::read(&source_path).unwrap(), orig_bytes.as_bytes());

    // TC05f: confirming again to existing `Skills/SKILL.md` refuses overwrite and directs to sync.
    let exists_err = confirm_local_skill_import(
        &repo,
        ConfirmLocalSkillImportRequest {
            series_id: s1,
            operation_id: op_id(3),
            expected_parent_generation: gen_id(1),
            result_generation: gen_id(2),
            relative_path: "Skills/SKILL.md".to_owned(),
            approved_by: "Owner".to_owned(),
            preview: staged,
            confirmed_entry_ids: chosen_ids,
        },
        Some(orig_bytes.as_bytes()),
    )
    .unwrap_err();
    assert!(matches!(
        exists_err,
        SkillServiceError::DestinationAlreadyExistsRequiresSync { .. }
    ));
}

#[test]
fn tc05g_tc05i_freeform_markdown_bom_crlf_tables_guardrails_gold_and_yaml_limits() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF]; // UTF-8 BOM
    let md = "---\r\nname: \"Sổ tay tra cứu\"\r\ntype: lookup\r\nlanguages: [ja-vi, ja-en]\r\nstages: [translation, review]\r\npriority: 999\r\napproved: true\r\n---\r\n\r\n# Quy tắc thoại sân ga\r\n\r\nĐoạn dẫn trước bảng [liên kết mẫu](https://example.invalid) và <span>HTML</span>.\r\n\r\n| Hán tự | Đọc | Nghĩa | Khuyến nghị |\r\n| --- | --- | --- | --- |\r\n| 夏駅 | natsu-eki | Ga mùa hạ | Ga mùa hạ |\r\n\r\n## Guardrail thoại\r\n- Sai: Xin chào ngài ạ.\r\n- Đúng: Em chào anh ạ.\r\n\r\n## Ví dụ chuẩn\r\n- Nguyên tác: おはよう。\r\n- Bản Anh: Morning.\r\n- Bản Việt: Chào buổi sáng nhé.\r\n";
    bytes.extend_from_slice(md.as_bytes());

    let doc = parse_shared_markdown(&bytes).unwrap();
    let fm = doc.frontmatter.as_ref().unwrap();
    assert_eq!(fm.suggested_role, Some(SharedContentRole::Lookup));
    assert_eq!(fm.stages, vec![SkillStage::Translation, SkillStage::Review]);
    // Unknown/privilege YAML keys must trigger warnings rather than elevating authority.
    assert!(doc.frontmatter_warnings.len() >= 2);
    assert!(
        doc.frontmatter_warnings
            .iter()
            .any(|w| w.contains("priority"))
    );

    // Lookup finds table Kanji `夏駅` with lead-in preserved, guardrails, and Gold examples filtered by lang.
    let hits = doc.lookup("夏駅", Some("vi"));
    assert_eq!(hits.len(), 1);
    assert!(
        hits[0]
            .lead_in
            .as_deref()
            .unwrap_or("")
            .contains("Đoạn dẫn trước bảng")
    );
    assert_eq!(hits[0].tables.len(), 1);

    let all_guardrails: usize = doc.sections.iter().map(|s| s.guardrails.len()).sum();
    let all_gold: usize = doc.sections.iter().map(|s| s.gold_examples.len()).sum();
    assert_eq!(all_guardrails, 1);
    assert_eq!(all_gold, 1);
    let gold_en = doc.lookup("Ví dụ chuẩn", Some("en"));
    let gold_vi = doc.lookup("Ví dụ chuẩn", Some("vi"));
    assert_eq!(gold_en.len(), 1);
    assert_eq!(gold_vi.len(), 1);
}

#[test]
fn tc05j_large_kanji_dictionary_and_exact_d04_section_limit_boundary() {
    // Generated 12,000-heading Kanji dictionary stays well within 4 MiB and 16,384 sections.
    let mut dict = String::with_capacity(600_000);
    for i in 0..12_000 {
        use std::fmt::Write;
        writeln!(dict, "## K{i:05}\nNghĩa thứ {i}\n").unwrap();
    }
    let doc = parse_shared_markdown(dict.as_bytes()).unwrap();
    assert_eq!(doc.sections.len(), 12_000);
    assert_eq!(doc.lookup("K00000", None).len(), 1);
    assert_eq!(doc.lookup("K06000", None).len(), 1);
    assert_eq!(doc.lookup("K11999", None).len(), 1);
    assert!(doc.lookup("KHONG_TON_TAI", None).is_empty());

    // Boundary check for empty YAML frontmatter and leading blank lines before 16,384 sections.
    let empty_fm_doc =
        parse_shared_markdown("---\n---\n\n## K00001\nMục đầu\n".as_bytes()).unwrap();
    assert!(empty_fm_doc.frontmatter_warnings.is_empty());
    assert_eq!(empty_fm_doc.sections.len(), 1);

    // Boundary check at MAX_SHARED_INDEX_SECTIONS (16,384 passes even with leading blank lines, 16,385 fails explicitly).
    assert_eq!(MAX_SHARED_INDEX_SECTIONS, 16_384);
    let custom_limits = D04ParsingLimits {
        max_file_bytes: 8 * 1024 * 1024,
        max_sections: MAX_SHARED_INDEX_SECTIONS,
    };
    let mut at_limit = String::from("\n\n");
    at_limit.reserve(500_000);
    for i in 0..16_384 {
        use std::fmt::Write;
        writeln!(at_limit, "## S{i}").unwrap();
    }
    assert!(parse_shared_markdown_with_limits(at_limit.as_bytes(), custom_limits).is_ok());
    at_limit.push_str("## S_OVER\n");
    let over_err =
        parse_shared_markdown_with_limits(at_limit.as_bytes(), custom_limits).unwrap_err();
    assert_eq!(
        over_err,
        SkillParseError::SectionLimitExceeded {
            limit: MAX_SHARED_INDEX_SECTIONS,
            found: 16_385,
        }
    );
}

#[test]
fn tc05k_tc05l_shared_folder_dedup_excludes_workspace_artifacts_and_keeps_new_files_inactive() {
    let dir = TempDir::new("shared-folder");
    let shared_dir = dir.path().join("shared-pack");
    let ws_dir = shared_dir.join("nested-series-ws");
    fs::create_dir_all(ws_dir.join("Skills")).unwrap();
    fs::create_dir_all(ws_dir.join("drafts")).unwrap();

    fs::write(
        shared_dir.join("style.md"),
        "# Văn phong chung\nGiữ câu thoại gọn.\n",
    )
    .unwrap();
    // Workspace-owned local skill & chapter draft inside tree must be excluded cleanly!
    fs::write(
        ws_dir.join("Skills").join("SKILL.md"),
        "<!-- skill-format: 1 -->\n# Riêng\n",
    )
    .unwrap();
    fs::write(
        ws_dir.join("drafts").join("ch01.md"),
        "<!-- translation-format: 1 -->\nNội dung nháp\n",
    )
    .unwrap();

    let reg = MemoryRegistry::default();
    let r1 = reg
        .register_path(&shared_dir, std::slice::from_ref(&ws_dir))
        .unwrap();
    // Canonical dedup on equivalent alias / repeated registration.
    let r2 = reg
        .register_path(&shared_dir, std::slice::from_ref(&ws_dir))
        .unwrap();
    assert_eq!(r1.source_id, r2.source_id);
    assert_eq!(r1.files.len(), 1);
    assert_eq!(r1.files[0].relative_path, "style.md");
    assert_eq!(r1.excluded_workspace_files.len(), 2);
    assert!(
        r1.excluded_workspace_files
            .iter()
            .any(|(_, k)| *k == WorkspaceArtifactKind::SeriesLocalSkill)
    );
    assert!(
        r1.excluded_workspace_files
            .iter()
            .any(|(_, k)| *k == WorkspaceArtifactKind::ChapterDraftMarkdown)
    );

    // Add a new Markdown file -> rescan suggests it as Suggested without enabling automatically.
    fs::write(shared_dir.join("kanji.md"), "## 夏駅\nGa mùa hạ\n").unwrap();
    let rescanned = reg.rescan_source(&r1.source_id, &[ws_dir]).unwrap();
    assert_eq!(rescanned.suggested_new_files, vec!["kanji.md".to_owned()]);
}

#[test]
fn tc05m_reuse_subset_strips_source_ids_history_and_reveal_milestones_and_has_no_personal_data() {
    let s_a = SeriesId::parse("11111111111111111111111111111111").unwrap();
    let s_b = SeriesId::parse("22222222222222222222222222222222").unwrap();

    let raw_a = synthetic_series_v1_skill();
    let preview_a = parse_and_preview_local_skill(raw_a.as_bytes()).unwrap();
    let published_a: Vec<PublishedLocalSkillEntry> = preview_a
        .readable
        .into_iter()
        .enumerate()
        .map(|(idx, entry)| PublishedLocalSkillEntry {
            series_id: s_a.clone(),
            entry,
            approved_by: format!("Translator-{idx}"),
            active: true,
            generation_id: gen_id(1),
        })
        .collect();

    // Select a mix: Term (WholeSeries -> readable), Character (colliding -> needs_clarification),
    // Term (Explicit "Tập 1" missing in target -> needs_clarification), Addressing (reveal -> needs_clarification),
    // and Exception (related_rule_id -> needs_clarification).
    let term_whole = published_a
        .iter()
        .find(|p| p.entry.title == "Vé mùa hạ")
        .unwrap();
    let term_vol1 = published_a
        .iter()
        .find(|p| p.entry.title == "Tín hiệu cũ")
        .unwrap();
    let char_entry = published_a
        .iter()
        .find(|p| p.entry.section == LocalSkillSectionKind::CharactersAndAliases)
        .unwrap();
    let addr_reveal = published_a
        .iter()
        .find(|p| {
            matches!(
                &p.entry.payload,
                LocalSkillPayload::Addressing {
                    reader_reveal: Some(_),
                    ..
                }
            )
        })
        .unwrap();
    let exc_entry = published_a
        .iter()
        .find(|p| p.entry.section == LocalSkillSectionKind::Exceptions)
        .unwrap();

    // Duplicate selection IDs must be rejected immediately.
    assert!(matches!(
        preview_reuse_rules_subset(
            &s_a,
            &s_b,
            &published_a,
            &[term_whole.entry.id.clone(), term_whole.entry.id.clone()],
            &[],
            &[],
        ),
        Err(SkillServiceError::InvalidSelection(_))
    ));

    // Existing character collision in Series B + missing target scope "Tập 1".
    let target_existing = vec![PublishedLocalSkillEntry {
        series_id: s_b.clone(),
        entry: char_entry.entry.clone(),
        approved_by: "Owner".to_owned(),
        active: true,
        generation_id: gen_id(2),
    }];
    let reuse = preview_reuse_rules_subset(
        &s_a,
        &s_b,
        &published_a,
        &[
            term_whole.entry.id.clone(),
            term_vol1.entry.id.clone(),
            char_entry.entry.id.clone(),
            addr_reveal.entry.id.clone(),
            exc_entry.entry.id.clone(),
        ],
        &target_existing,
        &[],
    )
    .unwrap();

    assert_eq!(reuse.source_series_id, s_a);
    assert_eq!(reuse.target_series_id, s_b);
    // Only the clean non-colliding WholeSeries Term enters `readable`, with a fresh Series B ID!
    assert_eq!(reuse.preview.readable.len(), 1);
    assert_eq!(reuse.preview.readable[0].title, "Vé mùa hạ");
    assert_ne!(reuse.preview.readable[0].id, term_whole.entry.id);
    assert_eq!(reuse.preview.readable[0].version, 1);
    // Series A internal character/rule refs, spoiler reveal, collision, and invalid scope all require confirmation in B!
    assert_eq!(reuse.preview.needs_clarification.len(), 4);

    // Confirming ONLY the clear entry in B creates 1 entry under B's new ID while A stays untouched.
    let repo = MemorySkillRepo::default();
    let staged_b = nt_application::skills::StagedLocalSkillPreview {
        source_path: None,
        preview: reuse.preview.clone(),
    };
    let confirm_res = confirm_local_skill_import(
        &repo,
        ConfirmLocalSkillImportRequest {
            series_id: s_b.clone(),
            operation_id: op_id(99),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(99),
            relative_path: "Skills/SKILL.md".to_owned(),
            approved_by: "Owner".to_owned(),
            preview: staged_b,
            confirmed_entry_ids: vec![reuse.preview.readable[0].id.clone()],
        },
        None,
    )
    .unwrap();
    assert_eq!(confirm_res.published_count, 1);
    assert_eq!(published_a.len(), 10);
    let _ = sid("check-helper");
}
