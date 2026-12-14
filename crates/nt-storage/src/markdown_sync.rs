//! Three-way Markdown synchronization and marker re-attachment for P03-T03.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use nt_application::object_store::ImmutableObjectStore;
use nt_application::revision::{
    MarkdownSyncRepository, OutboxJobStatus, RelinkCandidate, RelinkChoice, RelinkSegment,
    RelinkSegmentReason, RevisionCommitError, RevisionReadError, SyncConflictChoice,
    SyncMarkdownConfirmOutcome, SyncMarkdownConfirmRequest, SyncMarkdownError,
    SyncMarkdownPreviewOutcome, SyncMarkdownPreviewRequest, SyncUnitPlan, SyncUnitResolution,
    TranslationUnitSnapshot,
};
use nt_domain::draft_sync::{
    DraftSyncInspection, OrphanReason, ThreeWayUnitMerge, inspect_draft_markdown_for_sync,
    three_way_merge_unit,
};
use nt_domain::draft_template::{
    DraftProjectedUnit, DraftProjectionSpec, DraftTemplateError, render_draft_markdown,
};
use nt_domain::revision::{
    OutboxJobId, ProjectionId, RevisionId, RevisionWriteRequest, SourceScopeAnchor,
    TranslationUnitId, TranslationUnitKey,
};
use nt_domain::workspace::{
    GenerationCommitError, GenerationCommitResult, GenerationId, OperationId, SeriesId, VolumeId,
};
use rusqlite::{OptionalExtension, Transaction};
use sha2::{Digest, Sha256};

use crate::FileObjectStore;
use crate::SqliteGenerationWriter;
use crate::outbox::{
    CheckedReplaceOutcome, replace_file_preserving_external, resolve_safe_target_path, sha256_bytes,
};
use crate::revision_reader::{
    SqliteRevisionReader, SqliteRevisionRepository, read_revision_entry_tx, read_unit_snapshot_tx,
};

struct ProjectionRowMeta {
    projection_id: ProjectionId,
    volume_id: VolumeId,
    epub_sha256: [u8; 32],
    parser_version: String,
    mapping_version: [u8; 32],
    chapter_anchor: String,
    readonly_preamble_sha256: [u8; 32],
    generation_id: GenerationId,
}

struct ProjectedUnitContext {
    unit_id: TranslationUnitId,
    base_revision_id: RevisionId,
    base_text: String,
    snapshot: TranslationUnitSnapshot,
}

struct LoadedSyncContext {
    preview: SyncMarkdownPreviewOutcome,
    projection: ProjectionRowMeta,
    projected_units: Vec<ProjectedUnitContext>,
    readonly_preamble: Option<String>,
    base_is_unproven: bool,
}

impl MarkdownSyncRepository for SqliteRevisionRepository {
    fn preview_markdown_sync(
        &self,
        request: SyncMarkdownPreviewRequest,
    ) -> Result<SyncMarkdownPreviewOutcome, SyncMarkdownError> {
        let loaded = load_sync_context(self.root(), &request.volume_id, &request.relative_path)?;
        Ok(loaded.preview)
    }

    fn confirm_markdown_sync(
        &self,
        request: SyncMarkdownConfirmRequest,
    ) -> Result<SyncMarkdownConfirmOutcome, SyncMarkdownError> {
        confirm_markdown_sync_inner(self.root(), self.writer(), request)
    }
}

