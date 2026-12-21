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

// ---------------------------------------------------------------------------
// P03-T06 (TC06a–f) & P03-T07 (TC07a–g): Addressing & Context Resolver (V-05)
// ---------------------------------------------------------------------------

use nt_application::context::{
    AddressingException, AddressingQuery, AddressingResolution, AddressingUndeterminedReason,
    AliasRecord, AliasResolution, AliasUnresolvedReason, CharacterDirectory, CharacterEntity,
    ClarificationReason, ContentKind, ContextResolutionRequest, ContextStatus, ContextTier,
    DirectedAddressingRule, ExclusionReason, LocalRuleInput, NarrativePosition,
    PendingCandidateRule, RuleProvenance, RuleScope, SelectedPayload, SharedDirective,
    SharedSourceInput, SpeechKind, StoryInterval, StoryPosition,
    build_addressing_model_from_local_entries, parse_position_label, parse_story_interval_label,
    resolve_addressing, resolve_context_selection,
};
use nt_domain::revision::TranslationUnitId;
use nt_domain::workspace::VolumeId;

fn series_id(n: u128) -> SeriesId {
    SeriesId::parse(format!("{n:032x}")).unwrap()
}

fn vol_id(n: u128) -> VolumeId {
    VolumeId::parse(format!("{n:032x}")).unwrap()
}

fn mk_char(id: &str, jp: &str, vi: &str, aliases: Vec<AliasRecord>) -> CharacterEntity {
    CharacterEntity {
        id: sid(id),
        source_name: jp.to_owned(),
        translated_name: vi.to_owned(),
        aliases,
        version: 1,
        reader_reveal_from: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn mk_addr_rule(
    series: &SeriesId,
    id: &str,
    speaker: &str,
    listener: &str,
    self_term: &str,
    call_term: &str,
    story_interval: StoryInterval,
    reader_reveal_from: Option<NarrativePosition>,
) -> DirectedAddressingRule {
    DirectedAddressingRule {
        rule_id: sid(id),
        rule_version: 1,
        series_id: series.clone(),
        speaker_id: sid(speaker),
        listener_id: sid(listener),
        self_term: self_term.to_owned(),
        call_term: call_term.to_owned(),
        context_note: None,
        story_interval,
        reader_reveal_from,
        approved: true,
        active_synced: true,
        provenance: RuleProvenance::local(&sid(id), 1, None),
    }
}

fn mk_dir_sample() -> CharacterDirectory {
    CharacterDirectory::new(vec![
        mk_char(
            "char-a",
            "アン",
            "An",
            vec![AliasRecord::confirmed("An Nhỏ")],
        ),
        mk_char("char-b", "ミン", "Minh", vec![]),
        mk_char("char-c", "ハナ", "Hoa", vec![]),
    ])
    .unwrap()
}

fn mk_base_request(series: SeriesId, vol: VolumeId) -> ContextResolutionRequest {
    ContextResolutionRequest {
        series_id: series,
        volume_id: vol,
        chapter_anchor: Some(sid("ch-01")),
        scene_anchor: Some(sid("sc-01")),
        unit_id: Some(TranslationUnitId::from_bytes([7; 32])),
        target_language: "ja-vi".to_owned(),
        stage: SkillStage::Translation,
        content_kind: ContentKind::Dialogue,
        reading_position: NarrativePosition::at_scene(1, 1, 2),
        story_time: StoryPosition::at_scene(1, 1, 2),
        is_flashback: false,
        lookup_keys: Vec::new(),
        active_entity_ids: BTreeSet::new(),
        provided_conditions: BTreeSet::new(),
        addressing_queries: Vec::new(),
        optional_budget_bytes: None,
    }
}

fn mk_local_rule(
    series: &SeriesId,
    id: &str,
    topic: &str,
    value: &str,
    scope: RuleScope,
    version: u64,
) -> LocalRuleInput {
    LocalRuleInput {
        rule_id: sid(id),
        rule_version: version,
        series_id: series.clone(),
        topic_key: topic.to_owned(),
        directive_value: value.to_owned(),
        scope,
        story_interval: None,
        reader_reveal_from: None,
        stages: vec![SkillStage::Translation, SkillStage::Review],
        target_languages: vec!["ja-vi".to_owned()],
        required_conditions: Vec::new(),
        entity_ids: Vec::new(),
        approved: true,
        active_synced: true,
        provenance: RuleProvenance::local(&sid(id), 10, None),
    }
}

fn mk_shared_source(
    id: &str,
    rel_path: &str,
    enabled: bool,
    markdown: &str,
    directives: Vec<SharedDirective>,
) -> SharedSourceInput {
    let raw = markdown.as_bytes();
    let doc = parse_shared_markdown(raw).unwrap();
    SharedSourceInput {
        source_id: sid(id),
        relative_path: rel_path.to_owned(),
        enabled,
        stages: vec![SkillStage::Translation, SkillStage::Review],
        pinned_sha256: sha256_bytes(raw),
        config_version: 1,
        document: doc,
        directives,
    }
}

#[test]
fn tc06a_directed_addressing_separates_a_to_b_b_to_a_and_a_to_c() {
    let s = series_id(0x060a);
    let dir = mk_dir_sample();
    let rules = vec![
        mk_addr_rule(
            &s,
            "addr-ab",
            "char-a",
            "char-b",
            "em",
            "Senpai",
            StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
            None,
        ),
        mk_addr_rule(
            &s,
            "addr-ba",
            "char-b",
            "char-a",
            "anh",
            "em",
            StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
            None,
        ),
        mk_addr_rule(
            &s,
            "addr-ac",
            "char-a",
            "char-c",
            "tôi",
            "cậu",
            StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
            None,
        ),
    ];
    let pos = NarrativePosition::at_scene(1, 2, 1);

    // Alias "An Nhỏ" resolves cleanly to char-a and matches A->B.
    match resolve_addressing(
        &dir,
        &rules,
        &[],
        &AddressingQuery::dialogue(s.clone(), "An Nhỏ", "Minh", pos),
    ) {
        AddressingResolution::Resolved {
            base_rule_id,
            self_term,
            call_term,
            ..
        } => {
            assert_eq!(base_rule_id.as_str(), "addr-ab");
            assert_eq!(self_term, "em");
            assert_eq!(call_term, "Senpai");
        }
        other => panic!("expected A->B resolved, got {other:?}"),
    }

    match resolve_addressing(
        &dir,
        &rules,
        &[],
        &AddressingQuery::dialogue(s.clone(), "Minh", "An", pos),
    ) {
        AddressingResolution::Resolved {
            base_rule_id,
            self_term,
            call_term,
            ..
        } => {
            assert_eq!(base_rule_id.as_str(), "addr-ba");
            assert_eq!(self_term, "anh");
            assert_eq!(call_term, "em");
        }
        other => panic!("expected B->A resolved, got {other:?}"),
    }

    match resolve_addressing(
        &dir,
        &rules,
        &[],
        &AddressingQuery::dialogue(s.clone(), "An", "Hoa", pos),
    ) {
        AddressingResolution::Resolved {
            base_rule_id,
            self_term,
            call_term,
            ..
        } => {
            assert_eq!(base_rule_id.as_str(), "addr-ac");
            assert_eq!(self_term, "tôi");
            assert_eq!(call_term, "cậu");
        }
        other => panic!("expected A->C resolved, got {other:?}"),
    }

    // Reverse C->A has no rule; MUST stay Undetermined (never inferred from A->C!).
    match resolve_addressing(
        &dir,
        &rules,
        &[],
        &AddressingQuery::dialogue(s, "Hoa", "An", pos),
    ) {
        AddressingResolution::Undetermined { reason, .. } => {
            assert_eq!(reason, AddressingUndeterminedReason::NoMatchingRule);
        }
        other => panic!("expected C->A undetermined, got {other:?}"),
    }
}

#[test]
fn tc06b_flashback_uses_story_time_while_keeping_reading_position_reveal_filter() {
    let s = series_id(0x060b);
    let dir = mk_dir_sample();
    let rules = vec![
        mk_addr_rule(
            &s,
            "addr-early",
            "char-a",
            "char-b",
            "tôi",
            "cậu",
            StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
            None,
        ),
        mk_addr_rule(
            &s,
            "addr-later",
            "char-a",
            "char-b",
            "anh",
            "em",
            StoryInterval::from(StoryPosition::at_scene(2, 4, 46)),
            None,
        ),
    ];

    // Normal scene at vol 3 uses the later rule.
    match resolve_addressing(
        &dir,
        &rules,
        &[],
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(3, 1, 1),
        ),
    ) {
        AddressingResolution::Resolved {
            base_rule_id,
            self_term,
            call_term,
            is_flashback,
            ..
        } => {
            assert_eq!(base_rule_id.as_str(), "addr-later");
            assert_eq!((self_term.as_str(), call_term.as_str()), ("anh", "em"));
            assert!(!is_flashback);
        }
        other => panic!("expected present scene to use later rule, got {other:?}"),
    }

    // Flashback read at vol 3, set at vol 1 ch 2 MUST select the early tôi–cậu rule!
    match resolve_addressing(
        &dir,
        &rules,
        &[],
        &AddressingQuery::flashback_dialogue(
            s,
            "An",
            "Minh",
            NarrativePosition::at_scene(3, 1, 1),
            StoryPosition::at_scene(1, 2, 1),
        ),
    ) {
        AddressingResolution::Resolved {
            base_rule_id,
            self_term,
            call_term,
            is_flashback,
            ..
        } => {
            assert_eq!(base_rule_id.as_str(), "addr-early");
            assert_eq!((self_term.as_str(), call_term.as_str()), ("tôi", "cậu"));
            assert!(is_flashback);
        }
        other => panic!("expected flashback to use early rule, got {other:?}"),
    }
}

#[test]
fn tc06c_unrevealed_fact_is_blocked_and_scene_exception_stays_bounded() {
    let s = series_id(0x060c);
    let dir = mk_dir_sample();
    let rules = vec![mk_addr_rule(
        &s,
        "addr-secret",
        "char-a",
        "char-b",
        "em",
        "anh",
        StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
        Some(NarrativePosition::at_scene(2, 1, 1)),
    )];

    // Before reader_reveal_from (vol 1 ch 3 < vol 2 ch 1) -> blocked!
    match resolve_addressing(
        &dir,
        &rules,
        &[],
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(1, 3, 1),
        ),
    ) {
        AddressingResolution::Undetermined { reason, .. } => {
            assert_eq!(reason, AddressingUndeterminedReason::RuleRevealNotReached);
        }
        other => panic!("expected spoiler-blocked rule, got {other:?}"),
    }

    // After reader_reveal_from -> active, and scene exception applies only inside vol 2 ch 2 sc 1.
    let exc = AddressingException {
        exception_id: sid("exc-scene"),
        exception_version: 1,
        series_id: s.clone(),
        related_rule_id: sid("addr-secret"),
        speaker_id: None,
        listener_id: None,
        override_self_term: None,
        override_call_term: Some("Trưởng ban".to_owned()),
        scene_scope: StoryInterval::single_scene(2, 2, 1),
        reader_reveal_from: None,
        approved: true,
        active_synced: true,
        provenance: RuleProvenance::local(&sid("exc-scene"), 5, None),
    };
    match resolve_addressing(
        &dir,
        &rules,
        std::slice::from_ref(&exc),
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(2, 2, 1),
        ),
    ) {
        AddressingResolution::Resolved {
            self_term,
            call_term,
            applied_exception_id,
            dependencies,
            ..
        } => {
            assert_eq!(self_term, "em");
            assert_eq!(call_term, "Trưởng ban");
            assert_eq!(applied_exception_id, Some(sid("exc-scene")));
            assert_eq!(dependencies.len(), 2);
        }
        other => panic!("expected scene exception override, got {other:?}"),
    }
    match resolve_addressing(
        &dir,
        &rules,
        &[exc],
        &AddressingQuery::dialogue(s, "An", "Minh", NarrativePosition::at_scene(2, 2, 2)),
    ) {
        AddressingResolution::Resolved {
            self_term,
            call_term,
            applied_exception_id,
            ..
        } => {
            assert_eq!(self_term, "em");
            assert_eq!(call_term, "anh");
            assert!(applied_exception_id.is_none());
        }
        other => panic!("expected fallback after scene exception ends, got {other:?}"),
    }
}

