//! Out-of-transaction Markdown outbox execution with anti-regression and external-edit preservation.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nt_application::object_store::ImmutableObjectStore;
use nt_application::revision::{
    MARKDOWN_OUTBOX_DEFERRED_NOTICE, OutboxFlushOutcome, OutboxJobSnapshot, OutboxJobStatus,
    RevisionCommitError,
};
use nt_domain::revision::OutboxJobId;
use nt_domain::workspace::SeriesId;
use rusqlite::{Connection, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::FileObjectStore;
use crate::SqliteGenerationWriter;
use crate::revision_reader::read_outbox_job_row;
use crate::workspace::open_read_only_workspace;

static NEXT_TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn flush_pending_outbox(
    root: &Path,
    writer: &SqliteGenerationWriter,
) -> Result<Vec<OutboxFlushOutcome>, RevisionCommitError> {
    let mut noop_before = |_: &OutboxJobSnapshot| Ok(());
    let mut noop_after = |_: &OutboxJobSnapshot| Ok(());
    flush_pending_outbox_with_hooks(root, writer, &mut noop_before, &mut noop_after)
}

pub(crate) fn flush_pending_outbox_with_hooks(
    root: &Path,
    writer: &SqliteGenerationWriter,
    before_write: &mut dyn FnMut(&OutboxJobSnapshot) -> std::io::Result<()>,
    after_file_write: &mut dyn FnMut(&OutboxJobSnapshot) -> Result<(), RevisionCommitError>,
) -> Result<Vec<OutboxFlushOutcome>, RevisionCommitError> {
    let store = FileObjectStore::new(root)?;
    let pending_ids = {
        let (connection, metadata) = open_read_only_workspace(root)?;
        list_pending_job_ids(&connection, &metadata.series.id)?
    };

    let mut outcomes = Vec::with_capacity(pending_ids.len());
    for job_id in pending_ids {
        let (snapshot, stale, rendered_hash) = {
            let (mut connection, metadata) = open_read_only_workspace(root)?;
            let tx = connection
                .transaction_with_behavior(TransactionBehavior::Deferred)
                .map_err(|_| RevisionCommitError::StorageFailure)?;
            let Some(job) = read_outbox_job_row(&tx, &metadata.series.id, &job_id)
                .map_err(|_| RevisionCommitError::StorageFailure)?
            else {
                continue;
            };
            if !matches!(
                job.status,
                OutboxJobStatus::Pending | OutboxJobStatus::PendingIoRetry
            ) {
                continue;
            }
            let stale = is_job_superseded(&tx, &metadata.series.id, &job)?;
            let rendered_hash = read_rendered_object_hash(&tx, &metadata.series.id, &job_id)?;
            (job, stale, rendered_hash)
        };

        if stale {
            let updated = writer.record_outbox_result(
                snapshot.job_id.clone(),
                OutboxJobStatus::Superseded,
                Some("superseded by newer revision or outbox projection".to_owned()),
            )?;
            outcomes.push(OutboxFlushOutcome {
                job_id: updated.job_id,
                projection_id: updated.projection_id,
                status: updated.status,
                detail: updated.last_error,
            });
            continue;
        }

        let outcome = execute_single_job(
            root,
            &store,
            writer,
            &snapshot,
            rendered_hash,
            before_write,
            after_file_write,
        )?;
        outcomes.push(outcome);
    }
    Ok(outcomes)
}

fn execute_single_job(
    root: &Path,
    store: &FileObjectStore,
    writer: &SqliteGenerationWriter,
    job: &OutboxJobSnapshot,
    rendered_hash: nt_domain::object::ObjectHash,
    before_write: &mut dyn FnMut(&OutboxJobSnapshot) -> std::io::Result<()>,
    after_file_write: &mut dyn FnMut(&OutboxJobSnapshot) -> Result<(), RevisionCommitError>,
) -> Result<OutboxFlushOutcome, RevisionCommitError> {
    let mut reader = store.open_verified(rendered_hash)?;
    let mut rendered_bytes = Vec::new();
    reader
        .read_to_end(&mut rendered_bytes)
        .map_err(|_| RevisionCommitError::StorageFailure)?;
    if sha256_bytes(&rendered_bytes) != job.target_content_sha256 {
        return Err(RevisionCommitError::BodyObjectMismatch);
    }

    let target_path = match resolve_safe_target_path(root, &job.target_relative_path) {
        Ok(path) => path,
        Err(detail) => {
            let notice = format!("{MARKDOWN_OUTBOX_DEFERRED_NOTICE}: {detail}");
            let updated = writer.record_outbox_result(
                job.job_id.clone(),
                OutboxJobStatus::PendingIoRetry,
                Some(notice.clone()),
            )?;
            return Ok(OutboxFlushOutcome {
                job_id: updated.job_id,
                projection_id: updated.projection_id,
                status: updated.status,
                detail: Some(notice),
            });
        }
    };

    if let Some(existing_sha) = match read_existing_file_sha256(&target_path) {
        Ok(hash) => hash,
        Err(err) => {
            let notice = format!("{MARKDOWN_OUTBOX_DEFERRED_NOTICE}: {err}");
            let updated = writer.record_outbox_result(
                job.job_id.clone(),
                OutboxJobStatus::PendingIoRetry,
                Some(notice.clone()),
            )?;
            return Ok(OutboxFlushOutcome {
                job_id: updated.job_id,
                projection_id: updated.projection_id,
                status: updated.status,
                detail: Some(notice),
            });
        }
    } {
        if existing_sha == job.target_content_sha256 {
            let updated = writer.record_outbox_result(
                job.job_id.clone(),
                OutboxJobStatus::Completed,
                None,
            )?;
            return Ok(OutboxFlushOutcome {
                job_id: updated.job_id,
                projection_id: updated.projection_id,
                status: updated.status,
                detail: None,
            });
        }
        if job.expected_previous_file_sha256 != Some(existing_sha) {
            let notice =
                "tệp Markdown trên đĩa đã đổi ngoài ứng dụng; giữ nguyên bytes hiện tại".to_owned();
            let updated = writer.record_outbox_result(
                job.job_id.clone(),
                OutboxJobStatus::DeferredConflict,
                Some(notice.clone()),
            )?;
            return Ok(OutboxFlushOutcome {
                job_id: updated.job_id,
                projection_id: updated.projection_id,
                status: updated.status,
                detail: Some(notice),
            });
        }
        if let Err(err) = before_write(job) {
            let notice = format!("{MARKDOWN_OUTBOX_DEFERRED_NOTICE}: {err}");
            let updated = writer.record_outbox_result(
                job.job_id.clone(),
                OutboxJobStatus::PendingIoRetry,
                Some(notice.clone()),
            )?;
            return Ok(OutboxFlushOutcome {
                job_id: updated.job_id,
                projection_id: updated.projection_id,
                status: updated.status,
                detail: Some(notice),
            });
        }
        match replace_file_preserving_external(&target_path, existing_sha, &rendered_bytes) {
            Ok(CheckedReplaceOutcome::Replaced) => {}
            Ok(CheckedReplaceOutcome::ExternalEditPreserved) => {
                let notice =
                    "tệp Markdown trên đĩa đã đổi ngoài ứng dụng; giữ nguyên bytes hiện tại"
                        .to_owned();
                let updated = writer.record_outbox_result(
                    job.job_id.clone(),
                    OutboxJobStatus::DeferredConflict,
                    Some(notice.clone()),
                )?;
                return Ok(OutboxFlushOutcome {
                    job_id: updated.job_id,
                    projection_id: updated.projection_id,
                    status: updated.status,
                    detail: Some(notice),
                });
            }
            Err(err) => {
                let notice = format!("{MARKDOWN_OUTBOX_DEFERRED_NOTICE}: {err}");
                let updated = writer.record_outbox_result(
                    job.job_id.clone(),
                    OutboxJobStatus::PendingIoRetry,
                    Some(notice.clone()),
                )?;
                return Ok(OutboxFlushOutcome {
                    job_id: updated.job_id,
                    projection_id: updated.projection_id,
                    status: updated.status,
                    detail: Some(notice),
                });
            }
        }
    } else if let Err(err) =
        before_write(job).and_then(|()| write_file_atomic(&target_path, &rendered_bytes))
    {
        let notice = format!("{MARKDOWN_OUTBOX_DEFERRED_NOTICE}: {err}");
        let updated = writer.record_outbox_result(
            job.job_id.clone(),
            OutboxJobStatus::PendingIoRetry,
            Some(notice.clone()),
        )?;
        return Ok(OutboxFlushOutcome {
            job_id: updated.job_id,
            projection_id: updated.projection_id,
            status: updated.status,
            detail: Some(notice),
        });
    }

    after_file_write(job)?;

    let updated =
        writer.record_outbox_result(job.job_id.clone(), OutboxJobStatus::Completed, None)?;
    Ok(OutboxFlushOutcome {
        job_id: updated.job_id,
        projection_id: updated.projection_id,
        status: updated.status,
        detail: None,
    })
}

fn list_pending_job_ids(
    connection: &Connection,
    series_id: &SeriesId,
) -> Result<Vec<OutboxJobId>, RevisionCommitError> {
    let mut stmt = connection
        .prepare(
            "SELECT job_id FROM p03_markdown_outbox \
             WHERE series_id = ?1 AND status IN ('pending', 'pending_io_retry') \
             ORDER BY rowid ASC",
        )
        .map_err(|_| RevisionCommitError::StorageFailure)?;
    let rows = stmt
        .query_map([series_id.as_str()], |row| row.get::<_, String>(0))
        .map_err(|_| RevisionCommitError::StorageFailure)?;
    let mut ids = Vec::new();
    for row in rows {
        let raw = row.map_err(|_| RevisionCommitError::StorageFailure)?;
        let id = OutboxJobId::parse(raw).map_err(|_| {
            RevisionCommitError::Commit(
                nt_domain::workspace::GenerationCommitError::CorruptWorkspace,
            )
        })?;
        ids.push(id);
    }
    Ok(ids)
}

fn read_rendered_object_hash(
    connection: &Connection,
    series_id: &SeriesId,
    job_id: &OutboxJobId,
) -> Result<nt_domain::object::ObjectHash, RevisionCommitError> {
    let raw: String = connection
        .query_row(
            "SELECT rendered_object_hash FROM p03_markdown_outbox WHERE series_id = ?1 AND job_id = ?2",
            (series_id.as_str(), job_id.as_str()),
            |row| row.get(0),
        )
        .map_err(|_| RevisionCommitError::StorageFailure)?;
    nt_domain::object::ObjectHash::parse(&raw).map_err(|_| {
        RevisionCommitError::Commit(nt_domain::workspace::GenerationCommitError::CorruptWorkspace)
    })
}

fn is_job_superseded(
    connection: &Connection,
    series_id: &SeriesId,
    job: &OutboxJobSnapshot,
) -> Result<bool, RevisionCommitError> {
    let job_rowid: i64 = connection
        .query_row(
            "SELECT rowid FROM p03_markdown_outbox WHERE series_id = ?1 AND job_id = ?2",
            (series_id.as_str(), job.job_id.as_str()),
            |row| row.get(0),
        )
        .map_err(|_| RevisionCommitError::StorageFailure)?;

    let expected_proj_hex = job.projection_id.to_hex();
    let mut newer_stmt = connection
        .prepare(
            "SELECT projection_id, target_relative_path FROM p03_markdown_outbox \
             WHERE series_id = ?1 AND rowid > ?2",
        )
        .map_err(|_| RevisionCommitError::StorageFailure)?;
    let mut newer_rows = newer_stmt
        .query((series_id.as_str(), job_rowid))
        .map_err(|_| RevisionCommitError::StorageFailure)?;
    let mut has_newer_job = false;
    while let Some(row) = newer_rows
        .next()
        .map_err(|_| RevisionCommitError::StorageFailure)?
    {
        let proj_hex: String = row
            .get(0)
            .map_err(|_| RevisionCommitError::StorageFailure)?;
        let rel_path: String = row
            .get(1)
            .map_err(|_| RevisionCommitError::StorageFailure)?;
        if proj_hex == expected_proj_hex
            || same_workspace_target_path(&rel_path, &job.target_relative_path)
        {
            has_newer_job = true;
            break;
        }
    }
    drop(newer_rows);
    drop(newer_stmt);
    if has_newer_job {
        return Ok(true);
    }

    let unit_stale: bool = connection
        .query_row(
            "SELECT EXISTS ( \
                 SELECT 1 FROM p03_projection_units pu \
                 JOIN p03_unit_states us \
                   ON us.series_id = pu.series_id \
                  AND us.volume_id = pu.volume_id \
                  AND us.unit_id = pu.unit_id \
                 WHERE pu.series_id = ?1 AND pu.projection_id = ?2 AND pu.generation_id = ?3 \
                   AND us.current_revision_id <> pu.base_revision_id \
             )",
            (
                series_id.as_str(),
                job.projection_id.to_hex(),
                job.generation_id.as_str(),
            ),
            |row| row.get(0),
        )
        .map_err(|_| RevisionCommitError::StorageFailure)?;
    Ok(unit_stale)
}

fn same_workspace_target_path(left: &str, right: &str) -> bool {
    #[cfg(windows)]
    {
        left.to_lowercase() == right.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

pub(crate) fn resolve_safe_target_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    nt_domain::revision::validate_relative_workspace_path(relative)
        .map_err(|_| "unsafe target relative path".to_owned())?;
    let mut current = root.to_path_buf();
    for segment in relative.split('/') {
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err("target path traverses a symlink".to_owned());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.to_string()),
        }
    }
    Ok(current)
}

