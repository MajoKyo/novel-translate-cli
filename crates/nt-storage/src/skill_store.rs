//! Machine-local shared Skill library registry and Series-local Skill persistence (P03-T05 / D04).

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use nt_application::object_store::ImmutableObjectStore;
use nt_application::skills::{
    ConfirmLocalSkillImportRequest, ConfirmedLocalSkillDocument, LocalSkillEntry,
    LocalSkillHistoryRecord, LocalSkillPayload, LocalSkillPublishOutcome, LocalSkillScope,
    LocalSkillSectionKind, PublishedLocalSkillEntry, SKILL_FORMAT_VERSION, ScopeIdentifier,
    SeriesSharedSelection, SeriesSkillRepository, SharedContentRole, SharedLibraryRegistryPort,
    SharedLookupHit, SharedLookupQuery, SharedSourceFileRecord, SharedSourceRegistration,
    SkillServiceError, SkillStage, WorkspaceArtifactKind, detect_workspace_artifact,
    empty_local_skill_template, parse_shared_markdown, render_local_skill_markdown, sha256_bytes,
    validate_relative_workspace_path,
};
use nt_domain::object::ObjectHash;
use nt_domain::workspace::{
    GenerationCommitError, GenerationCommitResult, GenerationId, OperationId, SeriesId,
};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::SqliteGenerationWriter;
use crate::generation::{
    hash_field, lookup_operation, map_commit_sqlite_error, run_cas_generation_tx,
};
use crate::immutable_store::is_reparse_point;
use crate::revision_codec::{decode_fields, encode_fields};
use crate::workspace::open_read_only_workspace;

const SHARED_SEL_DOMAIN: &[u8] = b"nt-p03-shared-sel-v1";
const LOCAL_EMPTY_DOMAIN: &[u8] = b"nt-p03-local-empty-v1";
const LOCAL_CONFIRM_DOMAIN: &[u8] = b"nt-p03-local-confirm-v1";
const REGISTRY_HEADER: &str = "nt-shared-skills-registry-v1";

// =============================================================================
// Machine-local Shared Library Registry (read-in-place, atomic config file)
// =============================================================================

#[derive(Clone, Debug)]
pub struct FileSharedLibraryRegistry {
    registry_file: PathBuf,
}

impl FileSharedLibraryRegistry {
    pub fn open(registry_file: impl AsRef<Path>) -> Self {
        Self {
            registry_file: registry_file.as_ref().to_path_buf(),
        }
    }

    fn load_entries(&self) -> Result<Vec<SharedSourceRegistration>, SkillServiceError> {
        match fs::read(&self.registry_file) {
            Ok(bytes) => {
                let text = String::from_utf8(bytes).map_err(|_| {
                    SkillServiceError::StorageFailure("registry không phải UTF-8".to_owned())
                })?;
                decode_registry(&text)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(SkillServiceError::IoError(err.to_string())),
        }
    }

    fn save_entries(&self, entries: &[SharedSourceRegistration]) -> Result<(), SkillServiceError> {
        if let Some(parent) = self.registry_file.parent() {
            fs::create_dir_all(parent).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        }
        let encoded = encode_registry(entries);
        let dir = self
            .registry_file
            .parent()
            .unwrap_or_else(|| Path::new("."));
        let temp_path = dir.join(format!(
            ".registry-{}.tmp",
            nt_application::skills::sha256_hex(encoded.as_bytes())
        ));
        let mut temp = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temp_path)
            .map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        temp.write_all(encoded.as_bytes())
            .and_then(|()| temp.sync_all())
            .map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        drop(temp);
        fs::rename(&temp_path, &self.registry_file)
            .map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        Ok(())
    }
}

impl SharedLibraryRegistryPort for FileSharedLibraryRegistry {
    fn register_path(
        &self,
        path: &Path,
        excluded_workspace_roots: &[PathBuf],
    ) -> Result<SharedSourceRegistration, SkillServiceError> {
        reject_if_reparse_path(path)?;
        let canonical =
            fs::canonicalize(path).map_err(|e| SkillServiceError::SourceNotFound(e.to_string()))?;
        let excluded_canon: Vec<PathBuf> = excluded_workspace_roots
            .iter()
            .filter_map(|p| fs::canonicalize(p).ok())
            .collect();
        if excluded_canon
            .iter()
            .any(|ws| starts_with_canonical(&canonical, ws))
        {
            return Err(SkillServiceError::Parse(
                nt_application::skills::SkillParseError::ForbiddenWorkspaceArtifact(
                    WorkspaceArtifactKind::SeriesLocalSkill,
                ),
            ));
        }

        let mut existing = self.load_entries()?;
        let found_idx = existing
            .iter()
            .position(|entry| same_canonical_path(&entry.canonical_path, &canonical));
        let (source_id, prev_version, known_files) = match found_idx {
            Some(idx) => {
                let known: BTreeSet<String> = existing[idx]
                    .files
                    .iter()
                    .map(|f| f.relative_path.clone())
                    .collect();
                (
                    existing[idx].source_id.clone(),
                    existing[idx].config_version,
                    Some(known),
                )
            }
            None => {
                let norm = canonical_key_for_hash(&canonical);
                let hash = nt_application::skills::sha256_hex(norm.as_bytes());
                let sid = ScopeIdentifier::parse(format!("shared-{}", &hash[..16]))
                    .map_err(|e| SkillServiceError::StorageFailure(e.to_string()))?;
                (sid, 1, None)
            }
        };

        let mut scanned = scan_shared_target(
            &source_id,
            &canonical,
            &excluded_canon,
            prev_version,
            known_files.as_ref(),
        )?;
        match found_idx {
            Some(idx) => {
                let changed = existing[idx].files != scanned.files
                    || existing[idx].suggested_new_files != scanned.suggested_new_files
                    || existing[idx].excluded_workspace_files != scanned.excluded_workspace_files
                    || existing[idx].warnings != scanned.warnings;
                if changed {
                    scanned.config_version = prev_version + 1;
                    existing[idx] = scanned.clone();
                    self.save_entries(&existing)?;
                }
            }
            None => {
                existing.push(scanned.clone());
                self.save_entries(&existing)?;
            }
        }
        Ok(scanned)
    }