#[test]
fn tc06d_ambiguous_alias_missing_listener_narration_and_quote_are_handled_strictly() {
    let s = series_id(0x060d);
    let dir = CharacterDirectory::new(vec![
        mk_char(
            "char-1",
            "A",
            "An",
            vec![AliasRecord::confirmed("Người Giữ Vé")],
        ),
        mk_char(
            "char-2",
            "B",
            "Bình",
            vec![AliasRecord::confirmed("Người Giữ Vé")],
        ),
    ])
    .unwrap();
    let rules = vec![mk_addr_rule(
        &s,
        "addr-12",
        "char-1",
        "char-2",
        "tôi",
        "cậu",
        StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
        None,
    )];
    let pos = NarrativePosition::at_scene(1, 1, 2);

    // Ambiguous alias -> Undetermined with both candidate IDs.
    match resolve_addressing(
        &dir,
        &rules,
        &[],
        &AddressingQuery::dialogue(s.clone(), "Người Giữ Vé", "Bình", pos),
    ) {
        AddressingResolution::Undetermined {
            reason,
            candidate_ids,
            ..
        } => {
            assert_eq!(reason, AddressingUndeterminedReason::SpeakerAliasUnresolved);
            assert_eq!(candidate_ids, vec![sid("char-1"), sid("char-2")]);
        }
        other => panic!("expected ambiguous speaker, got {other:?}"),
    }

    // Missing listener -> Undetermined.
    let mut missing_listener = AddressingQuery::dialogue(s.clone(), "An", "", pos);
    missing_listener.listener_ref = None;
    match resolve_addressing(&dir, &rules, &[], &missing_listener) {
        AddressingResolution::Undetermined { reason, .. } => {
            assert_eq!(reason, AddressingUndeterminedReason::MissingListener);
        }
        other => panic!("expected missing listener, got {other:?}"),
    }

    // Narration does not apply A->B dialogue pronouns.
    let mut narration = AddressingQuery::dialogue(s.clone(), "An", "Bình", pos);
    narration.speech_kind = SpeechKind::Narration;
    match resolve_addressing(&dir, &rules, &[], &narration) {
        AddressingResolution::NotApplicable { speech_kind, .. } => {
            assert_eq!(speech_kind, SpeechKind::Narration);
        }
        other => panic!("expected narration not applicable, got {other:?}"),
    }

    // Quote with explicit quoted speaker/listener and quoted story_time works cleanly.
    let mut quote = AddressingQuery::dialogue(s, "An", "Bình", pos);
    quote.speech_kind = SpeechKind::Quote;
    match resolve_addressing(&dir, &rules, &[], &quote) {
        AddressingResolution::Resolved { call_term, .. } => assert_eq!(call_term, "cậu"),
        other => panic!("expected explicit quote to resolve, got {other:?}"),
    }
}