fn read_existing_file_sha256(path: &Path) -> std::io::Result<Option<[u8; 32]>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || meta.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "target path is a directory or symlink",
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    }
    let bytes = fs::read(path)?;
    Ok(Some(sha256_bytes(&bytes)))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CheckedReplaceOutcome {
    Replaced,
    ExternalEditPreserved,
}

/// Replaces `target` with `bytes` while preserving any external edit written concurrently after
/// `expected_prev_sha256`. Uses Win32 `ReplaceFileW` backup on Windows or hardlink backup elsewhere.
pub(crate) fn replace_file_preserving_external(
    target: &Path,
    expected_prev_sha256: [u8; 32],
    bytes: &[u8],
) -> std::io::Result<CheckedReplaceOutcome> {
    let parent = target.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "target lacks parent")
    })?;
    let file_name = target.file_name().and_then(|s| s.to_str()).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid file name")
    })?;
    let nonce_temp = NEXT_TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let nonce_bak = NEXT_TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(
        ".{file_name}.tmp-{}-{nonce_temp}",
        std::process::id()
    ));
    let backup_path = parent.join(format!(
        ".{file_name}.bak-{}-{nonce_bak}",
        std::process::id()
    ));

    let mut temp = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)?;
    if let Err(err) = temp.write_all(bytes).and_then(|()| temp.sync_all()) {
        drop(temp);
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    drop(temp);

    #[cfg(windows)]
    {
        if let Err(err) = win32_replace_file(target, &temp_path, Some(&backup_path)) {
            let _ = fs::remove_file(&temp_path);
            let _ = fs::remove_file(&backup_path);
            return Err(err);
        }
    }
    #[cfg(not(windows))]
    {
        if let Err(err) =
            fs::hard_link(target, &backup_path).and_then(|()| fs::rename(&temp_path, target))
        {
            let _ = fs::remove_file(&temp_path);
            let _ = fs::remove_file(&backup_path);
            return Err(err);
        }
    }

    let actual_replaced_sha = match fs::read(&backup_path) {
        Ok(old_bytes) => sha256_bytes(&old_bytes),
        Err(err) => {
            let _ = fs::remove_file(&backup_path);
            return Err(err);
        }
    };
    if actual_replaced_sha == expected_prev_sha256 {
        let _ = fs::remove_file(&backup_path);
        return Ok(CheckedReplaceOutcome::Replaced);
    }

    // External modification occurred between preview/check and atomic replacement: restore it cleanly.
    #[cfg(windows)]
    let restore_res = win32_replace_file(target, &backup_path, None);
    #[cfg(not(windows))]
    let restore_res = fs::rename(&backup_path, target);
    restore_res?;
    Ok(CheckedReplaceOutcome::ExternalEditPreserved)
}