    fn list_registered(&self) -> Result<Vec<SharedSourceRegistration>, SkillServiceError> {
        self.load_entries()
    }

    fn rescan_source(
        &self,
        source_id: &ScopeIdentifier,
        excluded_workspace_roots: &[PathBuf],
    ) -> Result<SharedSourceRegistration, SkillServiceError> {
        let mut existing = self.load_entries()?;
        let Some(idx) = existing.iter().position(|e| &e.source_id == source_id) else {
            return Err(SkillServiceError::SourceNotFound(
                source_id.as_str().to_owned(),
            ));
        };
        let excluded_canon: Vec<PathBuf> = excluded_workspace_roots
            .iter()
            .filter_map(|p| fs::canonicalize(p).ok())
            .collect();
        let known_files: BTreeSet<String> = existing[idx]
            .files
            .iter()
            .map(|f| f.relative_path.clone())
            .collect();
        let canonical = existing[idx].canonical_path.clone();
        let next_ver = existing[idx].config_version + 1;
        let updated = scan_shared_target(
            source_id,
            &canonical,
            &excluded_canon,
            next_ver,
            Some(&known_files),
        )?;
        existing[idx] = updated.clone();
        self.save_entries(&existing)?;
        Ok(updated)
    }

    fn lookup_section(
        &self,
        source_id: &ScopeIdentifier,
        query: &SharedLookupQuery,
    ) -> Result<Vec<SharedLookupHit>, SkillServiceError> {
        let entries = self.load_entries()?;
        let Some(reg) = entries.iter().find(|e| &e.source_id == source_id) else {
            return Err(SkillServiceError::SourceNotFound(
                source_id.as_str().to_owned(),
            ));
        };
        let mut hits = Vec::new();
        for file_rec in &reg.files {
            let full_path = if reg.is_directory {
                reg.canonical_path.join(&file_rec.relative_path)
            } else {
                reg.canonical_path.clone()
            };
            let raw =
                fs::read(&full_path).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
            let doc = parse_shared_markdown(&raw)?;
            for sec in doc.lookup(&query.key, query.target_language.as_deref()) {
                hits.push(SharedLookupHit {
                    source_id: source_id.clone(),
                    relative_path: file_rec.relative_path.clone(),
                    source_sha256: doc.source_sha256,
                    section: sec.clone(),
                });
            }
        }
        Ok(hits)
    }
}

fn scan_shared_target(
    source_id: &ScopeIdentifier,
    canonical: &Path,
    excluded_roots: &[PathBuf],
    config_version: u64,
    prior_known_files: Option<&BTreeSet<String>>,
) -> Result<SharedSourceRegistration, SkillServiceError> {
    let meta =
        fs::symlink_metadata(canonical).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
    if is_reparse_point(&meta) {
        return Err(SkillServiceError::InvalidRelativePath(
            "không cho phép symlink hoặc NTFS junction trong thư viện chung".to_owned(),
        ));
    }
    let is_directory = meta.is_dir();
    let mut candidate_paths: Vec<(String, PathBuf)> = Vec::new();
    let mut files = Vec::new();
    let mut suggested_new_files = Vec::new();
    let mut excluded_workspace_files = Vec::new();
    let mut warnings = Vec::new();

    if is_directory {
        collect_markdown_files(
            canonical,
            canonical,
            excluded_roots,
            &mut candidate_paths,
            &mut excluded_workspace_files,
            &mut warnings,
        )?;
        candidate_paths.sort_by(|a, b| a.0.cmp(&b.0));
    } else {
        let name = canonical
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "skill.md".to_owned());
        candidate_paths.push((name, canonical.to_path_buf()));
    }

    for (rel, full_path) in candidate_paths {
        let entry_meta = fs::symlink_metadata(&full_path)
            .map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        if is_reparse_point(&entry_meta) {
            warnings.push(format!("Bỏ qua `{rel}` vì là symlink hoặc NTFS junction"));
            continue;
        }
        let path_canon =
            fs::canonicalize(&full_path).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        if excluded_roots
            .iter()
            .any(|ws| starts_with_canonical(&path_canon, ws))
        {
            excluded_workspace_files.push((rel.clone(), WorkspaceArtifactKind::SeriesLocalSkill));
            warnings.push(format!(
                "Loại trừ `{rel}` khỏi thư viện chung vì nằm trong workspace riêng"
            ));
            continue;
        }
        let raw = fs::read(&full_path).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        if let Some(artifact_kind) = detect_workspace_artifact(&raw) {
            excluded_workspace_files.push((rel.clone(), artifact_kind));
            warnings.push(format!(
                "Loại trừ `{rel}` khỏi thư viện chung vì là tệp nội bộ workspace ({artifact_kind:?})"
            ));
            continue;
        }
        if let Some(known) = prior_known_files
            && !known.contains(&rel)
        {
            // Newly discovered file stays Suggested only — NEVER auto-enabled (TC05k)!
            suggested_new_files.push(rel);
            continue;
        }
        let doc = parse_shared_markdown(&raw)?;
        warnings.extend(doc.frontmatter_warnings.iter().cloned());
        let role_hint = doc
            .frontmatter
            .as_ref()
            .and_then(|fm| fm.suggested_role)
            .or_else(|| doc.sections.first().map(|s| s.suggested_role))
            .unwrap_or(SharedContentRole::Reference);
        files.push(SharedSourceFileRecord {
            relative_path: rel,
            content_sha256: doc.source_sha256,
            byte_len: doc.byte_len,
            role_hint,
            section_count: doc.sections.len(),
        });
    }

    Ok(SharedSourceRegistration {
        source_id: source_id.clone(),
        canonical_path: canonical.to_path_buf(),
        is_directory,
        files,
        suggested_new_files,
        excluded_workspace_files,
        warnings,
        config_version,
    })
}