#[test]
fn tc06e_shared_alias_across_reveal_threshold_and_flashback_never_leaks_identity() {
    let s = series_id(0x060e);
    let reveal_pos = NarrativePosition::at_scene(2, 1, 1);
    let dir = CharacterDirectory::new(vec![
        mk_char(
            "char-1",
            "甲",
            "An",
            vec![AliasRecord::confirmed("Mặt Nạ Bạc").with_reveal(reveal_pos)],
        ),
        mk_char(
            "char-2",
            "乙",
            "Minh",
            vec![AliasRecord::confirmed("Mặt Nạ Bạc").with_reveal(reveal_pos)],
        ),
    ])
    .unwrap();
    let rules = vec![
        mk_addr_rule(
            &s,
            "addr-early",
            "char-1",
            "char-2",
            "tôi",
            "cậu",
            StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
            None,
        ),
        mk_addr_rule(
            &s,
            "addr-late",
            "char-1",
            "char-2",
            "anh",
            "em",
            StoryInterval::from(StoryPosition::at_scene(2, 2, 1)),
            None,
        ),
    ];

    // Before reveal: identity MUST NOT be guessed or leaked.
    let before = dir.resolve_entity(
        "Mặt Nạ Bạc",
        NarrativePosition::at_scene(1, 3, 1),
        StoryPosition::at_scene(1, 1, 2),
        None,
    );
    match before {
        AliasResolution::Undetermined { reason, .. } => {
            assert_eq!(reason, AliasUnresolvedReason::RevealNotReached);
        }
        other => panic!("expected reveal-blocked alias, got {other:?}"),
    }

    // After reveal WITHOUT disambiguation hint: still Ambiguous (both share alias).
    let after_no_hint = dir.resolve_entity(
        "Mặt Nạ Bạc",
        NarrativePosition::at_scene(2, 3, 1),
        StoryPosition::at_scene(1, 1, 2),
        None,
    );
    assert!(matches!(after_no_hint, AliasResolution::Ambiguous { .. }));

    // After reveal WITH hint in a flashback set at vol 1 ch 1 sc 2: picks early rule + exact direction.
    let mut fb = AddressingQuery::flashback_dialogue(
        s,
        "Mặt Nạ Bạc",
        "Minh",
        NarrativePosition::at_scene(2, 3, 1),
        StoryPosition::at_scene(1, 1, 2),
    );
    fb.speaker_hint_id = Some(sid("char-1"));
    match resolve_addressing(&dir, &rules, &[], &fb) {
        AddressingResolution::Resolved {
            speaker_id,
            base_rule_id,
            self_term,
            call_term,
            ..
        } => {
            assert_eq!(speaker_id, sid("char-1"));
            assert_eq!(base_rule_id, sid("addr-early"));
            assert_eq!((self_term.as_str(), call_term.as_str()), ("tôi", "cậu"));
        }
        other => panic!("expected flashback resolution with hint, got {other:?}"),
    }
}

#[test]
fn tc06f_local_skill_example_addressing_and_station_exception_expire_and_never_reverse() {
    let example_md = r#"<!-- skill-format: 1 -->
# Sân ga mùa hạ

## Nhân vật và bí danh

### An
- ID: char-01
- Tên gốc: アン
- Tên dịch: An
- Bí danh: An Nhỏ

### Minh
- ID: char-02
- Tên gốc: ミン
- Tên dịch: Minh

## Xưng hô

### An nói với Minh
- ID: addr-01
- Người nói: char-01
- Người nghe: char-02
- Tự xưng: em
- Cách gọi: Senpai
- Hiệu lực từ: Lần đầu gặp nhau tại Ga Mây
- Độc giả biết từ: Tập 1, chương 1, cảnh 2

## Ngoại lệ

### Khi phát thanh ở sân ga
- ID: exception-01
- Quy tắc liên quan: addr-01
- Phạm vi: Tập 1, chương 3, cảnh 1
- Cách gọi: Trưởng ban
"#;

    let preview = parse_and_preview_local_skill(example_md.as_bytes()).unwrap();
    assert!(preview.needs_clarification.is_empty());

    let s = series_id(0x060f);
    let entries: Vec<_> = preview
        .readable
        .into_iter()
        .map(|e| (e, true, true))
        .collect();

    // Without milestone binding, prose milestone is surfaced explicitly in `unresolved_entries`.
    let unbound =
        build_addressing_model_from_local_entries(&s, &entries, &BTreeMap::new()).unwrap();
    assert_eq!(unbound.unresolved_entries.len(), 1);
    assert_eq!(unbound.unresolved_entries[0].entry_id, sid("addr-01"));

    // With explicit milestone binding: test meeting, broadcast exception, post-broadcast fallback, and reverse.
    let mut milestones = BTreeMap::new();
    milestones.insert(
        "Lần đầu gặp nhau tại Ga Mây".to_owned(),
        StoryPosition::at_scene(1, 1, 2),
    );
    let model = build_addressing_model_from_local_entries(&s, &entries, &milestones).unwrap();
    assert!(model.unresolved_entries.is_empty());

    // Scene 1-1-2: Senpai
    match resolve_addressing(
        &model.directory,
        &model.rules,
        &model.exceptions,
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(1, 1, 2),
        ),
    ) {
        AddressingResolution::Resolved {
            self_term,
            call_term,
            applied_exception_id,
            ..
        } => {
            assert_eq!((self_term.as_str(), call_term.as_str()), ("em", "Senpai"));
            assert!(applied_exception_id.is_none());
        }
        other => panic!("expected Senpai at meeting scene, got {other:?}"),
    }

    // Scene 1-3-1: Broadcast exception -> Trưởng ban (keeps self_term = em)
    match resolve_addressing(
        &model.directory,
        &model.rules,
        &model.exceptions,
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(1, 3, 1),
        ),
    ) {
        AddressingResolution::Resolved {
            self_term,
            call_term,
            applied_exception_id,
            ..
        } => {
            assert_eq!(
                (self_term.as_str(), call_term.as_str()),
                ("em", "Trưởng ban")
            );
            assert_eq!(applied_exception_id, Some(sid("exception-01")));
        }
        other => panic!("expected Trưởng ban at broadcast scene, got {other:?}"),
    }

    // Scene 1-3-2: Exception expired -> back to Senpai
    match resolve_addressing(
        &model.directory,
        &model.rules,
        &model.exceptions,
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(1, 3, 2),
        ),
    ) {
        AddressingResolution::Resolved {
            self_term,
            call_term,
            applied_exception_id,
            ..
        } => {
            assert_eq!((self_term.as_str(), call_term.as_str()), ("em", "Senpai"));
            assert!(applied_exception_id.is_none());
        }
        other => panic!("expected fallback to Senpai after exception, got {other:?}"),
    }

    // Reverse Minh -> An is NOT inferred!
    match resolve_addressing(
        &model.directory,
        &model.rules,
        &model.exceptions,
        &AddressingQuery::dialogue(s, "Minh", "An", NarrativePosition::at_scene(1, 3, 1)),
    ) {
        AddressingResolution::Undetermined { reason, .. } => {
            assert_eq!(reason, AddressingUndeterminedReason::NoMatchingRule);
        }
        other => panic!("expected reverse Minh->An undetermined, got {other:?}"),
    }
}