fn load_sync_context(
    root: &Path,
    volume_id: &VolumeId,
    relative_path: &str,
) -> Result<LoadedSyncContext, SyncMarkdownError> {
    let target_path =
        resolve_safe_target_path(root, relative_path).map_err(SyncMarkdownError::PathOutOfScope)?;
    let (disk_bytes, disk_sha256) = read_safe_regular_file(&target_path)?;
    let markdown = String::from_utf8(disk_bytes)
        .map_err(|err| SyncMarkdownError::Io(format!("markdown file is not valid UTF-8: {err}")))?;

    let initial_inspection = inspect_draft_markdown_for_sync(&markdown, false)?;
    if &initial_inspection.header.volume_id != volume_id {
        return Err(SyncMarkdownError::VolumeScopeMismatch {
            expected: volume_id.clone(),
            found: initial_inspection.header.volume_id,
        });
    }

    let mut reader = SqliteRevisionReader::open(root).map_err(SyncMarkdownError::Read)?;
    let snap = reader.begin_snapshot().map_err(SyncMarkdownError::Read)?;
    let tx = snap.transaction();
    let series_id = snap.series_id();

    let generation_id = snap.generation_id().clone();
    let volume =
        crate::import::read_volume(tx, series_id, &generation_id, volume_id).map_err(|err| {
            match err {
                nt_application::volume_import::ImportWriteError::InvalidVolume => {
                    SyncMarkdownError::ProjectionNotFound
                }
                _ => SyncMarkdownError::Read(RevisionReadError::StorageFailure),
            }
        })?;
    let nt_domain::volume_import::VolumeState::Imported(imported) = volume.state else {
        return Err(SyncMarkdownError::ProjectionNotFound);
    };
    if initial_inspection.header.epub_sha256 != imported.epub_sha256 {
        return Err(SyncMarkdownError::SnapshotMismatch);
    }
    if initial_inspection.header.mapping_version != imported.mapping_version {
        return Err(SyncMarkdownError::MappingMismatch);
    }

    let proj = read_projection_meta(tx, series_id, &initial_inspection.header.projection_id)?
        .ok_or(SyncMarkdownError::ProjectionNotFound)?;
    if &proj.volume_id != volume_id {
        return Err(SyncMarkdownError::VolumeScopeMismatch {
            expected: volume_id.clone(),
            found: proj.volume_id,
        });
    }
    if proj.epub_sha256 != initial_inspection.header.epub_sha256 {
        return Err(SyncMarkdownError::SnapshotMismatch);
    }
    if proj.mapping_version != initial_inspection.header.mapping_version {
        return Err(SyncMarkdownError::MappingMismatch);
    }
    if proj.chapter_anchor != initial_inspection.header.chapter_anchor {
        return Err(SyncMarkdownError::ChapterAnchorMismatch);
    }
    let scope = SourceScopeAnchor {
        series_id: series_id.clone(),
        volume_id: proj.volume_id.clone(),
        epub_sha256: proj.epub_sha256,
        parser_version: proj.parser_version.clone(),
        mapping_version: proj.mapping_version,
    };
    let expected_proj_id = ProjectionId::derive(&scope, &proj.chapter_anchor)
        .map_err(|err| SyncMarkdownError::DraftTemplate(DraftTemplateError::Validation(err)))?;
    if expected_proj_id != initial_inspection.header.projection_id {
        return Err(SyncMarkdownError::DraftTemplate(
            DraftTemplateError::ProjectionScopeMismatch,
        ));
    }

    let empty_sha = sha256_bytes(b"");
    let expected_preamble_empty = proj.readonly_preamble_sha256 == empty_sha;
    let inspection = inspect_draft_markdown_for_sync(&markdown, expected_preamble_empty)?;
    if !expected_preamble_empty
        && inspection.readonly_preamble_sha256 != proj.readonly_preamble_sha256
    {
        return Err(SyncMarkdownError::ReadonlyPreambleModified);
    }

    let (base_gen_id, base_is_unproven) =
        resolve_base_generation_for_disk(tx, series_id, &proj, disk_sha256)?;
    let projected_units = load_projected_units(tx, snap.store(), series_id, &proj, &base_gen_id)?;
    snap.finish().map_err(SyncMarkdownError::Read)?;

    build_sync_preview(
        relative_path,
        disk_sha256,
        generation_id,
        proj,
        projected_units,
        inspection,
        expected_preamble_empty,
        base_is_unproven,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_sync_preview(
    relative_path: &str,
    disk_sha256: [u8; 32],
    generation_id: GenerationId,
    projection: ProjectionRowMeta,
    projected_units: Vec<ProjectedUnitContext>,
    inspection: DraftSyncInspection,
    expected_preamble_empty: bool,
    base_is_unproven: bool,
) -> Result<LoadedSyncContext, SyncMarkdownError> {
    let projected_by_id: BTreeMap<TranslationUnitId, usize> = projected_units
        .iter()
        .enumerate()
        .map(|(idx, u)| (u.unit_id, idx))
        .collect();

    let mut clean_by_id: BTreeMap<TranslationUnitId, String> = BTreeMap::new();
    let mut foreign_segments: Vec<RelinkSegment> = Vec::new();
    for unit in inspection.clean_units {
        if projected_by_id.contains_key(&unit.unit_id) {
            clean_by_id.insert(unit.unit_id, unit.text);
        } else {
            foreign_segments.push(RelinkSegment {
                segment_key: format!("foreign:{}", unit.unit_id.to_hex()),
                start_line: 1,
                end_line: 1,
                hint_unit_id: Some(unit.unit_id),
                reason: RelinkSegmentReason::OrphanOutsideMarkers,
                text: unit.text,
                candidates: Vec::new(),
            });
        }
    }

    let mut dup_ids: BTreeSet<TranslationUnitId> = BTreeSet::new();
    for dup in &inspection.duplicate_units {
        dup_ids.insert(dup.unit_id);
    }

    let mut missing_indices: Vec<usize> = Vec::new();
    let mut unit_plans: Vec<SyncUnitPlan> = Vec::new();
    for (idx, ctx) in projected_units.iter().enumerate() {
        let Some(user_text) = clean_by_id.get(&ctx.unit_id) else {
            missing_indices.push(idx);
            continue;
        };
        let resolution = if base_is_unproven && user_text != &ctx.snapshot.current.body_utf8 {
            SyncUnitResolution::Conflict
        } else {
            match three_way_merge_unit(&ctx.base_text, user_text, &ctx.snapshot.current.body_utf8) {
                ThreeWayUnitMerge::Unchanged => SyncUnitResolution::Unchanged,
                ThreeWayUnitMerge::TakeUser(_) => SyncUnitResolution::UserChanged,
                ThreeWayUnitMerge::KeepCurrent(_) => SyncUnitResolution::CurrentChanged,
                ThreeWayUnitMerge::Converged(_) => SyncUnitResolution::Converged,
                ThreeWayUnitMerge::Conflict { .. } => SyncUnitResolution::Conflict,
            }
        };
        unit_plans.push(SyncUnitPlan {
            unit_id: ctx.unit_id,
            kind: ctx.snapshot.kind,
            base_revision_id: ctx.base_revision_id.clone(),
            current_revision_id: ctx.snapshot.current.revision_id.clone(),
            base_text: ctx.base_text.clone(),
            user_text: user_text.clone(),
            current_text: ctx.snapshot.current.body_utf8.clone(),
            resolution,
        });
    }

    if expected_preamble_empty
        && missing_indices.is_empty()
        && inspection
            .orphan_segments
            .iter()
            .any(|seg| seg.reason == OrphanReason::PreFirstMarkerWithEmptyPreamble)
    {
        return Err(SyncMarkdownError::ReadonlyPreambleModified);
    }

    let missing_set: BTreeSet<TranslationUnitId> = missing_indices
        .iter()
        .map(|&idx| projected_units[idx].unit_id)
        .collect();
    let base_candidates = build_relink_candidates(&projected_units, &missing_set);

    let mut relink_segments: Vec<RelinkSegment> = Vec::new();
    for dup in inspection.duplicate_units {
        let candidates = if base_candidates.is_empty() {
            build_relink_candidates(&projected_units, &BTreeSet::from([dup.unit_id]))
        } else {
            base_candidates.clone()
        };
        for (occ_idx, (line, text)) in dup.occurrences.into_iter().enumerate() {
            relink_segments.push(RelinkSegment {
                segment_key: format!("dup:{}:{occ_idx}", dup.unit_id.to_hex()),
                start_line: line,
                end_line: line,
                hint_unit_id: Some(dup.unit_id),
                reason: RelinkSegmentReason::DuplicateUnitMarker,
                text,
                candidates: candidates.clone(),
            });
        }
    }

    for orphan in inspection.orphan_segments {
        let reason = match orphan.reason {
            OrphanReason::ContentOutsideMarkers => RelinkSegmentReason::OrphanOutsideMarkers,
            OrphanReason::UnclosedMarker => RelinkSegmentReason::UnclosedMarker,
            OrphanReason::MismatchedClosingMarker => RelinkSegmentReason::MismatchedClosingMarker,
            OrphanReason::PreFirstMarkerWithEmptyPreamble => {
                RelinkSegmentReason::PreFirstMarkerWithEmptyPreamble
            }
        };
        relink_segments.push(RelinkSegment {
            segment_key: format!("orphan:{}", orphan.segment_index),
            start_line: orphan.start_line,
            end_line: orphan.end_line,
            hint_unit_id: orphan.hint_unit_id,
            reason,
            text: orphan.text,
            candidates: base_candidates.clone(),
        });
    }

    for mut foreign in foreign_segments {
        foreign.candidates = base_candidates.clone();
        relink_segments.push(foreign);
    }

    let preview = SyncMarkdownPreviewOutcome {
        projection_id: projection.projection_id,
        chapter_anchor: projection.chapter_anchor.clone(),
        relative_path: relative_path.to_owned(),
        disk_sha256,
        generation_id,
        unit_plans,
        relink_segments,
        marker_issues: inspection.marker_issues,
    };

    Ok(LoadedSyncContext {
        preview,
        projection,
        projected_units,
        readonly_preamble: inspection.readonly_preamble,
        base_is_unproven,
    })
}

fn build_relink_candidates(
    projected_units: &[ProjectedUnitContext],
    missing_set: &BTreeSet<TranslationUnitId>,
) -> Vec<RelinkCandidate> {
    let mut missing = Vec::new();
    let mut present = Vec::new();
    for ctx in projected_units {
        let is_missing = missing_set.contains(&ctx.unit_id);
        let candidate = RelinkCandidate {
            unit_id: ctx.unit_id,
            kind: ctx.snapshot.kind,
            current_revision_id: ctx.snapshot.current.revision_id.clone(),
            base_text: ctx.base_text.clone(),
            current_text: ctx.snapshot.current.body_utf8.clone(),
            is_missing_from_file: is_missing,
        };
        if is_missing {
            missing.push(candidate);
        } else {
            present.push(candidate);
        }
    }
    missing.extend(present);
    missing
}

fn confirm_markdown_sync_inner(
    root: &Path,
    writer: &SqliteGenerationWriter,
    request: SyncMarkdownConfirmRequest,
) -> Result<SyncMarkdownConfirmOutcome, SyncMarkdownError> {
    let target_path = resolve_safe_target_path(root, &request.relative_path)
        .map_err(SyncMarkdownError::PathOutOfScope)?;
    let (series_id, confirm_fp) = {
        let (_, meta) =
            crate::workspace::open_read_only_workspace(root).map_err(RevisionReadError::from)?;
        let fp = fingerprint_confirm_sync(&meta.series.id, &request);
        (meta.series.id, fp)
    };
    if let Some(replayed) =
        lookup_confirm_replay(root, &series_id, &request.operation_id, confirm_fp)?
    {
        return Ok(replayed);
    }

    let (_, current_disk_sha256) = read_safe_regular_file(&target_path)?;
    if current_disk_sha256 != request.expected_disk_sha256 {
        return Err(SyncMarkdownError::DiskFileChangedSincePreview);
    }

    let loaded = load_sync_context(root, &request.volume_id, &request.relative_path)?;
    if loaded.preview.disk_sha256 != request.expected_disk_sha256 {
        return Err(SyncMarkdownError::DiskFileChangedSincePreview);
    }
    if loaded.preview.projection_id != request.projection_id {
        return Err(SyncMarkdownError::ProjectionNotFound);
    }
    if loaded.preview.generation_id != request.expected_parent_generation {
        return Err(SyncMarkdownError::StaleGeneration);
    }
    if !loaded.preview.marker_issues.is_empty() {
        return Err(SyncMarkdownError::UnresolvedMarkerIssues);
    }

    let current_by_unit: BTreeMap<TranslationUnitId, &ProjectedUnitContext> = loaded
        .projected_units
        .iter()
        .map(|ctx| (ctx.unit_id, ctx))
        .collect();
    for (unit_id, expected_curr_rev) in &request.unit_expectations {
        let Some(ctx) = current_by_unit.get(unit_id) else {
            return Err(SyncMarkdownError::CompetingRevisionChanged);
        };
        if &ctx.snapshot.current.revision_id != expected_curr_rev {
            return Err(SyncMarkdownError::CompetingRevisionChanged);
        }
    }

    let decision_map: BTreeMap<TranslationUnitId, &SyncConflictChoice> = request
        .conflict_decisions
        .iter()
        .map(|d| (d.unit_id, &d.choice))
        .collect();
    let relink_map: BTreeMap<&str, &RelinkChoice> = request
        .relink_assignments
        .iter()
        .map(|a| (a.segment_key.as_str(), &a.choice))
        .collect();

    let mut resolved_texts: BTreeMap<TranslationUnitId, (String, &'static str)> = BTreeMap::new();
    for plan in &loaded.preview.unit_plans {
        match plan.resolution {
            SyncUnitResolution::UserChanged => {
                if loaded.base_is_unproven && plan.user_text != plan.current_text {
                    return Err(SyncMarkdownError::UnresolvedConflicts);
                }
                resolved_texts.insert(plan.unit_id, (plan.user_text.clone(), "markdown-sync"));
            }
            SyncUnitResolution::Conflict => {
                let choice = decision_map
                    .get(&plan.unit_id)
                    .ok_or(SyncMarkdownError::UnresolvedConflicts)?;
                match choice {
                    SyncConflictChoice::KeepCurrent => {}
                    SyncConflictChoice::UseUserDisk => {
                        resolved_texts
                            .insert(plan.unit_id, (plan.user_text.clone(), "markdown-sync-user"));
                    }
                    SyncConflictChoice::UseCustomText(text) => {
                        resolved_texts.insert(plan.unit_id, (text.clone(), "markdown-sync-merged"));
                    }
                }
            }
            SyncUnitResolution::Unchanged
            | SyncUnitResolution::CurrentChanged
            | SyncUnitResolution::Converged => {}
        }
    }

    let mut relinked_targets = BTreeSet::new();
    for segment in &loaded.preview.relink_segments {
        let Some(choice) = relink_map.get(segment.segment_key.as_str()) else {
            return Err(SyncMarkdownError::UnresolvedRelinks);
        };
        match choice {
            RelinkChoice::DiscardDuplicate => {
                if segment.reason != RelinkSegmentReason::DuplicateUnitMarker {
                    return Err(SyncMarkdownError::InvalidRelinkTarget(format!(
                        "only duplicate markers may be discarded ({})",
                        segment.segment_key
                    )));
                }
            }
            RelinkChoice::AssignUnit(target_unit_id) => {
                if !segment
                    .candidates
                    .iter()
                    .any(|cand| &cand.unit_id == target_unit_id)
                {
                    return Err(SyncMarkdownError::InvalidRelinkTarget(format!(
                        "unit {} is not a valid candidate for {}",
                        target_unit_id.to_hex(),
                        segment.segment_key
                    )));
                }
                if !relinked_targets.insert(*target_unit_id) {
                    return Err(SyncMarkdownError::InvalidRelinkTarget(format!(
                        "multiple segments assigned to the same unit {}",
                        target_unit_id.to_hex()
                    )));
                }
                resolved_texts.insert(*target_unit_id, (segment.text.clone(), "markdown-relink"));
            }
        }
    }

    let mut mutated_units: Vec<(&ProjectedUnitContext, String, &'static str)> = Vec::new();
    for ctx in &loaded.projected_units {
        if let Some((next_text, reason)) = resolved_texts.get(&ctx.unit_id)
            && next_text != &ctx.snapshot.current.body_utf8
        {
            mutated_units.push((ctx, next_text.clone(), *reason));
        }
    }

    if mutated_units.is_empty() {
        let mut disk_file_updated = false;
        if request.update_disk_projection && !loaded.preview.relink_segments.is_empty() {
            let rendered = render_updated_projection(&loaded, &resolved_texts, &BTreeMap::new())?;
            match replace_file_preserving_external(
                &target_path,
                request.expected_disk_sha256,
                rendered.markdown.as_bytes(),
            )
            .map_err(|err| SyncMarkdownError::Io(err.to_string()))?
            {
                CheckedReplaceOutcome::Replaced => disk_file_updated = true,
                CheckedReplaceOutcome::ExternalEditPreserved => {
                    return Err(SyncMarkdownError::DiskFileChangedSincePreview);
                }
            }
        }
        return Ok(SyncMarkdownConfirmOutcome {
            generation: GenerationCommitResult {
                generation_id: request.expected_parent_generation,
                replayed: false,
            },
            created_revisions: Vec::new(),
            new_projection_id: if disk_file_updated {
                Some(loaded.projection.projection_id)
            } else {
                None
            },
            disk_file_updated,
        });
    }

    let series_id = &loaded.projected_units[0].snapshot.scope.series_id;
    let store = FileObjectStore::new(root)
        .map_err(|err| SyncMarkdownError::Commit(RevisionCommitError::from(err)))?;

    let mut next_revision_by_unit: BTreeMap<TranslationUnitId, RevisionId> = BTreeMap::new();
    let mut created_revisions = Vec::with_capacity(mutated_units.len());
    let mut commit_items: Vec<(RevisionWriteRequest, String)> =
        Vec::with_capacity(mutated_units.len());

    for (ordinal, (ctx, _new_text, _)) in mutated_units.iter().enumerate() {
        let rev_id =
            derive_sync_revision_id(series_id, &request.operation_id, &ctx.unit_id, ordinal)?;
        next_revision_by_unit.insert(ctx.unit_id, rev_id.clone());
        created_revisions.push((ctx.unit_id, rev_id));
    }

    let mut outbox_plan = None;
    let mut outbox_id_opt = None;
    let mut outbox_bytes_opt: Option<Vec<u8>> = None;
    if request.update_disk_projection {
        let rendered = render_updated_projection(&loaded, &resolved_texts, &next_revision_by_unit)?;
        let job_id = derive_sync_outbox_id(series_id, &request.operation_id)?;
        outbox_id_opt = Some(job_id.clone());
        outbox_bytes_opt = Some(rendered.markdown.as_bytes().to_vec());
        outbox_plan = Some(
            rendered
                .into_outbox_plan(
                    job_id,
                    loaded.projection.chapter_anchor.clone(),
                    request.relative_path.clone(),
                    Some(request.expected_disk_sha256),
                )
                .map_err(|err| SyncMarkdownError::Commit(RevisionCommitError::Validation(err)))?,
        );
    }

    let last_idx = mutated_units.len() - 1;
    for (ordinal, (ctx, mut new_text, reason)) in mutated_units.into_iter().enumerate() {
        let mut cursor = new_text.as_bytes();
        let body_object = store
            .put(&mut cursor)
            .map_err(|err| SyncMarkdownError::Commit(RevisionCommitError::from(err)))?;
        let rev_id =
            next_revision_by_unit
                .get(&ctx.unit_id)
                .cloned()
                .ok_or(SyncMarkdownError::Commit(
                    RevisionCommitError::StorageFailure,
                ))?;
        let req = RevisionWriteRequest {
            operation_id: request.operation_id.clone(),
            expected_parent_generation: request.expected_parent_generation.clone(),
            result_generation: request.result_generation.clone(),
            unit_key: TranslationUnitKey {
                scope: ctx.snapshot.scope.clone(),
                kind: ctx.snapshot.kind,
                unit_ranges: ctx.snapshot.unit_ranges.clone(),
            },
            unit_id: ctx.unit_id,
            revision_id: rev_id,
            parent_revision_id: Some(ctx.snapshot.current.revision_id.clone()),
            body_object,
            author: request.author.clone(),
            reason: reason.to_owned(),
            attached_objects: Vec::new(),
            outbox: if ordinal == last_idx {
                outbox_plan.take()
            } else {
                None
            },
        };
        commit_items.push((req, std::mem::take(&mut new_text)));
    }

    let generation = writer
        .commit_revision_batch_with_fingerprint(commit_items, confirm_fp)
        .map_err(|err| match err {
            RevisionCommitError::Commit(GenerationCommitError::StaleGeneration) => {
                SyncMarkdownError::StaleGeneration
            }
            RevisionCommitError::ParentRevisionMismatch => {
                SyncMarkdownError::CompetingRevisionChanged
            }
            other => SyncMarkdownError::Commit(other),
        })?;

    let mut disk_file_updated = false;
    if let (Some(job_id), Some(bytes)) = (outbox_id_opt, outbox_bytes_opt) {
        match replace_file_preserving_external(&target_path, request.expected_disk_sha256, &bytes) {
            Ok(CheckedReplaceOutcome::Replaced) => {
                let _ = writer.record_outbox_result(job_id, OutboxJobStatus::Completed, None);
                disk_file_updated = true;
            }
            Ok(CheckedReplaceOutcome::ExternalEditPreserved) => {
                let _ = writer.record_outbox_result(
                    job_id,
                    OutboxJobStatus::DeferredConflict,
                    Some(
                        "tệp Markdown trên đĩa đã đổi trong lúc lưu; giữ nguyên bytes mới"
                            .to_owned(),
                    ),
                );
            }
            Err(err) => {
                let _ = writer.record_outbox_result(
                    job_id,
                    OutboxJobStatus::PendingIoRetry,
                    Some(format!("disk write deferred after revision commit: {err}")),
                );
            }
        }
    }

    Ok(SyncMarkdownConfirmOutcome {
        generation,
        created_revisions,
        new_projection_id: if disk_file_updated {
            Some(loaded.projection.projection_id)
        } else {
            None
        },
        disk_file_updated,
    })
}

fn read_safe_regular_file(path: &Path) -> Result<(Vec<u8>, [u8; 32]), SyncMarkdownError> {
    let meta = fs::symlink_metadata(path)
        .map_err(|err| SyncMarkdownError::Io(format!("cannot stat {}: {err}", path.display())))?;
    if meta.file_type().is_symlink() || meta.is_dir() {
        return Err(SyncMarkdownError::PathOutOfScope(
            "markdown path must be a regular non-symlink file".to_owned(),
        ));
    }
    let bytes = fs::read(path)
        .map_err(|err| SyncMarkdownError::Io(format!("cannot read {}: {err}", path.display())))?;
    let hash = sha256_bytes(&bytes);
    Ok((bytes, hash))
}

fn read_projection_meta(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    projection_id: &ProjectionId,
) -> Result<Option<ProjectionRowMeta>, SyncMarkdownError> {
    #[allow(clippy::type_complexity)]
    let row: Option<(String, Vec<u8>, String, Vec<u8>, String, Vec<u8>, String)> = tx
        .query_row(
            "SELECT volume_id, epub_sha256, parser_version, mapping_version, \
                    chapter_anchor, readonly_preamble_sha256, generation_id \
             FROM p03_projections WHERE series_id = ?1 AND projection_id = ?2",
            (series_id.as_str(), projection_id.to_hex()),
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .optional()
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
    let Some((
        vol_raw,
        epub_raw,
        parser_version,
        mapping_raw,
        chapter_anchor,
        preamble_raw,
        gen_raw,
    )) = row
    else {
        return Ok(None);
    };
    let volume_id = VolumeId::parse(vol_raw)
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
    let epub_sha256: [u8; 32] = epub_raw
        .try_into()
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
    let mapping_version: [u8; 32] = mapping_raw
        .try_into()
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
    let readonly_preamble_sha256: [u8; 32] = preamble_raw
        .try_into()
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
    let generation_id = GenerationId::parse(gen_raw)
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
    Ok(Some(ProjectionRowMeta {
        projection_id: *projection_id,
        volume_id,
        epub_sha256,
        parser_version,
        mapping_version,
        chapter_anchor,
        readonly_preamble_sha256,
        generation_id,
    }))
}

fn render_updated_projection(
    loaded: &LoadedSyncContext,
    resolved_texts: &BTreeMap<TranslationUnitId, (String, &'static str)>,
    next_revision_by_unit: &BTreeMap<TranslationUnitId, RevisionId>,
) -> Result<nt_domain::draft_template::RenderedDraft, SyncMarkdownError> {
    let spec_units: Vec<DraftProjectedUnit> = loaded
        .projected_units
        .iter()
        .map(|ctx| {
            let (revision_id, text) = if let Some((updated, _)) = resolved_texts.get(&ctx.unit_id) {
                let rev = next_revision_by_unit
                    .get(&ctx.unit_id)
                    .cloned()
                    .unwrap_or_else(|| ctx.snapshot.current.revision_id.clone());
                (rev, updated.clone())
            } else {
                (
                    ctx.snapshot.current.revision_id.clone(),
                    ctx.snapshot.current.body_utf8.clone(),
                )
            };
            DraftProjectedUnit {
                unit_id: ctx.unit_id,
                kind: ctx.snapshot.kind,
                revision_id,
                text,
            }
        })
        .collect();
    let spec = DraftProjectionSpec {
        scope: loaded.projected_units[0].snapshot.scope.clone(),
        chapter_anchor: loaded.projection.chapter_anchor.clone(),
        readonly_preamble: loaded.readonly_preamble.clone(),
        units: spec_units,
    };
    render_draft_markdown(&spec).map_err(SyncMarkdownError::from)
}

fn resolve_base_generation_for_disk(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    proj: &ProjectionRowMeta,
    disk_sha256: [u8; 32],
) -> Result<(GenerationId, bool), SyncMarkdownError> {
    let mut stmt = tx
        .prepare(
            "SELECT generation_id, status, target_content_sha256 \
             FROM p03_markdown_outbox \
             WHERE series_id = ?1 AND projection_id = ?2 \
             ORDER BY rowid DESC",
        )
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
    let rows = stmt
        .query_map((series_id.as_str(), proj.projection_id.to_hex()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;

    let mut latest_completed: Option<GenerationId> = None;
    let mut any_outbox_rows = false;
    for row in rows {
        any_outbox_rows = true;
        let (gen_raw, status_raw, content_sha) =
            row.map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
        let gen_id = GenerationId::parse(gen_raw)
            .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
        if content_sha.as_slice() == disk_sha256 && status_raw == "completed" {
            return Ok((gen_id, false));
        }
        if status_raw == "completed" && latest_completed.is_none() {
            latest_completed = Some(gen_id);
        }
    }

    if let Some(gen_id) = latest_completed {
        return Ok((gen_id, false));
    }

    // No completed outbox job has confirmed writing this projection to disk.
    // Check if only one projection generation exists without conflicting pending writes.
    let distinct_gens: i64 = tx
        .query_row(
            "SELECT COUNT(DISTINCT generation_id) FROM p03_projection_units \
             WHERE series_id = ?1 AND projection_id = ?2",
            (series_id.as_str(), proj.projection_id.to_hex()),
            |row| row.get(0),
        )
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
    let unproven = any_outbox_rows || distinct_gens > 1;
    Ok((proj.generation_id.clone(), unproven))
}

fn load_projected_units(
    tx: &Transaction<'_>,
    store: &FileObjectStore,
    series_id: &SeriesId,
    proj: &ProjectionRowMeta,
    base_generation_id: &GenerationId,
) -> Result<Vec<ProjectedUnitContext>, SyncMarkdownError> {
    let mut stmt = tx
        .prepare(
            "SELECT unit_id, base_revision_id \
             FROM p03_projection_units \
             WHERE series_id = ?1 AND projection_id = ?2 AND generation_id = ?3 \
             ORDER BY ordinal ASC",
        )
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
    let rows = stmt
        .query_map(
            (
                series_id.as_str(),
                proj.projection_id.to_hex(),
                base_generation_id.as_str(),
            ),
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
    let mut units = Vec::new();
    for row in rows {
        let (unit_raw, base_rev_raw) =
            row.map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
        let unit_id = TranslationUnitId::parse(&unit_raw)
            .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
        let base_revision_id = RevisionId::parse(base_rev_raw)
            .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
        let base_entry =
            read_revision_entry_tx(tx, store, series_id, &proj.volume_id, &base_revision_id)?;
        let snapshot = read_unit_snapshot_tx(tx, store, series_id, &proj.volume_id, &unit_id)?
            .ok_or(SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
        units.push(ProjectedUnitContext {
            unit_id,
            base_revision_id,
            base_text: base_entry.body_utf8,
            snapshot,
        });
    }
    Ok(units)
}

fn derive_sync_revision_id(
    series_id: &SeriesId,
    operation_id: &OperationId,
    unit_id: &TranslationUnitId,
    ordinal: usize,
) -> Result<RevisionId, SyncMarkdownError> {
    let mut hasher = Sha256::new();
    hasher.update(b"nt-sync-revision-id-v1:");
    hasher.update(series_id.as_str().as_bytes());
    hasher.update(b":");
    hasher.update(operation_id.as_str().as_bytes());
    hasher.update(b":");
    hasher.update(unit_id.to_hex().as_bytes());
    hasher.update(b":");
    hasher.update((ordinal as u64).to_be_bytes());
    let digest = hasher.finalize();
    let hex = encode_hex_lower(&digest[..16]);
    RevisionId::parse(hex)
        .map_err(|_| SyncMarkdownError::Commit(RevisionCommitError::StorageFailure))
}

fn derive_sync_outbox_id(
    series_id: &SeriesId,
    operation_id: &OperationId,
) -> Result<OutboxJobId, SyncMarkdownError> {
    let mut hasher = Sha256::new();
    hasher.update(b"nt-sync-outbox-id-v1:");
    hasher.update(series_id.as_str().as_bytes());
    hasher.update(b":");
    hasher.update(operation_id.as_str().as_bytes());
    let digest = hasher.finalize();
    let hex = encode_hex_lower(&digest[..16]);
    OutboxJobId::parse(hex)
        .map_err(|_| SyncMarkdownError::Commit(RevisionCommitError::StorageFailure))
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn fingerprint_confirm_sync(
    series_id: &SeriesId,
    request: &SyncMarkdownConfirmRequest,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    let hash_len_bytes = |h: &mut Sha256, bytes: &[u8]| {
        h.update((bytes.len() as u64).to_be_bytes());
        h.update(bytes);
    };
    hash_len_bytes(&mut hasher, b"nt-p03-confirm-sync-v1");
    hash_len_bytes(&mut hasher, series_id.as_str().as_bytes());
    hash_len_bytes(&mut hasher, request.operation_id.as_str().as_bytes());
    hash_len_bytes(
        &mut hasher,
        request.expected_parent_generation.as_str().as_bytes(),
    );
    hash_len_bytes(&mut hasher, request.result_generation.as_str().as_bytes());
    hash_len_bytes(&mut hasher, request.volume_id.as_str().as_bytes());
    hash_len_bytes(&mut hasher, request.projection_id.to_hex().as_bytes());
    hash_len_bytes(&mut hasher, request.relative_path.as_bytes());
    hash_len_bytes(&mut hasher, &request.expected_disk_sha256);
    hasher.update((request.unit_expectations.len() as u64).to_be_bytes());
    for (uid, rev_id) in &request.unit_expectations {
        hash_len_bytes(&mut hasher, uid.to_hex().as_bytes());
        hash_len_bytes(&mut hasher, rev_id.as_str().as_bytes());
    }
    hasher.update((request.conflict_decisions.len() as u64).to_be_bytes());
    for d in &request.conflict_decisions {
        hash_len_bytes(&mut hasher, d.unit_id.to_hex().as_bytes());
        match &d.choice {
            SyncConflictChoice::KeepCurrent => hasher.update([0]),
            SyncConflictChoice::UseUserDisk => hasher.update([1]),
            SyncConflictChoice::UseCustomText(text) => {
                hasher.update([2]);
                hash_len_bytes(&mut hasher, text.as_bytes());
            }
        }
    }
    hasher.update((request.relink_assignments.len() as u64).to_be_bytes());
    for a in &request.relink_assignments {
        hash_len_bytes(&mut hasher, a.segment_key.as_bytes());
        match &a.choice {
            RelinkChoice::AssignUnit(uid) => {
                hasher.update([0]);
                hash_len_bytes(&mut hasher, uid.to_hex().as_bytes());
            }
            RelinkChoice::DiscardDuplicate => hasher.update([1]),
        }
    }
    hash_len_bytes(&mut hasher, request.author.kind.as_str().as_bytes());
    hash_len_bytes(&mut hasher, request.author.label.as_bytes());
    hasher.update([u8::from(request.update_disk_projection)]);
    hasher.finalize().into()
}

fn lookup_confirm_replay(
    root: &Path,
    series_id: &SeriesId,
    operation_id: &OperationId,
    expected_fp: [u8; 32],
) -> Result<Option<SyncMarkdownConfirmOutcome>, SyncMarkdownError> {
    let (conn, _) =
        crate::workspace::open_read_only_workspace(root).map_err(RevisionReadError::from)?;
    let op_row = conn
        .query_row(
            "SELECT request_fingerprint, result_generation_id \
             FROM generation_operations WHERE series_id = ?1 AND operation_id = ?2",
            (series_id.as_str(), operation_id.as_str()),
            |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
    let Some((recorded_fp, gen_raw)) = op_row else {
        return Ok(None);
    };
    if recorded_fp.as_slice() != expected_fp {
        return Err(SyncMarkdownError::Commit(RevisionCommitError::Commit(
            GenerationCommitError::OperationConflict,
        )));
    }
    let generation_id = GenerationId::parse(gen_raw)
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;

    let mut stmt = conn
        .prepare(
            "SELECT unit_id, revision_id FROM p03_revisions \
             WHERE series_id = ?1 AND generation_id = ?2 ORDER BY rowid ASC",
        )
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
    let rev_rows = stmt
        .query_map((series_id.as_str(), generation_id.as_str()), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
    let mut created_revisions = Vec::new();
    for row in rev_rows {
        let (uid_raw, rev_raw) =
            row.map_err(|_| SyncMarkdownError::Read(RevisionReadError::StorageFailure))?;
        let uid = TranslationUnitId::parse(&uid_raw)
            .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
        let rev_id = RevisionId::parse(rev_raw)
            .map_err(|_| SyncMarkdownError::Read(RevisionReadError::CorruptWorkspace))?;
        created_revisions.push((uid, rev_id));
    }
    drop(stmt);

    let outbox = crate::revision_writer::read_outbox_by_operation(&conn, series_id, operation_id)?;
    let (new_projection_id, disk_file_updated) = match outbox {
        Some(job) if job.status == OutboxJobStatus::Completed => (Some(job.projection_id), true),
        _ => (None, false),
    };

    Ok(Some(SyncMarkdownConfirmOutcome {
        generation: GenerationCommitResult {
            generation_id,
            replayed: true,
        },
        created_revisions,
        new_projection_id,
        disk_file_updated,
    }))
}