fn collect_markdown_files(
    root: &Path,
    dir: &Path,
    excluded_roots: &[PathBuf],
    out: &mut Vec<(String, PathBuf)>,
    excluded_workspace_files: &mut Vec<(String, WorkspaceArtifactKind)>,
    warnings: &mut Vec<String>,
) -> Result<(), SkillServiceError> {
    for entry in fs::read_dir(dir).map_err(|e| SkillServiceError::IoError(e.to_string()))? {
        let entry = entry.map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        let path = entry.path();
        let meta =
            fs::symlink_metadata(&path).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        if is_reparse_point(&meta) {
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| path.to_string_lossy().into_owned());
            warnings.push(format!("Bỏ qua `{rel}` vì là symlink hoặc NTFS junction"));
            continue;
        }
        if let Ok(canon) = fs::canonicalize(&path)
            && excluded_roots
                .iter()
                .any(|ws| starts_with_canonical(&canon, ws))
        {
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| path.to_string_lossy().into_owned());
            excluded_workspace_files.push((rel.clone(), WorkspaceArtifactKind::SeriesLocalSkill));
            warnings.push(format!(
                "Loại trừ `{rel}` khỏi thư viện chung vì thuộc thư mục workspace riêng"
            ));
            continue;
        }
        if meta.is_dir() {
            collect_markdown_files(
                root,
                &path,
                excluded_roots,
                out,
                excluded_workspace_files,
                warnings,
            )?;
        } else if meta.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| SkillServiceError::IoError(e.to_string()))?
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

// =============================================================================
// Series-Scoped Skill Persistence (SQLite + Safe Workspace File Creation)
// =============================================================================

#[derive(Clone, Debug)]
pub struct SqliteSeriesSkillRepository {
    root: PathBuf,
    series_id: SeriesId,
}

impl SqliteSeriesSkillRepository {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, SkillServiceError> {
        let root = root.as_ref().to_path_buf();
        let (conn, meta) = open_read_only_workspace(&root)?;
        drop(conn);
        if meta.schema_version < 7 {
            return Err(SkillServiceError::StorageFailure(
                "workspace schema < 7 chưa hỗ trợ Skill v7".to_owned(),
            ));
        }
        Ok(Self {
            root,
            series_id: meta.series.id,
        })
    }

    pub fn series_id(&self) -> &SeriesId {
        &self.series_id
    }
}

impl SeriesSkillRepository for SqliteSeriesSkillRepository {
    fn save_shared_selection(
        &self,
        selection: &SeriesSharedSelection,
        operation_id: OperationId,
        expected_parent_generation: GenerationId,
        result_generation: GenerationId,
    ) -> Result<GenerationCommitResult, SkillServiceError> {
        if selection.series_id != self.series_id {
            return Err(SkillServiceError::InvalidSelection(
                "chọn nguồn chung sai bộ truyện".to_owned(),
            ));
        }
        let writer = SqliteGenerationWriter::open(&self.root)?;
        writer.commit_shared_selection(
            selection.clone(),
            operation_id,
            expected_parent_generation,
            result_generation,
        )
    }