#[test]
fn tc07a_order_invariance_local_override_and_disabled_source_exclusion() {
    let s = series_id(0x070a);
    let v1 = vol_id(1);
    let req = mk_base_request(s.clone(), v1.clone());
    let dir = mk_dir_sample();

    let src_enabled = mk_shared_source(
        "src-a",
        "guideline-a.md",
        true,
        "# Senpai\nGiữ Senpai.\n",
        vec![SharedDirective {
            directive_id: sid("sh-senpai"),
            topic_key: "term:先輩".to_owned(),
            directive_value: "Senpai".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: Vec::new(),
            source_line: 2,
        }],
    );
    let src_disabled = mk_shared_source(
        "src-disabled",
        "off.md",
        false,
        "# Off\nIgnored.\n",
        vec![SharedDirective {
            directive_id: sid("sh-off"),
            topic_key: "term:先輩".to_owned(),
            directive_value: "chú".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: Vec::new(),
            source_line: 1,
        }],
    );
    let local_override = mk_local_rule(
        &s,
        "local-senpai",
        "term:先輩",
        "anh",
        RuleScope::Volume(v1),
        2,
    );

    let res1 = resolve_context_selection(
        &req,
        &dir,
        &[],
        &[],
        std::slice::from_ref(&local_override),
        &[src_enabled.clone(), src_disabled.clone()],
        &[],
    );
    let res2 = resolve_context_selection(
        &req,
        &dir,
        &[],
        &[],
        &[local_override],
        &[src_disabled, src_enabled],
        &[],
    );

    assert_eq!(res1.status, ContextStatus::Ready);
    assert_eq!(res1.selection_fingerprint, res2.selection_fingerprint);
    assert_eq!(res1.mandatory_items.len(), 1);
    assert_eq!(res1.mandatory_items[0].item_id, "local-senpai");
    assert_eq!(res1.superseded_items.len(), 1);
    assert_eq!(res1.superseded_items[0].item_id, "sh-senpai");
    assert!(
        res1.excluded_items.iter().any(|e| {
            e.item_id == "src-disabled" && e.reason == ExclusionReason::SourceDisabled
        })
    );
}

#[test]
fn tc07b_conflicting_mandatory_shared_guidelines_report_both_sources() {
    let s = series_id(0x070b);
    let v1 = vol_id(1);
    let req = mk_base_request(s, v1);
    let dir = mk_dir_sample();

    let src1 = mk_shared_source(
        "src-1",
        "guide-1.md",
        true,
        "# G1\n",
        vec![SharedDirective {
            directive_id: sid("sh-g1"),
            topic_key: "style:honorific".to_owned(),
            directive_value: "giữ hậu tố Nhật".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: Vec::new(),
            source_line: 3,
        }],
    );
    let src2 = mk_shared_source(
        "src-2",
        "guide-2.md",
        true,
        "# G2\n",
        vec![SharedDirective {
            directive_id: sid("sh-g2"),
            topic_key: "style:honorific".to_owned(),
            directive_value: "bỏ hậu tố Nhật".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: Vec::new(),
            source_line: 7,
        }],
    );

    let res_fwd = resolve_context_selection(
        &req,
        &dir,
        &[],
        &[],
        &[],
        &[src1.clone(), src2.clone()],
        &[],
    );
    let res_rev = resolve_context_selection(&req, &dir, &[], &[], &[], &[src2, src1], &[]);

    assert_eq!(res_fwd.status, ContextStatus::BlockedByConflict);
    assert_eq!(res_fwd.selection_fingerprint, res_rev.selection_fingerprint);
    assert_eq!(res_fwd.conflicts.len(), 1);
    let conflict_ids: Vec<_> = res_fwd.conflicts[0]
        .sources
        .iter()
        .map(|x| x.item_id.as_str())
        .collect();
    assert_eq!(conflict_ids, vec!["sh-g1", "sh-g2"]);
}

#[test]
fn tc07c_unapproved_candidates_wrong_scope_pending_sync_and_future_rules_are_excluded() {
    let s = series_id(0x070c);
    let v1 = vol_id(1);
    let v2 = vol_id(2);
    let req = mk_base_request(s.clone(), v1);
    let dir = mk_dir_sample();

    let wrong_scope = mk_local_rule(&s, "local-v2", "term:a", "A", RuleScope::Volume(v2), 1);
    let mut pending_sync =
        mk_local_rule(&s, "local-sync", "term:b", "B", RuleScope::WholeSeries, 1);
    pending_sync.active_synced = false;
    let mut future_rule =
        mk_local_rule(&s, "local-future", "term:c", "C", RuleScope::WholeSeries, 1);
    future_rule.reader_reveal_from = Some(NarrativePosition::at_scene(3, 1, 1));
    let pending_cand = PendingCandidateRule {
        candidate_id: sid("cand-01"),
        topic_key: "term:d".to_owned(),
        proposed_value: "D".to_owned(),
        provenance: RuleProvenance::local(&sid("cand-01"), 1, None),
    };

    let res = resolve_context_selection(
        &req,
        &dir,
        &[],
        &[],
        &[wrong_scope, pending_sync, future_rule],
        &[],
        &[pending_cand],
    );

    assert_eq!(res.status, ContextStatus::Ready);
    assert!(res.mandatory_items.is_empty());
    let reasons: BTreeMap<_, _> = res
        .excluded_items
        .iter()
        .map(|e| (e.item_id.as_str(), e.reason))
        .collect();
    assert_eq!(
        reasons.get("local-v2"),
        Some(&ExclusionReason::ScopeMismatch)
    );
    assert_eq!(
        reasons.get("local-sync"),
        Some(&ExclusionReason::PendingSync)
    );
    assert_eq!(
        reasons.get("local-future"),
        Some(&ExclusionReason::FutureRevealFiltered)
    );
    assert_eq!(
        reasons.get("cand-01"),
        Some(&ExclusionReason::UnapprovedCandidate)
    );
}