#[cfg(windows)]
fn win32_replace_file(
    replaced: &Path,
    replacement: &Path,
    backup: Option<&Path>,
) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};

    let to_wide = |path: &Path| -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let replaced_w = to_wide(replaced);
    let replacement_w = to_wide(replacement);
    let backup_w = backup.map(to_wide);
    let backup_ptr = backup_w.as_ref().map_or(std::ptr::null(), Vec::as_ptr);

    // SAFETY: NUL-terminated UTF-16 buffers outlive the synchronous Win32 ReplaceFileW call.
    let ok = unsafe {
        ReplaceFileW(
            replaced_w.as_ptr(),
            replacement_w.as_ptr(),
            backup_ptr,
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(crate) fn write_file_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = target.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "target lacks parent")
    })?;
    fs::create_dir_all(parent)?;

    let file_name = target.file_name().and_then(|s| s.to_str()).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid file name")
    })?;
    let nonce = NEXT_TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(".{file_name}.tmp-{}-{nonce}", std::process::id()));

    let write_res = (|| {
        let mut temp = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        temp.write_all(bytes)?;
        temp.sync_all()?;
        drop(temp);
        fs::rename(&temp_path, target)?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_res
}

pub(crate) fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_replace_preserves_external_edit_and_replaces_matching_file() {
        let dir =
            std::env::temp_dir().join(format!("nt-storage-outbox-replace-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("ch-01.md");

        fs::write(&target, b"original-v1").unwrap();
        let expected_sha = sha256_bytes(b"original-v1");

        // External write races before checked replace: backup hash mismatch restores external edit!
        fs::write(&target, b"external-race-bytes").unwrap();
        let race_outcome =
            replace_file_preserving_external(&target, expected_sha, b"new-outbox-v2").unwrap();
        assert_eq!(race_outcome, CheckedReplaceOutcome::ExternalEditPreserved);
        assert_eq!(fs::read(&target).unwrap(), b"external-race-bytes");

        // When hash matches current disk bytes, replacement succeeds atomically with zero stray files.
        let matching_sha = sha256_bytes(b"external-race-bytes");
        let ok_outcome =
            replace_file_preserving_external(&target, matching_sha, b"new-outbox-v2").unwrap();
        assert_eq!(ok_outcome, CheckedReplaceOutcome::Replaced);
        assert_eq!(fs::read(&target).unwrap(), b"new-outbox-v2");

        let _ = fs::remove_dir_all(&dir);
    }
}