    fn list_shared_selections(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<SeriesSharedSelection>, SkillServiceError> {
        if series_id != &self.series_id {
            return Ok(Vec::new());
        }
        let (conn, _meta) = open_read_only_workspace(&self.root)?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let mut stmt = tx
            .prepare(
                "SELECT source_id, canonical_path, role, stages_encoded, enabled, pinned_sha256, config_version
                 FROM p03_shared_skill_selections
                 WHERE series_id = ?1
                 ORDER BY source_id",
            )
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let rows = stmt
            .query_map([series_id.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, [u8; 32]>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let mut out = Vec::new();
        for row in rows {
            let (sid, cpath, role_str, stages_enc, enabled, pinned, ver) =
                row.map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
            let source_id = ScopeIdentifier::parse(sid)
                .map_err(|e| SkillServiceError::StorageFailure(e.to_string()))?;
            let role = SharedContentRole::parse(&role_str).ok_or(
                SkillServiceError::GenerationCommit(GenerationCommitError::CorruptWorkspace),
            )?;
            let stage_strs = decode_fields(&stages_enc).map_err(|_| {
                SkillServiceError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
            })?;
            let mut stages = Vec::with_capacity(stage_strs.len());
            for s in stage_strs {
                let st = SkillStage::parse(s).ok_or(SkillServiceError::GenerationCommit(
                    GenerationCommitError::CorruptWorkspace,
                ))?;
                stages.push(st);
            }
            out.push(SeriesSharedSelection {
                series_id: series_id.clone(),
                source_id,
                canonical_path: PathBuf::from(cpath),
                role,
                stages,
                enabled: enabled != 0,
                pinned_sha256: pinned,
                config_version: u64::try_from(ver).unwrap_or(1),
            });
        }
        Ok(out)
    }

    fn create_empty_local_skill(
        &self,
        series_id: &SeriesId,
        series_title: &str,
        relative_path: &str,
        operation_id: OperationId,
        expected_parent_generation: GenerationId,
        result_generation: GenerationId,
    ) -> Result<LocalSkillPublishOutcome, SkillServiceError> {
        if series_id != &self.series_id {
            return Err(SkillServiceError::InvalidSelection(
                "sai bộ truyện khi tạo Skill trống".to_owned(),
            ));
        }
        validate_relative_workspace_path(relative_path)
            .map_err(|e| SkillServiceError::InvalidRelativePath(e.to_string()))?;
        let normalized_title = normalize_series_title(series_title);
        let content = empty_local_skill_template(&normalized_title);
        let content_sha256 = sha256_bytes(content.as_bytes());
        let target_path = resolve_workspace_subpath(&self.root, relative_path)?;

        let fingerprint = fingerprint_empty_local_skill(
            &self.series_id,
            &normalized_title,
            relative_path,
            content_sha256,
            &operation_id,
            &expected_parent_generation,
            &result_generation,
        );
        let (conn, _meta) = open_read_only_workspace(&self.root)?;
        if let Some(replayed) =
            lookup_operation(&conn, &self.series_id, &operation_id, fingerprint)?
        {
            ensure_replayed_file(
                &target_path,
                relative_path,
                content.as_bytes(),
                content_sha256,
            )?;
            return Ok(LocalSkillPublishOutcome {
                generation: replayed,
                relative_path: relative_path.to_owned(),
                content_sha256,
                published_count: 0,
            });
        }
        drop(conn);

        // ADR-004: create new file exclusively on disk BEFORE committing SQLite rows.
        write_new_workspace_file_exclusive(&target_path, relative_path, content.as_bytes())?;
        let writer = match SqliteGenerationWriter::open(&self.root) {
            Ok(w) => w,
            Err(err) => {
                let _ = fs::remove_file(&target_path);
                return Err(err.into());
            }
        };
        match writer.create_empty_local_skill(
            normalized_title,
            relative_path.to_owned(),
            content_sha256,
            operation_id,
            expected_parent_generation,
            result_generation,
        ) {
            Ok(generation) => Ok(LocalSkillPublishOutcome {
                generation,
                relative_path: relative_path.to_owned(),
                content_sha256,
                published_count: 0,
            }),
            Err(err) => {
                if !matches!(
                    err,
                    SkillServiceError::GenerationCommit(
                        GenerationCommitError::CommitOutcomeUnknown
                    )
                ) {
                    let _ = fs::remove_file(&target_path);
                }
                Err(err)
            }
        }
    }

    fn publish_confirmed_local_skill(
        &self,
        request: &ConfirmLocalSkillImportRequest,
        doc: &ConfirmedLocalSkillDocument,
    ) -> Result<LocalSkillPublishOutcome, SkillServiceError> {
        if request.series_id != self.series_id {
            return Err(SkillServiceError::InvalidSelection(
                "sai bộ truyện khi công bố Skill".to_owned(),
            ));
        }
        validate_relative_workspace_path(&request.relative_path)
            .map_err(|e| SkillServiceError::InvalidRelativePath(e.to_string()))?;
        let mut normalized_doc = doc.clone();
        normalized_doc.series_title = normalize_series_title(&doc.series_title);
        let rendered = render_local_skill_markdown(&normalized_doc);
        let content_sha256 = sha256_bytes(rendered.as_bytes());
        let target_path = resolve_workspace_subpath(&self.root, &request.relative_path)?;

        let fingerprint = fingerprint_local_skill_confirm(&self.series_id, request, content_sha256);
        let (conn, _meta) = open_read_only_workspace(&self.root)?;
        if let Some(replayed) =
            lookup_operation(&conn, &self.series_id, &request.operation_id, fingerprint)?
        {
            ensure_replayed_file(
                &target_path,
                &request.relative_path,
                rendered.as_bytes(),
                content_sha256,
            )?;
            return Ok(LocalSkillPublishOutcome {
                generation: replayed,
                relative_path: request.relative_path.clone(),
                content_sha256,
                published_count: normalized_doc.entries.len(),
            });
        }
        drop(conn);

        // ADR-004: create new file exclusively on disk BEFORE committing SQLite rows.
        write_new_workspace_file_exclusive(
            &target_path,
            &request.relative_path,
            rendered.as_bytes(),
        )?;
        let writer = match SqliteGenerationWriter::open(&self.root) {
            Ok(w) => w,
            Err(err) => {
                let _ = fs::remove_file(&target_path);
                return Err(err.into());
            }
        };
        match writer.commit_local_skill(request.clone(), normalized_doc, content_sha256) {
            Ok(outcome) => Ok(outcome),
            Err(err) => {
                if !matches!(
                    err,
                    SkillServiceError::GenerationCommit(
                        GenerationCommitError::CommitOutcomeUnknown
                    )
                ) {
                    let _ = fs::remove_file(&target_path);
                }
                Err(err)
            }
        }
    }

    fn load_local_skill_entries(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<PublishedLocalSkillEntry>, SkillServiceError> {
        if series_id != &self.series_id {
            return Ok(Vec::new());
        }
        let (conn, _meta) = open_read_only_workspace(&self.root)?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let mut stmt = tx
            .prepare(
                "SELECT entry_id, version, section_kind, title, scope_kind, scope_value,
                        payload_encoded, notes, source_line, approved_by, active, generation_id
                 FROM p03_local_skill_entries
                 WHERE series_id = ?1
                 ORDER BY entry_id",
            )
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let rows = stmt
            .query_map([series_id.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, i64>(10)?,
                    row.get::<_, String>(11)?,
                ))
            })
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;

        let mut out = Vec::new();
        for row in rows {
            let (
                id_str,
                version,
                sec_str,
                title,
                scope_kind,
                scope_val,
                payload_enc,
                notes,
                source_line,
                approved_by,
                active,
                gen_id,
            ) = row.map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
            let id = ScopeIdentifier::parse(id_str).map_err(|_| {
                SkillServiceError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
            })?;
            let section = parse_section_kind(&sec_str)?;
            let scope = match scope_kind.as_str() {
                "whole_series" => LocalSkillScope::WholeSeries,
                "explicit" => LocalSkillScope::Explicit(scope_val.unwrap_or_default()),
                _ => {
                    return Err(SkillServiceError::GenerationCommit(
                        GenerationCommitError::CorruptWorkspace,
                    ));
                }
            };
            let payload = decode_local_payload(section, &payload_enc)?;
            let generation_id = GenerationId::parse(gen_id).map_err(|_| {
                SkillServiceError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
            })?;
            out.push(PublishedLocalSkillEntry {
                series_id: series_id.clone(),
                entry: LocalSkillEntry {
                    id,
                    version: u64::try_from(version).unwrap_or(1),
                    section,
                    title,
                    scope,
                    payload,
                    notes,
                    source_line: usize::try_from(source_line).unwrap_or(1),
                },
                approved_by,
                active: active != 0,
                generation_id,
            });
        }
        Ok(out)
    }

    fn read_local_skill_history(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<LocalSkillHistoryRecord>, SkillServiceError> {
        if series_id != &self.series_id {
            return Ok(Vec::new());
        }
        let (conn, _meta) = open_read_only_workspace(&self.root)?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let mut stmt = tx
            .prepare(
                "SELECT entry_id, version, operation_id, action, summary, approved_by, created_at_utc_ms
                 FROM p03_local_skill_history
                 WHERE series_id = ?1
                 ORDER BY created_at_utc_ms, entry_id, version",
            )
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let rows = stmt
            .query_map([series_id.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let mut out = Vec::new();
        for row in rows {
            let (eid, ver, op, action, summary, approved_by, ts) =
                row.map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
            out.push(LocalSkillHistoryRecord {
                series_id: series_id.clone(),
                entry_id: ScopeIdentifier::parse(eid).map_err(|_| {
                    SkillServiceError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
                })?,
                version: u64::try_from(ver).unwrap_or(1),
                operation_id: OperationId::parse(op).map_err(|_| {
                    SkillServiceError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
                })?,
                action,
                summary,
                approved_by,
                created_at_utc_ms: ts,
            });
        }
        Ok(out)
    }
}

pub(crate) fn fingerprint_shared_selection(
    series_id: &SeriesId,
    selection: &SeriesSharedSelection,
    operation_id: &OperationId,
    expected_parent: &GenerationId,
    result_generation: &GenerationId,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, SHARED_SEL_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, operation_id.as_str().as_bytes());
    hash_field(&mut hasher, expected_parent.as_str().as_bytes());
    hash_field(&mut hasher, result_generation.as_str().as_bytes());
    hash_field(&mut hasher, selection.source_id.as_str().as_bytes());
    hash_field(
        &mut hasher,
        selection.canonical_path.to_string_lossy().as_bytes(),
    );
    hash_field(&mut hasher, selection.role.as_str().as_bytes());
    let mut sorted_stages: Vec<&str> = selection.stages.iter().map(|s| s.as_str()).collect();
    if sorted_stages.is_empty() {
        sorted_stages.extend(["translation", "review"]);
    }
    hasher.update((sorted_stages.len() as u64).to_be_bytes());
    for st in sorted_stages {
        hash_field(&mut hasher, st.as_bytes());
    }
    hasher.update([u8::from(selection.enabled)]);
    hash_field(&mut hasher, &selection.pinned_sha256);
    hasher.update(selection.config_version.to_be_bytes());
    hasher.finalize().into()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn commit_shared_selection_tx(
    connection: &mut Connection,
    store: &impl ImmutableObjectStore,
    series_id: &SeriesId,
    selection: SeriesSharedSelection,
    operation_id: OperationId,
    expected_parent: GenerationId,
    result_generation: GenerationId,
    fingerprint: [u8; 32],
) -> Result<GenerationCommitResult, SkillServiceError> {
    let stages_refs: Vec<&str> = selection.stages.iter().map(|s| s.as_str()).collect();
    let stages_encoded = if stages_refs.is_empty() {
        encode_fields(&["translation", "review"])
    } else {
        encode_fields(&stages_refs)
    };
    run_cas_generation_tx(
        connection,
        store,
        series_id,
        &operation_id,
        &expected_parent,
        &result_generation,
        fingerprint,
        |tx, updated_at| {
            tx.execute(
                "INSERT OR REPLACE INTO p03_shared_skill_selections (
                    series_id, source_id, canonical_path, role, stages_encoded,
                    enabled, pinned_sha256, config_version, generation_id, updated_at_utc_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                (
                    series_id.as_str(),
                    selection.source_id.as_str(),
                    selection.canonical_path.to_string_lossy().as_ref(),
                    selection.role.as_str(),
                    stages_encoded.as_str(),
                    i64::from(selection.enabled),
                    selection.pinned_sha256.as_slice(),
                    i64::try_from(selection.config_version).unwrap_or(1),
                    result_generation.as_str(),
                    updated_at,
                ),
            )
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
            Ok(())
        },
    )
}

pub(crate) fn fingerprint_empty_local_skill(
    series_id: &SeriesId,
    series_title: &str,
    relative_path: &str,
    content_sha256: [u8; 32],
    operation_id: &OperationId,
    expected_parent: &GenerationId,
    result_generation: &GenerationId,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, LOCAL_EMPTY_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, operation_id.as_str().as_bytes());
    hash_field(&mut hasher, expected_parent.as_str().as_bytes());
    hash_field(&mut hasher, result_generation.as_str().as_bytes());
    hash_field(&mut hasher, series_title.as_bytes());
    hash_field(&mut hasher, relative_path.as_bytes());
    hash_field(&mut hasher, &content_sha256);
    hasher.finalize().into()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn commit_empty_local_skill_tx(
    connection: &mut Connection,
    store: &impl ImmutableObjectStore,
    series_id: &SeriesId,
    series_title: String,
    relative_path: String,
    content_sha256: [u8; 32],
    operation_id: OperationId,
    expected_parent: GenerationId,
    result_generation: GenerationId,
    fingerprint: [u8; 32],
) -> Result<GenerationCommitResult, SkillServiceError> {
    run_cas_generation_tx(
        connection,
        store,
        series_id,
        &operation_id,
        &expected_parent,
        &result_generation,
        fingerprint,
        |tx, updated_at| {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM p03_local_skill_documents WHERE series_id = ?1 AND relative_path = ?2)",
                    (series_id.as_str(), relative_path.as_str()),
                    |r| r.get(0),
                )
                .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
            if exists {
                return Err(SkillServiceError::DestinationAlreadyExistsRequiresSync {
                    relative_path: relative_path.clone(),
                });
            }
            tx.execute(
                "INSERT INTO p03_local_skill_documents (
                    series_id, relative_path, format_version, series_title, content_sha256, generation_id, updated_at_utc_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                (
                    series_id.as_str(),
                    relative_path.as_str(),
                    i64::from(SKILL_FORMAT_VERSION),
                    series_title.as_str(),
                    content_sha256.as_slice(),
                    result_generation.as_str(),
                    updated_at,
                ),
            )
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
            Ok(())
        },
    )
}

pub(crate) fn fingerprint_local_skill_confirm(
    series_id: &SeriesId,
    request: &ConfirmLocalSkillImportRequest,
    content_sha256: [u8; 32],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, LOCAL_CONFIRM_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, request.operation_id.as_str().as_bytes());
    hash_field(
        &mut hasher,
        request.expected_parent_generation.as_str().as_bytes(),
    );
    hash_field(&mut hasher, request.result_generation.as_str().as_bytes());
    hash_field(&mut hasher, request.relative_path.as_bytes());
    hash_field(&mut hasher, request.approved_by.as_bytes());
    hash_field(&mut hasher, &request.preview.preview.source_sha256);
    hash_field(&mut hasher, &content_sha256);
    hasher.update((request.confirmed_entry_ids.len() as u64).to_be_bytes());
    for id in &request.confirmed_entry_ids {
        hash_field(&mut hasher, id.as_str().as_bytes());
    }
    hasher.finalize().into()
}

pub(crate) fn commit_local_skill_confirm_tx(
    connection: &mut Connection,
    store: &impl ImmutableObjectStore,
    series_id: &SeriesId,
    request: ConfirmLocalSkillImportRequest,
    doc: ConfirmedLocalSkillDocument,
    content_sha256: [u8; 32],
    fingerprint: [u8; 32],
) -> Result<LocalSkillPublishOutcome, SkillServiceError> {
    let generation = run_cas_generation_tx(
        connection,
        store,
        series_id,
        &request.operation_id,
        &request.expected_parent_generation,
        &request.result_generation,
        fingerprint,
        |tx, updated_at| {
            let doc_exists: Option<[u8; 32]> = tx
                .query_row(
                    "SELECT content_sha256 FROM p03_local_skill_documents WHERE series_id = ?1 AND relative_path = ?2",
                    (series_id.as_str(), request.relative_path.as_str()),
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
            if doc_exists.is_some() {
                return Err(SkillServiceError::DestinationAlreadyExistsRequiresSync {
                    relative_path: request.relative_path.clone(),
                });
            }
            tx.execute(
                "INSERT INTO p03_local_skill_documents (
                    series_id, relative_path, format_version, series_title, content_sha256, generation_id, updated_at_utc_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                (
                    series_id.as_str(),
                    request.relative_path.as_str(),
                    i64::from(doc.format_version),
                    doc.series_title.as_str(),
                    content_sha256.as_slice(),
                    request.result_generation.as_str(),
                    updated_at,
                ),
            )
            .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;

            for entry in &doc.entries {
                let (scope_kind, scope_val) = match &entry.scope {
                    LocalSkillScope::WholeSeries => ("whole_series", None),
                    LocalSkillScope::Explicit(val) => ("explicit", Some(val.as_str())),
                };
                let payload_enc = encode_local_payload(&entry.payload);
                tx.execute(
                    "INSERT INTO p03_local_skill_entries (
                        series_id, entry_id, version, section_kind, title, scope_kind, scope_value,
                        payload_encoded, notes, source_line, approved_by, active, generation_id, updated_at_utc_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1, ?12, ?13)",
                    (
                        series_id.as_str(),
                        entry.id.as_str(),
                        i64::try_from(entry.version).unwrap_or(1),
                        entry.section.as_str(),
                        entry.title.as_str(),
                        scope_kind,
                        scope_val,
                        payload_enc.as_str(),
                        entry.notes.as_deref(),
                        i64::try_from(entry.source_line).unwrap_or(1),
                        request.approved_by.as_str(),
                        request.result_generation.as_str(),
                        updated_at,
                    ),
                )
                .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;

                tx.execute(
                    "INSERT INTO p03_local_skill_history (
                        series_id, entry_id, version, operation_id, action, summary, approved_by, created_at_utc_ms
                    ) VALUES (?1, ?2, ?3, ?4, 'created', ?5, ?6, ?7)",
                    (
                        series_id.as_str(),
                        entry.id.as_str(),
                        i64::try_from(entry.version).unwrap_or(1),
                        request.operation_id.as_str(),
                        entry.title.as_str(),
                        request.approved_by.as_str(),
                        updated_at,
                    ),
                )
                .map_err(|e| SkillServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
            }
            Ok(())
        },
    )?;

    Ok(LocalSkillPublishOutcome {
        generation,
        relative_path: request.relative_path,
        content_sha256,
        published_count: doc.entries.len(),
    })
}

fn normalize_series_title(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        "Quy ước của bộ truyện".to_owned()
    } else {
        trimmed.chars().take(256).collect()
    }
}

pub(crate) fn reject_if_reparse_path(path: &Path) -> Result<(), SkillServiceError> {
    let mut cur = PathBuf::new();
    for comp in path.components() {
        cur.push(comp.as_os_str());
        if let Ok(meta) = fs::symlink_metadata(&cur)
            && is_reparse_point(&meta)
        {
            return Err(SkillServiceError::InvalidRelativePath(
                "không cho phép symlink hoặc NTFS junction trong đường dẫn nguồn".to_owned(),
            ));
        }
    }
    Ok(())
}

fn canonical_key_for_hash(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    {
        raw.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        raw.into_owned()
    }
}

fn same_canonical_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

pub(crate) fn starts_with_canonical(path: &Path, prefix: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut p_comps = path.components();
        for pre in prefix.components() {
            let Some(cur) = p_comps.next() else {
                return false;
            };
            if !cur
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&pre.as_os_str().to_string_lossy())
            {
                return false;
            }
        }
        true
    }
    #[cfg(not(windows))]
    {
        path.starts_with(prefix)
    }
}