#[test]
fn tc07d_supplied_dependencies_include_every_selected_rule_source_and_addressing_pair() {
    let s = series_id(0x070d);
    let v1 = vol_id(1);
    let dir = mk_dir_sample();
    let addr_rules = vec![mk_addr_rule(
        &s,
        "addr-ab",
        "char-a",
        "char-b",
        "em",
        "Senpai",
        StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
        None,
    )];
    let mut req = mk_base_request(s.clone(), v1.clone());
    req.lookup_keys = vec!["雲".to_owned()];
    req.addressing_queries = vec![AddressingQuery::dialogue(
        s.clone(),
        "An",
        "Minh",
        req.reading_position,
    )];
    let local = mk_local_rule(
        &s,
        "style-01",
        "style:tone",
        "câu ngắn",
        RuleScope::Volume(v1),
        3,
    );
    let shared = mk_shared_source(
        "src-kanji",
        "kanji.md",
        true,
        "# 雲\nHán-Việt: Vân.\n",
        Vec::new(),
    );

    let res = resolve_context_selection(&req, &dir, &addr_rules, &[], &[local], &[shared], &[]);
    assert_eq!(res.status, ContextStatus::Ready);
    assert_eq!(res.mandatory_items.len(), 1);
    assert_eq!(res.optional_items.len(), 1);
    let dep_keys: BTreeSet<_> = res
        .supplied_dependencies
        .iter()
        .map(|d| d.canonical_key())
        .collect();
    assert!(dep_keys.contains("rule:style-01"));
    assert!(dep_keys.contains("shared_source:src-kanji"));
    assert!(dep_keys.contains("addressing_pair:addr-ab:char-a:char-b"));
}

#[test]
fn tc07e_separates_missing_evidence_clarification_from_mandatory_conflict() {
    let s = series_id(0x070e);
    let v1 = vol_id(1);
    let mut req = mk_base_request(s.clone(), v1);
    let dir = CharacterDirectory::new(vec![
        mk_char("c1", "A", "An", vec![AliasRecord::confirmed("Bạn")]),
        mk_char("c2", "B", "Bình", vec![AliasRecord::confirmed("Bạn")]),
    ])
    .unwrap();
    req.addressing_queries = vec![AddressingQuery::dialogue(
        s,
        "Bạn",
        "Bình",
        req.reading_position,
    )];

    let src1 = mk_shared_source(
        "src-1",
        "a.md",
        true,
        "# A\n",
        vec![SharedDirective {
            directive_id: sid("sh-1"),
            topic_key: "style:quote".to_owned(),
            directive_value: "dấu ngoặc kép".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: Vec::new(),
            source_line: 1,
        }],
    );
    let src2 = mk_shared_source(
        "src-2",
        "b.md",
        true,
        "# B\n",
        vec![SharedDirective {
            directive_id: sid("sh-2"),
            topic_key: "style:quote".to_owned(),
            directive_value: "gạch đầu dòng".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: Vec::new(),
            source_line: 1,
        }],
    );

    let res = resolve_context_selection(&req, &dir, &[], &[], &[], &[src1, src2], &[]);
    assert_eq!(res.conflicts.len(), 1);
    assert_eq!(res.conflicts[0].topic_key, "style:quote");
    assert_eq!(res.clarifications.len(), 1);
    assert_eq!(
        res.clarifications[0].reason,
        ClarificationReason::AmbiguousAlias
    );
    assert_eq!(res.status, ContextStatus::BlockedByConflict);
}

#[test]
fn tc07f_two_series_sharing_library_with_example_vs_mandatory_guideline() {
    let series_a = series_id(0x07fa);
    let series_b = series_id(0x07fb);
    let v1 = vol_id(1);
    let dir = mk_dir_sample();

    let shared_with_example = mk_shared_source(
        "shared-lib",
        "honorific.md",
        true,
        "---\ntype: example\nlanguages: [ja-vi]\n---\n\n# 先輩\n- Gốc: 先輩！\n- Việt: Anh ơi!\n- Giải thích: mẫu tham khảo\n",
        vec![SharedDirective {
            directive_id: sid("sh-senpai"),
            topic_key: "term:先輩".to_owned(),
            directive_value: "Senpai".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: Vec::new(),
            source_line: 6,
        }],
    );

    // Series A has no override -> keeps mandatory "Senpai"; example "Anh ơi!" stays advisory!
    let mut req_a = mk_base_request(series_a, v1.clone());
    req_a.lookup_keys = vec!["先輩".to_owned()];
    let res_a = resolve_context_selection(
        &req_a,
        &dir,
        &[],
        &[],
        &[],
        std::slice::from_ref(&shared_with_example),
        &[],
    );
    assert_eq!(res_a.status, ContextStatus::Ready);
    assert_eq!(res_a.mandatory_items.len(), 1);
    assert!(matches!(
        &res_a.mandatory_items[0].payload,
        SelectedPayload::RuleDirective { value, .. } if value == "Senpai"
    ));
    assert!(
        res_a
            .optional_items
            .iter()
            .any(|i| i.tier == ContextTier::SharedExample)
    );

    // Series B overrides "先輩" -> "anh" from scene 3 onwards; before scene 3 uses "Senpai".
    let rule_b = LocalRuleInput {
        rule_id: sid("b-senpai"),
        rule_version: 1,
        series_id: series_b.clone(),
        topic_key: "term:先輩".to_owned(),
        directive_value: "anh".to_owned(),
        scope: RuleScope::WholeSeries,
        story_interval: Some(StoryInterval::from(StoryPosition::at_scene(1, 1, 3))),
        reader_reveal_from: None,
        stages: vec![SkillStage::Translation],
        target_languages: vec!["ja-vi".to_owned()],
        required_conditions: Vec::new(),
        entity_ids: Vec::new(),
        approved: true,
        active_synced: true,
        provenance: RuleProvenance::local(&sid("b-senpai"), 1, None),
    };
    let mut req_b_before = mk_base_request(series_b.clone(), v1.clone());
    req_b_before.story_time = StoryPosition::at_scene(1, 1, 2);
    let res_b_before = resolve_context_selection(
        &req_b_before,
        &dir,
        &[],
        &[],
        std::slice::from_ref(&rule_b),
        std::slice::from_ref(&shared_with_example),
        &[],
    );
    assert!(matches!(
        &res_b_before.mandatory_items[0].payload,
        SelectedPayload::RuleDirective { value, .. } if value == "Senpai"
    ));

    let mut req_b_after = mk_base_request(series_b, v1);
    req_b_after.story_time = StoryPosition::at_scene(1, 1, 3);
    let res_b_after = resolve_context_selection(
        &req_b_after,
        &dir,
        &[],
        &[],
        &[rule_b],
        &[shared_with_example],
        &[],
    );
    assert!(matches!(
        &res_b_after.mandatory_items[0].payload,
        SelectedPayload::RuleDirective { value, .. } if value == "anh"
    ));
}

#[test]
fn tc07g_missing_activation_condition_language_stage_and_optional_budget() {
    let s = series_id(0x0709);
    let v1 = vol_id(1);
    let dir = mk_dir_sample();

    let shared = mk_shared_source(
        "src-cond",
        "cond.md",
        true,
        "# 雲\nHán-Việt: Vân (rất dài để kiểm ngân sách tùy chọn).\n",
        vec![SharedDirective {
            directive_id: sid("sh-formal"),
            topic_key: "style:formal".to_owned(),
            directive_value: "kính ngữ trang trọng".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: vec!["court_scene".to_owned()],
            source_line: 1,
        }],
    );

    // Missing `court_scene` condition -> NeedsClarification!
    let mut req = mk_base_request(s, v1);
    req.lookup_keys = vec!["雲".to_owned()];
    req.optional_budget_bytes = Some(4);
    let res_missing = resolve_context_selection(
        &req,
        &dir,
        &[],
        &[],
        &[],
        std::slice::from_ref(&shared),
        &[],
    );
    assert_eq!(res_missing.status, ContextStatus::NeedsClarification);
    assert_eq!(res_missing.clarifications.len(), 1);
    assert_eq!(
        res_missing.clarifications[0].reason,
        ClarificationReason::MissingActivationCondition
    );
    assert!(
        res_missing
            .excluded_items
            .iter()
            .any(|e| { e.reason == ExclusionReason::OverOptionalBudget })
    );

    // Supply `court_scene` condition and switch to Review stage -> Translation-only directive excluded!
    req.provided_conditions.insert("court_scene".to_owned());
    let res_ready = resolve_context_selection(
        &req,
        &dir,
        &[],
        &[],
        &[],
        std::slice::from_ref(&shared),
        &[],
    );
    assert_eq!(res_ready.status, ContextStatus::Ready);
    assert_eq!(res_ready.mandatory_items.len(), 1);

    req.stage = SkillStage::Review;
    let res_review = resolve_context_selection(
        &req,
        &dir,
        &[],
        &[],
        &[],
        std::slice::from_ref(&shared),
        &[],
    );
    assert_eq!(res_review.status, ContextStatus::Ready);
    assert!(res_review.mandatory_items.is_empty());
    assert!(
        res_review
            .excluded_items
            .iter()
            .any(|e| { e.item_id == "sh-formal" && e.reason == ExclusionReason::StageMismatch })
    );
}

// ---------------------------------------------------------------------------
// P03-CP04 / r02 remediation regressions (CP04-B01..CP04-B07)
// ---------------------------------------------------------------------------

#[test]
fn cp04_b01_dialogue_mandatory_rule_is_excluded_on_narration_without_blocking() {
    let s = series_id(0x0401);
    let v1 = vol_id(1);
    let dir = mk_dir_sample();

    let mut local_dialogue = mk_local_rule(
        &s,
        "local-dialogue",
        "style:honorific",
        "giữ hậu tố Nhật trong thoại",
        RuleScope::WholeSeries,
        1,
    );
    local_dialogue.required_conditions = vec!["dialogue".to_owned()];

    let shared = mk_shared_source(
        "src-b01",
        "dialogue.md",
        true,
        "# Quy tắc\n",
        vec![SharedDirective {
            directive_id: sid("sh-dialogue"),
            topic_key: "style:speech".to_owned(),
            directive_value: "lời thoại tự nhiên".to_owned(),
            mandatory: true,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: vec!["hội thoại".to_owned()],
            source_line: 2,
        }],
    );

    let mut narration_req = mk_base_request(s.clone(), v1.clone());
    narration_req.content_kind = ContentKind::Narration;
    let res = resolve_context_selection(
        &narration_req,
        &dir,
        &[],
        &[],
        std::slice::from_ref(&local_dialogue),
        std::slice::from_ref(&shared),
        &[],
    );
    assert_eq!(res.status, ContextStatus::Ready);
    assert!(res.clarifications.is_empty());
    assert!(res.mandatory_items.is_empty());
    let reasons: BTreeMap<_, _> = res
        .excluded_items
        .iter()
        .map(|e| (e.item_id.as_str(), e.reason))
        .collect();
    assert_eq!(
        reasons.get("local-dialogue"),
        Some(&ExclusionReason::ContentKindMismatch)
    );
    assert_eq!(
        reasons.get("sh-dialogue"),
        Some(&ExclusionReason::ContentKindMismatch)
    );

    // Unknown activation condition still produces NeedsClarification.
    local_dialogue.required_conditions = vec!["court_scene".to_owned()];
    let res_unknown =
        resolve_context_selection(&narration_req, &dir, &[], &[], &[local_dialogue], &[], &[]);
    assert_eq!(res_unknown.status, ContextStatus::NeedsClarification);
    assert_eq!(
        res_unknown.clarifications[0].reason,
        ClarificationReason::MissingActivationCondition
    );
}

#[test]
fn cp04_b02_supplied_dependencies_include_optional_directives_and_omit_budget_cut_sources() {
    let s = series_id(0x0402);
    let v1 = vol_id(1);
    let dir = mk_dir_sample();

    let src_opt = mk_shared_source(
        "src-opt",
        "opt.md",
        true,
        "# Tham khảo\n",
        vec![SharedDirective {
            directive_id: sid("opt-note"),
            topic_key: "ref:note".to_owned(),
            directive_value: "Ghi chú ngắn".to_owned(),
            mandatory: false,
            languages: vec!["ja-vi".to_owned()],
            stages: vec![SkillStage::Translation],
            required_conditions: Vec::new(),
            source_line: 1,
        }],
    );
    let src_cut = mk_shared_source(
        "src-cut",
        "cut.md",
        true,
        "# 雲\nNội dung tra cứu rất dài vượt quá ngân sách nhỏ để kiểm loại dependency.\n",
        Vec::new(),
    );

    let mut req = mk_base_request(s, v1);
    req.lookup_keys = vec!["雲".to_owned()];
    req.optional_budget_bytes = Some(40);
    let res = resolve_context_selection(&req, &dir, &[], &[], &[], &[src_opt, src_cut], &[]);
    assert_eq!(res.status, ContextStatus::Ready);
    assert!(res.optional_items.iter().any(|i| i.item_id == "opt-note"));
    assert!(
        res.excluded_items
            .iter()
            .any(|e| e.item_id.starts_with("src-cut:")
                && e.reason == ExclusionReason::OverOptionalBudget)
    );
    let dep_keys: BTreeSet<_> = res
        .supplied_dependencies
        .iter()
        .map(|d| d.canonical_key())
        .collect();
    assert!(dep_keys.contains("shared_source:src-opt"));
    assert!(!dep_keys.contains("shared_source:src-cut"));
}