fn resolve_workspace_subpath(
    root: &Path,
    relative_path: &str,
) -> Result<PathBuf, SkillServiceError> {
    let mut cur = fs::canonicalize(root).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
    for segment in relative_path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(SkillServiceError::InvalidRelativePath(
                relative_path.to_owned(),
            ));
        }
        cur.push(segment);
        if let Ok(meta) = fs::symlink_metadata(&cur)
            && is_reparse_point(&meta)
        {
            return Err(SkillServiceError::InvalidRelativePath(format!(
                "không cho phép symlink hoặc NTFS junction trong `{relative_path}`"
            )));
        }
    }
    Ok(cur)
}

fn ensure_replayed_file(
    target_path: &Path,
    relative_path: &str,
    expected_bytes: &[u8],
    expected_sha256: [u8; 32],
) -> Result<(), SkillServiceError> {
    match fs::symlink_metadata(target_path) {
        Ok(meta) => {
            if is_reparse_point(&meta) {
                return Err(SkillServiceError::InvalidRelativePath(format!(
                    "không cho phép symlink hoặc NTFS junction trong `{relative_path}`"
                )));
            }
            let actual =
                fs::read(target_path).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
            if sha256_bytes(&actual) == expected_sha256 {
                Ok(())
            } else {
                Err(SkillServiceError::DestinationAlreadyExistsRequiresSync {
                    relative_path: relative_path.to_owned(),
                })
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            write_new_workspace_file_exclusive(target_path, relative_path, expected_bytes)
        }
        Err(err) => Err(SkillServiceError::IoError(err.to_string())),
    }
}

fn write_new_workspace_file_exclusive(
    target_path: &Path,
    relative_path: &str,
    bytes: &[u8],
) -> Result<(), SkillServiceError> {
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).map_err(|e| SkillServiceError::IoError(e.to_string()))?;
    }
    let dir = target_path.parent().unwrap_or_else(|| Path::new("."));
    let temp_name = format!(
        ".nt-skill-tmp-{}-{}",
        std::process::id(),
        nt_application::skills::sha256_hex(bytes)
    );
    let temp_path = dir.join(temp_name);
    {
        let mut temp = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .or_else(|_| {
                OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&temp_path)
            })
            .map_err(|e| SkillServiceError::IoError(e.to_string()))?;
        if let Err(err) = temp.write_all(bytes).and_then(|()| temp.sync_all()) {
            drop(temp);
            let _ = fs::remove_file(&temp_path);
            return Err(SkillServiceError::IoError(err.to_string()));
        }
    }
    match fs::hard_link(&temp_path, target_path) {
        Ok(()) => {
            let _ = fs::remove_file(&temp_path);
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&temp_path);
            Err(SkillServiceError::DestinationAlreadyExistsRequiresSync {
                relative_path: relative_path.to_owned(),
            })
        }
        Err(err) if err.kind() == std::io::ErrorKind::Unsupported => {
            let _ = fs::remove_file(&temp_path);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(target_path)
                .map_err(|open_err| {
                    if open_err.kind() == std::io::ErrorKind::AlreadyExists {
                        SkillServiceError::DestinationAlreadyExistsRequiresSync {
                            relative_path: relative_path.to_owned(),
                        }
                    } else {
                        SkillServiceError::IoError(open_err.to_string())
                    }
                })?;
            if let Err(write_err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = fs::remove_file(target_path);
                return Err(SkillServiceError::IoError(write_err.to_string()));
            }
            Ok(())
        }
        Err(err) => {
            let _ = fs::remove_file(&temp_path);
            Err(SkillServiceError::IoError(err.to_string()))
        }
    }
}