#[test]
fn cp04_b03_bridges_synthetic_v1_fixture_vietnamese_names_and_space_or_block_labels() {
    assert_eq!(parse_position_label("Tập 1 Chương 1"), Some((1, 1, 0, 0)));
    assert_eq!(
        parse_story_interval_label("Tập 02 / Chương 04 / đoạn 046"),
        Some(StoryInterval::closed(
            StoryPosition::new(2, 4, 0, 46),
            StoryPosition::new(2, 4, 0, 46),
        ))
    );
    assert_eq!(
        parse_story_interval_label("Tập 1 Chương 1"),
        Some(StoryInterval::single_chapter(1, 1))
    );

    let preview = parse_and_preview_local_skill(synthetic_series_v1_skill().as_bytes()).unwrap();
    let s = series_id(0x0403);
    let entries: Vec<_> = preview
        .readable
        .into_iter()
        .map(|e| (e, true, true))
        .collect();
    let model = build_addressing_model_from_local_entries(&s, &entries, &BTreeMap::new()).unwrap();
    assert!(
        model.unresolved_entries.is_empty(),
        "unexpected unresolved entries: {:?}",
        model.unresolved_entries
    );

    // `An -> Minh` matches char-01 -> char-02 resolved from Vietnamese names in `synthetic_series_v1_skill()`.
    match resolve_addressing(
        &model.directory,
        &model.rules,
        &model.exceptions,
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(2, 1, 1),
        ),
    ) {
        AddressingResolution::Resolved {
            self_term,
            call_term,
            applied_exception_id,
            ..
        } => {
            assert_eq!((self_term.as_str(), call_term.as_str()), ("em", "anh"));
            assert!(applied_exception_id.is_none());
        }
        other => panic!("expected An->Minh resolved, got {other:?}"),
    }

    // In Tập 1 Chương 1, exception applies (`tôi / cậu`).
    match resolve_addressing(
        &model.directory,
        &model.rules,
        &model.exceptions,
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(1, 1, 1),
        ),
    ) {
        AddressingResolution::Resolved {
            call_term,
            applied_exception_id,
            ..
        } => {
            assert_eq!(call_term, "tôi / cậu");
            assert!(applied_exception_id.is_some());
        }
        other => panic!("expected scene exception in ch 1, got {other:?}"),
    }

    // Unknown ID `char-999` MUST land in `unresolved_entries`, never silently accepted.
    let bad_md = r#"<!-- skill-format: 1 -->
# Thử lỗi ID

## Nhân vật và bí danh
### An
- ID: char-01
- Tên gốc: 安
- Tên dịch: An

## Xưng hô
### Sai ID
- ID: addr-bad
- Người nói: char-01
- Người nghe: char-999
- Tự xưng: tôi
- Cách gọi: cậu
- Hiệu lực từ: Tập 1 Chương 1
"#;
    let bad_preview = parse_and_preview_local_skill(bad_md.as_bytes()).unwrap();
    let bad_entries: Vec<_> = bad_preview
        .readable
        .into_iter()
        .map(|e| (e, true, true))
        .collect();
    let bad_model =
        build_addressing_model_from_local_entries(&s, &bad_entries, &BTreeMap::new()).unwrap();
    assert_eq!(bad_model.rules.len(), 0);
    assert_eq!(bad_model.unresolved_entries.len(), 1);
    assert_eq!(bad_model.unresolved_entries[0].entry_id, sid("addr-bad"));
}

#[test]
fn cp04_b04_unbounded_exception_rejected_and_overlapping_bounded_vs_open_reports_conflict() {
    let s = series_id(0x0404);
    let dir = mk_dir_sample();

    // Builder rejects `Explicit("Toàn bộ bộ truyện")` exception without end bound.
    let unbounded_md = r#"<!-- skill-format: 1 -->
# Thử ngoại lệ vô hạn

## Nhân vật và bí danh
### An
- ID: char-01
- Tên gốc: 安
- Tên dịch: An

### Minh
- ID: char-02
- Tên gốc: ミン
- Tên dịch: Minh

## Xưng hô
### An nói với Minh
- ID: addr-01
- Người nói: An
- Người nghe: Minh
- Tự xưng: em
- Cách gọi: Senpai
- Hiệu lực từ: Tập 1 Chương 1

## Ngoại lệ
### Ngoại lệ không kết thúc
- ID: exc-infinite
- Quy tắc liên quan: addr-01
- Cách gọi: Trưởng ban
- Phạm vi: Toàn bộ bộ truyện
"#;
    let preview = parse_and_preview_local_skill(unbounded_md.as_bytes()).unwrap();
    let entries: Vec<_> = preview
        .readable
        .into_iter()
        .map(|e| (e, true, true))
        .collect();
    let model = build_addressing_model_from_local_entries(&s, &entries, &BTreeMap::new()).unwrap();
    assert!(model.exceptions.is_empty());
    assert!(
        model
            .unresolved_entries
            .iter()
            .any(|u| u.entry_id == sid("exc-infinite"))
    );

    // Direct `resolve_addressing` also excludes unbounded exception.
    let unbounded_exc = AddressingException {
        exception_id: sid("exc-direct"),
        exception_version: 1,
        series_id: s.clone(),
        related_rule_id: sid("r-open"),
        speaker_id: None,
        listener_id: None,
        override_self_term: None,
        override_call_term: Some("Vô hạn".to_owned()),
        scene_scope: StoryInterval::whole_series(),
        reader_reveal_from: None,
        approved: true,
        active_synced: true,
        provenance: RuleProvenance::local(&sid("exc-direct"), 1, None),
    };
    let older_bounded = mk_addr_rule(
        &s,
        "r-bounded-old",
        "char-a",
        "char-b",
        "tôi",
        "cậu",
        StoryInterval::closed(
            StoryPosition::at_scene(1, 1, 1),
            StoryPosition::at_scene(3, 1, 1),
        ),
        None,
    );
    let newer_open = mk_addr_rule(
        &s,
        "r-open",
        "char-a",
        "char-b",
        "anh",
        "em",
        StoryInterval::from(StoryPosition::at_scene(2, 1, 1)),
        None,
    );
    match resolve_addressing(
        &dir,
        &[older_bounded, newer_open.clone()],
        std::slice::from_ref(&unbounded_exc),
        &AddressingQuery::dialogue(
            s.clone(),
            "An",
            "Minh",
            NarrativePosition::at_scene(2, 2, 1),
        ),
    ) {
        AddressingResolution::Conflict {
            conflicting_rule_ids,
            conflicting_sources,
            ..
        } => {
            assert_eq!(
                conflicting_rule_ids,
                vec![sid("r-bounded-old"), sid("r-open")]
            );
            assert_eq!(conflicting_sources.len(), 2);
            assert_eq!(conflicting_sources[0].rule_version, 1);
            assert_eq!(conflicting_sources[0].call_term, "cậu");
        }
        other => {
            panic!("expected Conflict for overlapping older bounded vs newer open, got {other:?}")
        }
    }

    // With only newer open + unbounded exception: unbounded exception is excluded cleanly.
    match resolve_addressing(
        &dir,
        &[newer_open],
        &[unbounded_exc],
        &AddressingQuery::dialogue(s, "An", "Minh", NarrativePosition::at_scene(2, 2, 1)),
    ) {
        AddressingResolution::Resolved {
            call_term,
            applied_exception_id,
            excluded_rules,
            ..
        } => {
            assert_eq!(call_term, "em");
            assert!(applied_exception_id.is_none());
            assert!(
                excluded_rules
                    .iter()
                    .any(|e| e.rule_id == sid("exc-direct"))
            );
        }
        other => panic!("expected unbounded exception excluded, got {other:?}"),
    }
}