fn encode_registry(entries: &[SharedSourceRegistration]) -> String {
    let mut blocks = Vec::with_capacity(entries.len() + 1);
    blocks.push(REGISTRY_HEADER.to_owned());
    for entry in entries {
        let mut file_recs = Vec::with_capacity(entry.files.len());
        for f in &entry.files {
            file_recs.push(encode_fields(&[
                f.relative_path.as_str(),
                &ObjectHash::from_bytes(f.content_sha256).to_hex(),
                &f.byte_len.to_string(),
                f.role_hint.as_str(),
                &f.section_count.to_string(),
            ]));
        }
        let file_refs: Vec<&str> = file_recs.iter().map(String::as_str).collect();
        let suggested_refs: Vec<&str> = entry
            .suggested_new_files
            .iter()
            .map(String::as_str)
            .collect();
        let excl_recs: Vec<String> = entry
            .excluded_workspace_files
            .iter()
            .map(|(p, k)| {
                let kind_str = match k {
                    WorkspaceArtifactKind::ChapterDraftMarkdown => "draft",
                    WorkspaceArtifactKind::SeriesLocalSkill => "local_skill",
                };
                encode_fields(&[p.as_str(), kind_str])
            })
            .collect();
        let excl_refs: Vec<&str> = excl_recs.iter().map(String::as_str).collect();
        let warn_refs: Vec<&str> = entry.warnings.iter().map(String::as_str).collect();
        blocks.push(encode_fields(&[
            entry.source_id.as_str(),
            entry.canonical_path.to_string_lossy().as_ref(),
            if entry.is_directory { "1" } else { "0" },
            &entry.config_version.to_string(),
            &encode_fields(&file_refs),
            &encode_fields(&suggested_refs),
            &encode_fields(&excl_refs),
            &encode_fields(&warn_refs),
        ]));
    }
    let refs: Vec<&str> = blocks.iter().map(String::as_str).collect();
    encode_fields(&refs)
}

fn decode_registry(encoded: &str) -> Result<Vec<SharedSourceRegistration>, SkillServiceError> {
    let blocks = decode_fields(encoded)
        .map_err(|_| SkillServiceError::StorageFailure("dữ liệu registry bị hỏng".to_owned()))?;
    if blocks.first().copied() != Some(REGISTRY_HEADER) {
        return Err(SkillServiceError::StorageFailure(
            "sai header registry thư viện chung".to_owned(),
        ));
    }
    let mut out = Vec::with_capacity(blocks.len().saturating_sub(1));
    let corrupt = || SkillServiceError::StorageFailure("dữ liệu registry bị hỏng".to_owned());
    for block in &blocks[1..] {
        let cols = decode_fields(block).map_err(|_| corrupt())?;
        if cols.len() != 8 {
            return Err(corrupt());
        }
        let source_id = ScopeIdentifier::parse(cols[0]).map_err(|_| corrupt())?;
        let canonical_path = PathBuf::from(cols[1]);
        let is_directory = cols[2] == "1";
        let config_version: u64 = cols[3].parse().map_err(|_| corrupt())?;

        let raw_files = decode_fields(cols[4]).map_err(|_| corrupt())?;
        let mut files = Vec::with_capacity(raw_files.len());
        for rf in raw_files {
            let fcols = decode_fields(rf).map_err(|_| corrupt())?;
            if fcols.len() != 5 {
                return Err(corrupt());
            }
            let hash = ObjectHash::parse(fcols[1]).map_err(|_| corrupt())?;
            files.push(SharedSourceFileRecord {
                relative_path: fcols[0].to_owned(),
                content_sha256: *hash.as_bytes(),
                byte_len: fcols[2].parse().map_err(|_| corrupt())?,
                role_hint: SharedContentRole::parse(fcols[3])
                    .unwrap_or(SharedContentRole::Reference),
                section_count: fcols[4].parse().map_err(|_| corrupt())?,
            });
        }
        let suggested_new_files = decode_fields(cols[5])
            .map_err(|_| corrupt())?
            .into_iter()
            .map(str::to_owned)
            .collect();
        let raw_excl = decode_fields(cols[6]).map_err(|_| corrupt())?;
        let mut excluded_workspace_files = Vec::with_capacity(raw_excl.len());
        for re in raw_excl {
            let ec = decode_fields(re).map_err(|_| corrupt())?;
            if ec.len() != 2 {
                return Err(corrupt());
            }
            let kind = match ec[1] {
                "draft" => WorkspaceArtifactKind::ChapterDraftMarkdown,
                _ => WorkspaceArtifactKind::SeriesLocalSkill,
            };
            excluded_workspace_files.push((ec[0].to_owned(), kind));
        }
        let warnings = decode_fields(cols[7])
            .map_err(|_| corrupt())?
            .into_iter()
            .map(str::to_owned)
            .collect();
        out.push(SharedSourceRegistration {
            source_id,
            canonical_path,
            is_directory,
            files,
            suggested_new_files,
            excluded_workspace_files,
            warnings,
            config_version,
        });
    }
    Ok(out)
}