#[test]
fn cp04_b05_multirole_section_emits_table_gold_and_guardrail_and_matches_vi_to_ja_vi() {
    let s = series_id(0x0405);
    let v1 = vol_id(1);
    let dir = mk_dir_sample();

    let multi_md = r#"---
type: lookup
languages: [vi]
---

# 雲
Từ vựng chỉ mây và bảng Hán-Việt.

| Hán tự | Hán-Việt | Ghi chú |
|---|---|---|
| 雲 | Vân | mây |

- Gốc: 雲が流れる
- Việt: Mây trôi
- Giải thích: mẫu câu tả cảnh

- Sai: Đám khí nước trôi
- Đúng: Mây trôi
- Giải thích: dùng từ tự nhiên
"#;
    let shared = mk_shared_source("src-multi", "multi.md", true, multi_md, Vec::new());
    let mut req = mk_base_request(s.clone(), v1.clone());
    req.lookup_keys = vec!["雲".to_owned()];

    let res = resolve_context_selection(&req, &dir, &[], &[], &[], &[shared], &[]);
    assert_eq!(res.status, ContextStatus::Ready);
    assert!(
        res.optional_items
            .iter()
            .any(|i| matches!(i.payload, SelectedPayload::LookupSection { .. }))
    );
    assert!(
        res.optional_items
            .iter()
            .any(|i| matches!(i.payload, SelectedPayload::GoldExample { .. }))
    );
    assert!(
        res.optional_items
            .iter()
            .any(|i| matches!(i.payload, SelectedPayload::Guardrail { .. }))
    );

    // Language tag boundary check: `vi` matches `ja-vi`, `en` and `svi` do not!
    let doc_en =
        parse_shared_markdown(b"---\nlanguages: [en]\n---\n\n# \xe9\x9b\xb2\nCloud.\n").unwrap();
    assert!(doc_en.lookup("雲", Some("ja-vi")).is_empty());
    let doc_svi =
        parse_shared_markdown(b"---\nlanguages: [svi]\n---\n\n# \xe9\x9b\xb2\nOther.\n").unwrap();
    assert!(doc_svi.lookup("雲", Some("vi")).is_empty());
    assert!(doc_svi.lookup("雲", Some("ja-vi")).is_empty());
}

#[test]
fn cp04_b06_fingerprint_covers_addressing_deps_values_shadowed_local_unit_none_and_cross_series() {
    let s = series_id(0x0406);
    let other_s = series_id(0x0499);
    let v1 = vol_id(1);
    let dir = mk_dir_sample();

    // 1. Broader WholeSeries rule shadowed by Volume rule appears in `superseded_items`.
    let broad = mk_local_rule(
        &s,
        "local-broad",
        "style:tone",
        "dài",
        RuleScope::WholeSeries,
        1,
    );
    let narrow = mk_local_rule(
        &s,
        "local-narrow",
        "style:tone",
        "ngắn",
        RuleScope::Volume(v1.clone()),
        1,
    );
    // 2. Unit scope with [0; 32] MUST NOT match when `request.unit_id` is `None`.
    let zero_unit = mk_local_rule(
        &s,
        "local-zero-unit",
        "term:zero",
        "KHÔNG ĐƯỢC KHỚP",
        RuleScope::Unit {
            volume_id: v1.clone(),
            unit_id: TranslationUnitId::from_bytes([0; 32]),
        },
        1,
    );

    let mut req = mk_base_request(s.clone(), v1.clone());
    req.unit_id = None;
    req.addressing_queries = vec![
        AddressingQuery::dialogue(s.clone(), "An", "Minh", req.reading_position),
        AddressingQuery::dialogue(other_s, "An", "Minh", req.reading_position),
    ];

    let addr_v1 = mk_addr_rule(
        &s,
        "addr-1",
        "char-a",
        "char-b",
        "em",
        "Senpai",
        StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
        None,
    );
    let mut addr_v2 = addr_v1.clone();
    addr_v2.call_term = "anh".to_owned();

    let res1 = resolve_context_selection(
        &req,
        &dir,
        &[addr_v1],
        &[],
        &[broad.clone(), narrow.clone(), zero_unit.clone()],
        &[],
        &[],
    );
    let res2 = resolve_context_selection(
        &req,
        &dir,
        &[addr_v2],
        &[],
        &[broad, narrow, zero_unit],
        &[],
        &[],
    );
    assert!(
        res1.superseded_items
            .iter()
            .any(|x| x.item_id == "local-broad" && x.overridden_by_rule_id == sid("local-narrow"))
    );
    assert!(
        res1.excluded_items
            .iter()
            .any(|e| e.item_id == "local-zero-unit" && e.reason == ExclusionReason::ScopeMismatch)
    );
    assert!(
        res1.excluded_items
            .iter()
            .any(|e| e.reason == ExclusionReason::CrossSeriesExcluded)
    );
    assert_eq!(res1.addressing_resolutions.len(), 1);
    assert_ne!(
        res1.selection_fingerprint, res2.selection_fingerprint,
        "fingerprint must change when addressing call_term changes"
    );

    // 3. Addressing Conflict forwards real `version` and `value` into `ContextConflict.sources`.
    let c1 = mk_addr_rule(
        &s,
        "addr-c1",
        "char-a",
        "char-b",
        "tôi",
        "cậu",
        StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
        None,
    );
    let mut c2 = mk_addr_rule(
        &s,
        "addr-c2",
        "char-a",
        "char-b",
        "em",
        "anh",
        StoryInterval::from(StoryPosition::at_scene(1, 1, 1)),
        None,
    );
    c2.rule_version = 4;
    req.addressing_queries = vec![AddressingQuery::dialogue(
        s,
        "An",
        "Minh",
        req.reading_position,
    )];
    let res_conf = resolve_context_selection(&req, &dir, &[c1, c2], &[], &[], &[], &[]);
    assert_eq!(res_conf.status, ContextStatus::BlockedByConflict);
    assert_eq!(res_conf.conflicts[0].sources[0].version, 1);
    assert_eq!(res_conf.conflicts[0].sources[0].value, "tôi / cậu");
    assert_eq!(res_conf.conflicts[0].sources[1].version, 4);
    assert_eq!(res_conf.conflicts[0].sources[1].value, "em / anh");
}

#[test]
fn cp04_b07_contradictory_disambiguating_hint_returns_hint_mismatch() {
    let dir = mk_dir_sample();
    let res = dir.resolve_entity(
        "An Nhỏ",
        NarrativePosition::at_scene(1, 1, 1),
        StoryPosition::at_scene(1, 1, 1),
        Some(&sid("char-b")),
    );
    match res {
        AliasResolution::Undetermined { reason, .. } => {
            assert_eq!(reason, AliasUnresolvedReason::HintMismatch);
        }
        other => panic!("expected HintMismatch, got {other:?}"),
    }
}