pub(crate) fn encode_local_payload(payload: &LocalSkillPayload) -> String {
    match payload {
        LocalSkillPayload::Style { rule } => encode_fields(&[rule.as_str()]),
        LocalSkillPayload::Character {
            source_name,
            translated_name,
            aliases,
            reading,
        } => encode_fields(&[
            source_name.as_str(),
            translated_name.as_str(),
            &aliases.join(","),
            reading.as_deref().unwrap_or(""),
        ]),
        LocalSkillPayload::Term {
            source_term,
            translation,
            meaning,
            reading,
        } => encode_fields(&[
            source_term.as_str(),
            translation.as_str(),
            meaning.as_str(),
            reading.as_deref().unwrap_or(""),
        ]),
        LocalSkillPayload::Place {
            source_name,
            translated_name,
        } => encode_fields(&[source_name.as_str(), translated_name.as_str()]),
        LocalSkillPayload::Addressing {
            speaker,
            listener,
            self_term,
            call_term,
            effective_from,
            reader_reveal,
        } => encode_fields(&[
            speaker.as_str(),
            listener.as_str(),
            self_term.as_str(),
            call_term.as_str(),
            effective_from.as_str(),
            reader_reveal.as_deref().unwrap_or(""),
        ]),
        LocalSkillPayload::Exception {
            related_rule_id,
            rule_detail,
        } => encode_fields(&[
            related_rule_id.as_deref().unwrap_or(""),
            rule_detail.as_str(),
        ]),
    }
}

pub(crate) fn decode_local_payload(
    section: LocalSkillSectionKind,
    encoded: &str,
) -> Result<LocalSkillPayload, SkillServiceError> {
    let cols = decode_fields(encoded).map_err(|_| {
        SkillServiceError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
    })?;
    let corrupt = || SkillServiceError::GenerationCommit(GenerationCommitError::CorruptWorkspace);
    match section {
        LocalSkillSectionKind::Style => {
            if cols.len() != 1 {
                return Err(corrupt());
            }
            Ok(LocalSkillPayload::Style {
                rule: cols[0].to_owned(),
            })
        }
        LocalSkillSectionKind::CharactersAndAliases => {
            if cols.len() != 4 {
                return Err(corrupt());
            }
            let aliases = cols[2]
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            Ok(LocalSkillPayload::Character {
                source_name: cols[0].to_owned(),
                translated_name: cols[1].to_owned(),
                aliases,
                reading: (!cols[3].is_empty()).then(|| cols[3].to_owned()),
            })
        }
        LocalSkillSectionKind::TermsAndTitles => {
            if cols.len() != 4 {
                return Err(corrupt());
            }
            Ok(LocalSkillPayload::Term {
                source_term: cols[0].to_owned(),
                translation: cols[1].to_owned(),
                meaning: cols[2].to_owned(),
                reading: (!cols[3].is_empty()).then(|| cols[3].to_owned()),
            })
        }
        LocalSkillSectionKind::Places => {
            if cols.len() != 2 {
                return Err(corrupt());
            }
            Ok(LocalSkillPayload::Place {
                source_name: cols[0].to_owned(),
                translated_name: cols[1].to_owned(),
            })
        }
        LocalSkillSectionKind::Addressing => {
            if cols.len() != 6 {
                return Err(corrupt());
            }
            Ok(LocalSkillPayload::Addressing {
                speaker: cols[0].to_owned(),
                listener: cols[1].to_owned(),
                self_term: cols[2].to_owned(),
                call_term: cols[3].to_owned(),
                effective_from: cols[4].to_owned(),
                reader_reveal: (!cols[5].is_empty()).then(|| cols[5].to_owned()),
            })
        }
        LocalSkillSectionKind::Exceptions => {
            if cols.len() != 2 {
                return Err(corrupt());
            }
            Ok(LocalSkillPayload::Exception {
                related_rule_id: (!cols[0].is_empty()).then(|| cols[0].to_owned()),
                rule_detail: cols[1].to_owned(),
            })
        }
    }
}

pub(crate) fn parse_section_kind(raw: &str) -> Result<LocalSkillSectionKind, SkillServiceError> {
    LocalSkillSectionKind::ALL
        .iter()
        .copied()
        .find(|kind| kind.as_str() == raw)
        .ok_or(SkillServiceError::GenerationCommit(
            GenerationCommitError::CorruptWorkspace,
        ))
}
